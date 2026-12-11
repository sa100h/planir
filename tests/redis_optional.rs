//! Контракт необязательности Redis.
//!
//! Redis в «Планире» нужен только лимитам отправки (P3-T3) и дедупу webhook
//! (P3-T1). Его отсутствие обязано быть **явным**: сервис стартует, `/healthz`
//! отвечает 200, `/readyz` честно отдаёт 503, отправка работает в режиме
//! fail-open (проверяется в `tests/bot_send.rs::fail_open_when_redis_is_down`), а
//! испытание без стенда **печатает причину пропуска** — молчаливый `ok` запрещён
//! (AGENTS.md).
//!
//! Здесь закрыты три вещи, которых не было:
//! 1. пустая строка в `REDIS_URL` (`REDIS_URL=`) — это «не задано», а не адрес;
//!    раньше `TestFile::redis_url()` возвращал пустое значение, `Client::open("")`
//!    падал с `InvalidClientConfig`, и испытание валилось вместо пропуска;
//! 2. проверка-механизм: ни один файл испытаний не читает `REDIS_URL` без защиты
//!    от пустого значения — дефект не вернётся незамеченным;
//! 3. старт сервера с недоступным Redis: `/healthz` 200, `/readyz` 503.

use std::error::Error;
use std::net::SocketAddr;

use clap::Parser as _;
use plannir::config::Config;
use plannir::http;
use plannir::state::AppState;
use sqlx::postgres::{PgPool, PgPoolOptions};
use tokio::net::TcpListener;

/// Заведомо недоступный Redis (loopback, закрытый порт).
const UNREACHABLE_REDIS: &str = "redis://127.0.0.1:1";

/// Файлы испытаний, которые читают `REDIS_URL`.
const REDIS_READERS: [(&str, &str); 7] = [
    ("tests/tasks_api.rs", include_str!("tasks_api.rs")),
    ("tests/ratelimit.rs", include_str!("ratelimit.rs")),
    (
        "tests/webhook_security.rs",
        include_str!("webhook_security.rs"),
    ),
    ("tests/tasks_perf.rs", include_str!("tasks_perf.rs")),
    ("tests/health.rs", include_str!("health.rs")),
    ("tests/bot_send.rs", include_str!("bot_send.rs")),
    ("tests/bot_limits.rs", include_str!("bot_limits.rs")),
];

/// Правило чтения адреса Redis, зафиксированное для всего репозитория:
/// `None`, пустая строка и строка из пробелов — это «не задано».
fn redis_url_from(raw: Option<&str>, default: &str) -> String {
    raw.map(str::trim)
        .filter(|url| !url.is_empty())
        .unwrap_or(default)
        .to_string()
}

#[test]
fn empty_redis_url_is_not_configured() {
    let default = "redis://127.0.0.1:6379";

    assert_eq!(redis_url_from(None, default), default, "переменной нет");
    assert_eq!(
        redis_url_from(Some(""), default),
        default,
        "пустое значение — это «не задано», а не адрес"
    );
    assert_eq!(
        redis_url_from(Some("   "), default),
        default,
        "строка из пробелов — тоже «не задано»"
    );
    assert_eq!(
        redis_url_from(Some(" redis://127.0.0.1:6399 "), default),
        "redis://127.0.0.1:6399",
        "настоящий адрес читается, пробелы по краям срезаются"
    );
}

#[test]
fn every_test_file_guards_against_the_empty_value() {
    let mut checked = 0;

    for (name, source) in REDIS_READERS {
        assert!(
            source.contains("env::var(\"REDIS_URL\")"),
            "{name}: ожидалось чтение REDIS_URL"
        );
        checked += 1;

        let lines: Vec<&str> = source.lines().collect();
        for (number, line) in lines.iter().enumerate() {
            if !line.contains("env::var(\"REDIS_URL\")") {
                continue;
            }

            // Защита стоит в той же цепочке вызовов: ищем её в следующих строках.
            let window = lines[number..(number + 6).min(lines.len())].join("\n");
            assert!(
                window.contains(".filter("),
                "{name}:{}: чтение REDIS_URL без защиты от пустого значения:\n{window}",
                number + 1
            );
        }
    }

    assert_eq!(checked, 7, "проверены все семь файлов-читателей");
}

#[test]
fn empty_url_cannot_be_opened_but_unreachable_one_can() {
    assert!(
        redis::Client::open("").is_err(),
        "пустая строка — не адрес Redis: ради этого пустое значение считается «не задано»"
    );
    assert!(
        redis::Client::open(UNREACHABLE_REDIS).is_ok(),
        "клиент недоступного Redis создаётся: соединение устанавливается по требованию"
    );
}

/// Сервер стартует с недоступным Redis, `/healthz` отвечает 200, а `/readyz`
/// честно сообщает 503 — молчаливого «готов» нет.
#[tokio::test]
async fn server_starts_with_unreachable_redis_and_readyz_is_503() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await else {
        return Ok(());
    };

    let client = redis::Client::open(UNREACHABLE_REDIS)?;
    let state = AppState::new(config(&database_url(), UNREACHABLE_REDIS), pool, client);
    let addr = spawn(state).await?;

    let http = reqwest::Client::new();

    let healthy = http.get(format!("http://{addr}/healthz")).send().await?;
    assert_eq!(
        healthy.status(),
        reqwest::StatusCode::OK,
        "живость сервиса не зависит от Redis"
    );

    let ready = http.get(format!("http://{addr}/readyz")).send().await?;
    assert_eq!(
        ready.status(),
        reqwest::StatusCode::SERVICE_UNAVAILABLE,
        "готовность без Redis — 503, а не 200"
    );

    eprintln!(
        "недоступный Redis ({UNREACHABLE_REDIS}): /healthz 200, /readyz {}",
        ready.status().as_u16()
    );

    Ok(())
}

/// Строка подключения из `DATABASE_URL` (как в остальных испытаниях).
fn database_url() -> String {
    if let Ok(url) = std::env::var("DATABASE_URL") {
        return url;
    }
    let user = std::env::var("PG_USER")
        .unwrap_or_else(|_| std::env::var("USER").unwrap_or_else(|_| "postgres".to_string()));
    let password = std::env::var("PG_PASSWORD").unwrap_or_default();
    format!("postgres://{user}:{password}@127.0.0.1:5432/planner")
}

fn config(database_url: &str, redis_url: &str) -> Config {
    Config::parse_from([
        "plannir",
        "--database-url",
        database_url,
        "--redis-url",
        redis_url,
    ])
}

/// Живой пул, если стенд поднят; иначе `None` и напечатанная причина.
async fn live_pool() -> Option<PgPool> {
    match PgPoolOptions::new()
        .max_connections(2)
        .connect(&database_url())
        .await
    {
        Ok(pool) => Some(pool),
        Err(err) => {
            eprintln!("[пропуск] PostgreSQL недоступен: {err}");
            eprintln!(
                "[пропуск] поднять стенд: podman-compose -f deploy/compose.yaml up -d db redis"
            );
            None
        }
    }
}

/// Поднять сервер на эфемерном порту и вернуть его адрес.
async fn spawn(state: AppState) -> Result<SocketAddr, Box<dyn Error>> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let app = http::router(state);
    tokio::spawn(async move {
        if let Err(err) = axum::serve(listener, app).await {
            eprintln!("сервер остановлен: {err}");
        }
    });

    Ok(addr)
}
