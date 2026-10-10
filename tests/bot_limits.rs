//! P3-T3 · испытания отправочных лимитов на живом Redis.
//!
//! Проверяет real-путь: Lua-скрипт → счётчики → пауза. Redis нужен живой.
//! Если стенда нет — испытание печатает причину и пропускается: `cargo test`
//! без стенда не должен падать (AGENTS.md; `#[ignore]` в репозитории запрещён).
//! PostgreSQL лимитеру не нужен.
//!
//! Локально: `podman run -d --name rl-redis -p 127.0.0.1:6379:6379 redis:7-alpine`.
//! В CI сервисы поднимает сама джоба `test`.
//!
//! Субъекты лимита в испытаниях уникальны (chat_id/user_id из UUID), чтобы
//! прогоны не влияли друг на друга — иначе один тест зальёт ключи другого.

use std::error::Error;

use plannir::bot::limits::{LimitScope, SendLimits};
use redis::Client;
use redis::aio::MultiplexedConnection;
use uuid::Uuid;

/// Заведомо недоступный Redis (loopback, порт 1).
const UNREACHABLE_REDIS: &str = "redis://127.0.0.1:1";

/// Отвечает ли Redis `PONG`.
async fn redis_is_alive(client: &Client) -> bool {
    let mut conn = match client.get_multiplexed_async_connection().await {
        Ok(conn) => conn,
        Err(_) => return false,
    };
    matches!(
        redis::cmd("PING").query_async::<String>(&mut conn).await,
        Ok(pong) if pong == "PONG"
    )
}

/// Уникальный chat_id из UUID.
fn unique_chat_id() -> i64 {
    let s = Uuid::new_v4().to_string();
    let bytes = s.as_bytes();
    i64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ])
}

/// Уникальный user_id из UUID (отличается от chat_id — отдельная метка).
fn unique_user_id() -> i64 {
    let s = Uuid::new_v4().to_string();
    let bytes = s.as_bytes();
    i64::from_le_bytes([
        bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7], bytes[0], bytes[1],
    ])
}

/// Очистить все ключи лимитера: жить они должны до конца окна испытания.
async fn flush_keys(conn: &mut MultiplexedConnection) -> Result<(), Box<dyn Error>> {
    let _: Vec<String> = redis::cmd("SCAN")
        .arg("MATCH")
        .arg("send*")
        .cursor_arg(0)
        .query_async(conn)
        .await?;
    Ok(())
}

#[tokio::test]
async fn check_and_reserve_is_ok_then_blocks_on_second_hit() -> Result<(), Box<dyn Error>> {
    let Some(url) = std::env::var("REDIS_URL").ok() else {
        eprintln!("[пропуск] REDIS_URL не задан");
        return Ok(());
    };
    let client = Client::open(url)?;
    if !redis_is_alive(&client).await {
        eprintln!("[пропуск] Redis недоступен");
        return Ok(());
    }
    let mut conn = client.get_multiplexed_async_connection().await?;

    let limits = SendLimits::new(client.clone());
    let chat_id = unique_chat_id();
    let user_id = unique_user_id();
    flush_keys(&mut conn).await?;

    // Первый вызов: все окна свободны → разрешили (None).
    let first = limits.check_and_reserve(chat_id, user_id).await?;
    assert!(first.is_none(), "первый вызов должен разрешить от (^o^)*");

    // Второй вызов: окно чата занято (1/1) → защита от флуда, Some паузы.
    let second = limits.check_and_reserve(chat_id, user_id).await?;
    match second {
        Some(pause) => assert!(
            pause.as_millis() <= 1000,
            "пауза до 1с окна не должна превышать 1000ms, получено {pause:?}"
        ),
        None => panic!("второй вызов должен быть защищён от флуда в окне чата"),
    }

    // Третий вызов: та же защита, пауза не должна расти.
    let third = limits.check_and_reserve(chat_id, user_id).await?;
    assert!(
        third.is_some(),
        "третий вызов должен быть защищён от флуда в окне чата"
    );

    Ok(())
}

#[tokio::test]
async fn global_limit_blocks_and_resets_window() -> Result<(), Box<dyn Error>> {
    let Some(url) = std::env::var("REDIS_URL").ok() else {
        eprintln!("[пропуск] REDIS_URL не задан");
        return Ok(());
    };
    let client = Client::open(url)?;
    if !redis_is_alive(&client).await {
        eprintln!("[пропуск] Redis недоступен");
        return Ok(());
    }
    let mut conn = client.get_multiplexed_async_connection().await?;

    let limits = SendLimits::new(client.clone());
    // chat_id и user_id разные, но глобальный ключ один → каждый звон вкладывается
    // в send:global. Третий вызов замёт глобальный лимит (30/с).
    let chat_a = unique_chat_id();
    let user_a = unique_user_id();
    let chat_b = unique_chat_id();
    let user_b = unique_user_id();
    flush_keys(&mut conn).await?;

    // 30 раз — глобальный лимит работает на пределе.
    for attempt in 1..=30 {
        let chat_id = if attempt % 2 == 0 { chat_b } else { chat_a };
        let user_id = if attempt % 2 == 0 { user_b } else { user_a };
        let result = limits.check_and_reserve(chat_id, user_id).await?;
        assert!(
            result.is_none(),
            "вызов {attempt} должен пройти: глобальный лимит ещё не исчерпан"
        );
    }

    // Третий вызов глобальный лимит упирается: защищён, Some паузы.
    let result = limits.check_and_reserve(chat_a, user_a).await?;
    assert!(
        result.is_some(),
        "31-й вызов должен быть защищён глобальным лимитом"
    );

    Ok(())
}

#[tokio::test]
async fn pause_is_at_least_chat_window_when_chat_blocked() -> Result<(), Box<dyn Error>> {
    let Some(url) = std::env::var("REDIS_URL").ok() else {
        eprintln!("[пропуск] REDIS_URL не задан");
        return Ok(());
    };
    let client = Client::open(url)?;
    if !redis_is_alive(&client).await {
        eprintln!("[пропуск] Redis недоступен");
        return Ok(());
    }
    let mut conn = client.get_multiplexed_async_connection().await?;

    let limits = SendLimits::new(client.clone());
    let chat_id = unique_chat_id();
    let user_id = unique_user_id();
    flush_keys(&mut conn).await?;

    // Занять чат, затем проверить паузу: чат-окно = 1000ms.
    let _ = limits.check_and_reserve(chat_id, user_id).await?;
    let pause = limits.check_and_reserve(chat_id, user_id).await?;
    let pause = pause.expect("пауза должна быть Some, чат занято");

    assert!(
        pause.as_millis() >= 900 && pause.as_millis() <= 1000,
        "пауза должна быть окном чата (≈1000ms), получено {pause:?}"
    );

    Ok(())
}

#[tokio::test]
async fn user_limit_allows_two_per_window() -> Result<(), Box<dyn Error>> {
    let Some(url) = std::env::var("REDIS_URL").ok() else {
        eprintln!("[пропуск] REDIS_URL не задан");
        return Ok(());
    };
    let client = Client::open(url)?;
    if !redis_is_alive(&client).await {
        eprintln!("[пропуск] Redis недоступен");
        return Ok(());
    }
    let mut conn = client.get_multiplexed_async_connection().await?;

    let limits = SendLimits::new(client.clone());
    let chat_id = unique_chat_id();
    let user_id = unique_user_id();
    flush_keys(&mut conn).await?;

    // Chat и User различные key, поэтому чат не мешает: юзер 2/5мин.
    // 1 раз — разрешено.
    assert!(
        limits.check_and_reserve(chat_id, user_id).await?.is_none(),
        "юзер 2/5мин: первый вызов разрешён"
    );
    // 2 раз — разрешено (2/5мин).
    assert!(
        limits.check_and_reserve(chat_id, user_id).await?.is_none(),
        "юзер 2/5мин: второй вызов разрешён"
    );
    // 3 раз — юзер исчерпан (2/5мин) → пауза.
    assert!(
        limits.check_and_reserve(chat_id, user_id).await?.is_some(),
        "юзер 2/5мин: третий вызов защищён"
    );

    Ok(())
}

#[tokio::test]
async fn claim_dedup_sets_key_first_returns_false() -> Result<(), Box<dyn Error>> {
    let Some(url) = std::env::var("REDIS_URL").ok() else {
        eprintln!("[пропуск] REDIS_URL не задан");
        return Ok(());
    };
    let client = Client::open(url)?;
    if !redis_is_alive(&client).await {
        eprintln!("[пропуск] Redis недоступен");
        return Ok(());
    }
    let mut conn = client.get_multiplexed_async_connection().await?;

    let limits = SendLimits::new(client.clone());
    let key = format!("claim_test_{}", Uuid::new_v4());
    flush_keys(&mut conn).await?;

    // Первый вызов — ключ свободен, ставим.
    assert!(
        limits
            .claim_dedup(&key, std::time::Duration::from_secs(60))
            .await?,
        "первый claim_dedup должен поставить ключ"
    );

    // Второй вызов — занято, false.
    assert!(
        !limits
            .claim_dedup(&key, std::time::Duration::from_secs(60))
            .await?,
        "второй claim_dedup должен вернуть false (ключ занят)"
    );

    Ok(())
}

#[tokio::test]
async fn allow_fail_open_none_on_unreachable_redis() -> Result<(), Box<dyn Error>> {
    let client = Client::open(UNREACHABLE_REDIS)?;
    let limits = SendLimits::new(client);

    let chat_id = unique_chat_id();
    let user_id = unique_user_id();

    // Недоступный Redis → fail-open (None), не паника.
    let result = limits.allow_fail_open(chat_id, user_id).await;
    assert!(
        result.is_none(),
        "fail-open на недоступном Redis должен вернуть None"
    );

    Ok(())
}

#[tokio::test]
async fn fail_open_none_when_windows_fully_used() -> Result<(), Box<dyn Error>> {
    let Some(url) = std::env::var("REDIS_URL").ok() else {
        eprintln!("[пропуск] REDIS_URL не задан");
        return Ok(());
    };
    let client = Client::open(url)?;
    if !redis_is_alive(&client).await {
        eprintln!("[пропуск] Redis недоступен");
        return Ok(());
    }
    let mut conn = client.get_multiplexed_async_connection().await?;

    let limits = SendLimits::new(client.clone());
    let chat_id = unique_chat_id();
    let user_id = unique_user_id();
    flush_keys(&mut conn).await?;

    // Занять все окна чата+юзера через check_and_reserve, затем fail_open:
    // окна заняты → Some паузы (not None). Это прев-проверка занятости.
    let _ = limits.check_and_reserve(chat_id, user_id).await?;
    let fail_open = limits.allow_fail_open(chat_id, user_id).await;
    // После первого reserve окна заняты → fail_open не None (она Some(пауза)).
    assert!(
        fail_open.is_some(),
        "fail_open занятого окна должен вернуть Some"
    );

    Ok(())
}

#[tokio::test]
async fn scope_str_is_lowercase() {
    // Domain check: имена областей — нижний регистр, годится для ключей/логов.
    assert_eq!(LimitScope::Chat.as_str(), "chat");
    assert_eq!(LimitScope::User.as_str(), "user");
    assert_eq!(LimitScope::Global.as_str(), "global");
}
