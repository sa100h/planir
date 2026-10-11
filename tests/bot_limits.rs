//! P3-T3 · испытания отправочных лимитов на живом Redis.
//!
//! Проверяет real-путь: Lua-скрипт → зённые счётчики (`send:*`) → пауза.
//! Redis нужен живой. Если стенда нет — испытание печатает причину и
//! пропускается: `cargo test` без стенда не должен падать (AGENTS.md;
//! `#[ignore]` в репозитории запрещён). PostgreSQL лимитеру не нужен.
//!
//! Локально: `podman run -d --name rl-redis -p 127.0.0.1:6379:6379 redis:7-alpine`.
//! В CI сервисы поднимает сама джоба `test` (REDIS_URL задаётся в workflow).
//!
//! Субъекты лимита в испытаниях уникальны (chat_id/user_id из UUID), чтобы
//! прогоны не влияли друг на друга: ключи в Redis живут до конца окна.
//!
//! Схемы ключей (ТЗ §3): `send:chat:{chat_id}`, `send:user:{user_id}`,
//! `send:global` — TTL каждого равен длине окна.

use std::error::Error;
use std::time::Duration;

use plannir::bot::limits::{LimitScope, SendLimits};
use plannir::error::AppError;
use redis::Client;
use redis::aio::MultiplexedConnection;
use std::sync::atomic::{AtomicU8, Ordering};
use uuid::Uuid;

/// Заведомо недоступный Redis (loopback, порт 1).
const UNREACHABLE_REDIS: &str = "redis://127.0.0.1:1";
/// Адрес Redis для испытаний (по умолчанию — локальный стенд).
fn redis_url() -> String {
    // Пустое значение — это «не задано»: иначе Client::open("") падает
    // с InvalidClientConfig и испытание валится вместо пропуска с причиной.
    std::env::var("REDIS_URL")
        .ok()
        .map(|url| url.trim().to_owned())
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| "redis://127.0.0.1:6379".to_string())
}

/// Счётчик баз: каждому испытанию — своя.
///
/// Ключ `send:global` глобален по своей природе, а испытания в одном файле идут
/// параллельно потоками — они мешали друг другу: глобальный сценарий падал в полном
/// прогоне (`31-я отправка ... → Some(пауза)`) и проходил в одиночку, потому что сосед
/// чистил `send:*` или добивал глобальное окно своими вызовами. Разные базы делают
/// испытания независимыми, не трогая продакшен-код.
static NEXT_DB: AtomicU8 = AtomicU8::new(1);

/// `REDIS_URL` с номером базы, закреплённым за текущим испытанием.
fn redis_url_for_test() -> String {
    let db = NEXT_DB.fetch_add(1, Ordering::Relaxed) % 15 + 1;
    format!("{}/{db}", redis_url())
}

/// Живой клиент с множественным соединением, либо `None` — пропуск.
async fn live_redis() -> Option<(Client, MultiplexedConnection)> {
    let url = redis_url_for_test();
    let Ok(client) = Client::open(url.clone()) else {
        eprintln!("[пропуск] некорректный REDIS_URL");
        return None;
    };
    if !redis_is_alive(&client).await {
        eprintln!("[пропуск] Redis недоступен ({url})");
        eprintln!(
            "[пропуск] поднять стенд: podman run -d --name rl-redis -p 127.0.0.1:6379:6379 redis:7-alpine"
        );
        return None;
    }
    let Ok(conn) = client.get_multiplexed_async_connection().await else {
        eprintln!("[пропуск] не удалось соединиться с Redis");
        return None;
    };
    Some((client, conn))
}

/// Отвечает ли Redis `PONG`.
async fn redis_is_alive(client: &Client) -> bool {
    let Ok(mut conn) = client.get_multiplexed_async_connection().await else {
        return false;
    };
    matches!(
        redis::cmd("PING").query_async::<String>(&mut conn).await,
        Ok(pong) if pong == "PONG"
    )
}

/// Уникальный chat_id из UUID.
fn unique_chat_id() -> i64 {
    let b = Uuid::new_v4().into_bytes();
    i64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
}

/// Уникальный user_id из UUID (другая половина байт — отдельная метка).
fn unique_user_id() -> i64 {
    let b = Uuid::new_v4().into_bytes();
    i64::from_le_bytes([b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]])
}

/// Очистить ключи лимитера по маске `send*` (SCAN → DEL) — жить они должны
/// до конца окна (TTL = окно), поэтому между испытаниями чистим явно.
async fn flush_keys(conn: &mut MultiplexedConnection) -> Result<(), Box<dyn Error>> {
    let (cursor, keys): (i64, Vec<String>) = redis::cmd("SCAN")
        .arg(0)
        .arg("COUNT")
        .arg(1000)
        .arg("MATCH")
        .arg("send*")
        .query_async(conn)
        .await?;
    if !keys.is_empty() {
        redis::cmd("DEL")
            .arg(&keys)
            .query_async::<i64>(conn)
            .await?;
    }
    assert_eq!(cursor, 0, "SCAN вернул ненулевой курсор — мусор не убран");
    Ok(())
}

/// Прямое PTTL ключа в миллисекундах (−2, если ключа нет).
async fn pttl(conn: &mut MultiplexedConnection, key: &str) -> i64 {
    redis::cmd("PTTL")
        .arg(key)
        .query_async(conn)
        .await
        .unwrap_or(-2)
}

// ── Квоты: 1/с · 2/5мин · 30/с ─────────────────────────────────────────────

/// 1-й вызов разрешён, 2-й — блокировка с паузой (окно чата 1/с).
#[tokio::test]
async fn chat_window_one_per_second() -> Result<(), Box<dyn Error>> {
    let Some((client, mut conn)) = live_redis().await else {
        return Ok(());
    };
    let limits = SendLimits::new(client);
    let chat_id = unique_chat_id();
    let user_id = unique_user_id();
    flush_keys(&mut conn).await?;

    assert!(
        limits.check_and_reserve(chat_id, user_id).await?.is_none(),
        "1-й вызов: все окна свободны → None"
    );
    let second = limits.check_and_reserve(chat_id, user_id).await?;
    let Some(pause) = second else {
        panic!("2-й вызов: окно чата 1/с занято → Some(пауза)");
    };
    assert!(
        (500..=1000).contains(&pause.as_millis()),
        "пауза до освобождения окна чата ≈ 1000ms, получено {pause:?}. \
         Нижняя граница важна: пауза 0 означала бы, что оценка сломана, и очередь \
         сдалась бы, не дождавшись окна"
    );
    assert!(
        limits.check_and_reserve(chat_id, user_id).await?.is_some(),
        "3-й вызов: окно чата всё ещё занято"
    );
    Ok(())
}

/// Окна независимы: 2-я отправка того же юзера в другом чате проходит.
#[tokio::test]
async fn chat_key_is_per_chat() -> Result<(), Box<dyn Error>> {
    let Some((client, mut conn)) = live_redis().await else {
        return Ok(());
    };
    let limits = SendLimits::new(client);
    let user_id = unique_user_id();
    let chat_a = unique_chat_id();
    let chat_b = unique_chat_id();
    flush_keys(&mut conn).await?;

    assert!(
        limits.check_and_reserve(chat_a, user_id).await?.is_none(),
        "чат A: 1-я отправка разрешена"
    );
    assert!(
        limits.check_and_reserve(chat_b, user_id).await?.is_none(),
        "чат B: 1-я отправка того же юзера — отдельный ключ, разрешена"
    );
    assert!(
        limits.check_and_reserve(chat_a, user_id).await?.is_some(),
        "чат A: 2-я отправка юзера — окно чата A занято"
    );
    Ok(())
}

/// Юзер 2/5мин: два вызова в разных чатах проходят, третий блокируется
/// с паузой ≤ 5 минут.
#[tokio::test]
async fn user_window_two_per_five_minutes() -> Result<(), Box<dyn Error>> {
    let Some((client, mut conn)) = live_redis().await else {
        return Ok(());
    };
    let limits = SendLimits::new(client);
    let user_id = unique_user_id();
    let chat_1 = unique_chat_id();
    let chat_2 = unique_chat_id();
    let chat_3 = unique_chat_id();
    flush_keys(&mut conn).await?;

    assert!(
        limits.check_and_reserve(chat_1, user_id).await?.is_none(),
        "1-я отправка юзера разрешена"
    );
    assert!(
        limits.check_and_reserve(chat_2, user_id).await?.is_none(),
        "2-я отправка юзера (другой чат) разрешена: квота 2/5мин"
    );
    let third = limits.check_and_reserve(chat_3, user_id).await?;
    let Some(pause) = third else {
        panic!("3-я отправка юзера: квота 2/5мин исчерпана → Some(пауза)");
    };
    assert!(
        (240_000..=300_000).contains(&pause.as_millis()),
        "пауза по юзер-окну ≈ 300000ms, получено {pause:?}. Нижняя граница важна: \
         пауза 0 означала бы, что оценка сломана"
    );
    Ok(())
}

/// Глобально 30/с: 30 отправок от разных юзеров-чатов проходят, 31-я —
/// блокируется с паузой ≤ 1 секунды.
#[tokio::test]
async fn global_window_thirty_per_second() -> Result<(), Box<dyn Error>> {
    let Some((client, mut conn)) = live_redis().await else {
        return Ok(());
    };
    let limits = SendLimits::new(client);
    flush_keys(&mut conn).await?;

    // 30 отправки от 30 разных пар (чарт/юзер) — только глобальный счётчик растёт.
    for attempt in 1..=30u32 {
        let chat_id = unique_chat_id();
        let user_id = unique_user_id();
        assert!(
            limits.check_and_reserve(chat_id, user_id).await?.is_none(),
            "вызов {attempt}/30: глобальная квота 30/с ещё не исчерпана"
        );
    }
    let blocked = limits
        .check_and_reserve(unique_chat_id(), unique_user_id())
        .await?;
    let Some(pause) = blocked else {
        panic!("31-я отправка: глобальная квота 30/с исчерпана → Some(пауза)");
    };
    assert!(
        (500..=1000).contains(&pause.as_millis()),
        "пауза по глобальному окну ≈ 1000ms, получено {pause:?}. Нижняя граница важна: \
         пауза 0 означала бы, что оценка сломана (на этом основана очередь отправки)"
    );
    Ok(())
}

// ── Схемы ключей и TTL ─────────────────────────────────────────────────────

/// После разрешения: три ключа схем `send:chat:{id}` / `send:user:{id}` /
/// `send:global` с TTL, равным окну (1с / 5мин / 1с).
#[tokio::test]
async fn key_scheme_and_ttl_match_windows() -> Result<(), Box<dyn Error>> {
    let Some((client, mut conn)) = live_redis().await else {
        return Ok(());
    };
    let limits = SendLimits::new(client);
    let chat_id = unique_chat_id();
    let user_id = unique_user_id();
    flush_keys(&mut conn).await?;

    assert!(limits.check_and_reserve(chat_id, user_id).await?.is_none());

    let chat_ttl = pttl(&mut conn, &format!("send:chat:{chat_id}")).await;
    let user_ttl = pttl(&mut conn, &format!("send:user:{user_id}")).await;
    let global_ttl = pttl(&mut conn, "send:global").await;

    assert!(
        (900..=1100).contains(&chat_ttl),
        "TTL окна чата ≈ 1000ms, получен {chat_ttl}"
    );
    assert!(
        (299_000..=300_100).contains(&user_ttl),
        "TTL окна юзера ≈ 300000ms, получен {user_ttl}"
    );
    assert!(
        (900..=1100).contains(&global_ttl),
        "TTL глобального окна ≈ 1000ms, получен {global_ttl}"
    );
    Ok(())
}

// ── Fail-open прев-чек ─────────────────────────────────────────────────────

/// Недоступный Redis: прев-чек возвращает `None` (fail-open), а не падает.
#[tokio::test]
async fn peek_fail_open_on_unreachable_redis() -> Result<(), Box<dyn Error>> {
    let client = Client::open(UNREACHABLE_REDIS)?;
    let limits = SendLimits::new(client);

    let result = limits
        .allow_fail_open(unique_chat_id(), unique_user_id())
        .await;
    assert!(
        result.is_none(),
        "недоступный Redis → fail-open None, получено {result:?}"
    );
    Ok(())
}

/// Свободные окна: прев-чек — `Some(Duration::ZERO)` (слот не учтён,
/// резервирования ещё не было).
#[tokio::test]
async fn peek_zero_when_windows_free() -> Result<(), Box<dyn Error>> {
    let Some((client, mut conn)) = live_redis().await else {
        return Ok(());
    };
    let limits = SendLimits::new(client);
    let chat_id = unique_chat_id();
    let user_id = unique_user_id();
    flush_keys(&mut conn).await?;

    let peek = limits.allow_fail_open(chat_id, user_id).await;
    assert_eq!(
        peek,
        Some(Duration::ZERO),
        "свободные окна → Some(ZERO): прев-чек не резервирует"
    );
    Ok(())
}

/// Занятое окно чата: прев-чек предлагает паузу > 0.
#[tokio::test]
async fn peek_suggests_pause_when_chat_window_occupied() -> Result<(), Box<dyn Error>> {
    let Some((client, mut conn)) = live_redis().await else {
        return Ok(());
    };
    let limits = SendLimits::new(client);
    let chat_id = unique_chat_id();
    let user_id = unique_user_id();
    flush_keys(&mut conn).await?;

    assert!(limits.check_and_reserve(chat_id, user_id).await?.is_none());
    let peek = limits.allow_fail_open(chat_id, user_id).await;
    let Some(pause) = peek else {
        panic!("занятое окно чата → прев-чек предлагает паузу (Some)");
    };
    assert!(
        !pause.is_zero() && pause <= Duration::from_millis(1000),
        "пауза прев-чека (0, 1000ms], получено {pause:?}"
    );
    Ok(())
}

// ── Дедупликация отправок ──────────────────────────────────────────────────

/// claim_dedup: первый вызов занимает ключ (true), второй — false.
#[tokio::test]
async fn claim_dedup_first_true_then_false() -> Result<(), Box<dyn Error>> {
    let Some((client, mut conn)) = live_redis().await else {
        return Ok(());
    };
    let limits = SendLimits::new(client);
    let dedup_key = Uuid::new_v4().to_string();
    flush_keys(&mut conn).await?;

    assert!(
        limits
            .claim_dedup(&dedup_key, Duration::from_secs(60))
            .await?,
        "первый claim: ключ свободен → true"
    );
    assert!(
        !limits
            .claim_dedup(&dedup_key, Duration::from_secs(60))
            .await?,
        "второй claim: ключ занят → false"
    );
    let ttl = pttl(&mut conn, &format!("send:dedup:{dedup_key}")).await;
    assert!(
        (0..=60_000).contains(&ttl),
        "TTL дедуп-ключа ≤ 60s, получен {ttl}"
    );
    Ok(())
}

// ── Авторитетная проверка: недоступный Redis — ошибка, а не прогон ────────

/// Недоступный Redis: `check_and_reserve` возвращает `Err` (fail-closed),
/// а не `None` — превышение нельзя проглотить.
#[tokio::test]
async fn check_and_reserve_errors_on_unreachable_redis() -> Result<(), Box<dyn Error>> {
    let client = Client::open(UNREACHABLE_REDIS)?;
    let limits = SendLimits::new(client);

    let err = limits
        .check_and_reserve(unique_chat_id(), unique_user_id())
        .await
        .expect_err("недоступный Redis → Err, а не Ok(None)");
    assert!(
        matches!(err, AppError::Cache(_) | AppError::NotReady(_)),
        "ошибка — Cache или NotReady, получен {err:?}"
    );
    Ok(())
}

// ── Доменные детали ────────────────────────────────────────────────────────

/// Имена областей — нижний регистр (годятся для ключей и логов).
#[test]
fn scope_str_is_lowercase() {
    assert_eq!(LimitScope::Chat.as_str(), "chat");
    assert_eq!(LimitScope::User.as_str(), "user");
    assert_eq!(LimitScope::Global.as_str(), "global");
}
