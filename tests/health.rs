//! P0-T5 · интеграционные испытания HTTP-каркаса.
//!
//! Поднимают реальный axum-сервер на эфемерном порту и ходят в него HTTP-клиентом
//! (`reqwest`) — проверяется весь стек слоёв, а не только обработчики.
//!
//! Испытаниям `/readyz` нужны PostgreSQL и Redis. Если стенда нет, испытание
//! печатает причину и пропускается: `cargo test` без стенда не должен падать
//! (AGENTS.md; `#[ignore]` в репозитории запрещён).
//!
//! Локально: `podman-compose -f deploy/compose.yaml up -d db redis` либо системный
//! PostgreSQL 18 (`DATABASE_URL`/`PG_USER`/`PG_PASSWORD`). В CI сервисы поднимает
//! сама джоба `test`.

use std::error::Error;
use std::net::SocketAddr;

use clap::Parser as _;
use plannir::config::Config;
use plannir::http;
use plannir::state::AppState;
use sqlx::postgres::{PgPool, PgPoolOptions};
use tokio::net::TcpListener;

/// Заведомо недоступный Redis (loopback, порт 1).
const UNREACHABLE_REDIS: &str = "redis://127.0.0.1:1";
/// Строка PG, до которой соединение не устанавливается (`connect_lazy`).
const UNUSED_PG: &str = "postgres://unused:unused@127.0.0.1:5432/unused";

/// Строка подключения из `DATABASE_URL`, с фоллбеком на локальный `planner`
/// (тот же приём, что в `tests/db_schema.rs`; секреты в коде не хранятся, §12 ТЗ).
fn database_url() -> String {
    if let Ok(url) = std::env::var("DATABASE_URL") {
        return url;
    }
    let user = std::env::var("PG_USER")
        .unwrap_or_else(|_| std::env::var("USER").unwrap_or_else(|_| "postgres".to_string()));
    let password = std::env::var("PG_PASSWORD").unwrap_or_default();
    format!("postgres://{user}:{password}@127.0.0.1:5432/planner")
}

/// Адрес Redis для испытаний (по умолчанию — локальный).
fn redis_url() -> String {
    // Пустое значение — это «не задано»: иначе Client::open("") падает
    // с InvalidClientConfig и испытание валится вместо пропуска с причиной.
    std::env::var("REDIS_URL")
        .ok()
        .map(|url| url.trim().to_owned())
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| "redis://127.0.0.1:6379".to_string())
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

fn redis_client(url: &str) -> Result<redis::Client, Box<dyn Error>> {
    Ok(redis::Client::open(url)?)
}

/// Пул без установки соединения — для испытаний, которым БД не нужна.
fn lazy_pool(url: &str) -> Result<PgPool, Box<dyn Error>> {
    Ok(PgPoolOptions::new().max_connections(1).connect_lazy(url)?)
}

/// Живой пул, если стенд поднят; иначе `None` — испытание пропускается.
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

/// Отвечает ли Redis `PONG`.
async fn redis_is_alive(client: &redis::Client) -> bool {
    match client.get_multiplexed_async_connection().await {
        Ok(mut conn) => matches!(
            redis::cmd("PING").query_async::<String>(&mut conn).await,
            Ok(pong) if pong == "PONG"
        ),
        Err(_) => false,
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

#[tokio::test]
async fn healthz_returns_200_without_dependencies() -> Result<(), Box<dyn Error>> {
    let state = AppState::new(
        config(UNUSED_PG, UNREACHABLE_REDIS),
        lazy_pool(UNUSED_PG)?,
        redis_client(UNREACHABLE_REDIS)?,
    );
    let addr = spawn(state).await?;

    let response = reqwest::Client::new()
        .get(format!("http://{addr}/healthz"))
        .send()
        .await?;

    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let body: serde_json::Value = response.json().await?;
    assert_eq!(body["status"], "ok");
    Ok(())
}

#[tokio::test]
async fn request_id_is_generated_and_echoed() -> Result<(), Box<dyn Error>> {
    let state = AppState::new(
        config(UNUSED_PG, UNREACHABLE_REDIS),
        lazy_pool(UNUSED_PG)?,
        redis_client(UNREACHABLE_REDIS)?,
    );
    let addr = spawn(state).await?;
    let client = reqwest::Client::new();

    // Без входящего заголовка — идентификатор генерируется.
    let response = client.get(format!("http://{addr}/healthz")).send().await?;
    let generated = response
        .headers()
        .get("x-request-id")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
        .unwrap_or_default();
    assert!(!generated.is_empty(), "x-request-id не проставлен");

    // С входящим заголовком — пробрасывается как есть.
    let response = client
        .get(format!("http://{addr}/healthz"))
        .header("x-request-id", "test-123")
        .send()
        .await?;
    let echoed = response
        .headers()
        .get("x-request-id")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
        .unwrap_or_default();
    assert_eq!(echoed, "test-123");
    Ok(())
}

#[tokio::test]
async fn too_large_body_is_rejected() -> Result<(), Box<dyn Error>> {
    let state = AppState::new(
        config(UNUSED_PG, UNREACHABLE_REDIS),
        lazy_pool(UNUSED_PG)?,
        redis_client(UNREACHABLE_REDIS)?,
    );
    let addr = spawn(state).await?;

    let oversized = "x".repeat(http::BODY_LIMIT_BYTES + 1);
    let response = reqwest::Client::new()
        .post(format!("http://{addr}/healthz"))
        .body(oversized)
        .send()
        .await?;

    assert_eq!(response.status(), reqwest::StatusCode::PAYLOAD_TOO_LARGE);
    Ok(())
}

#[tokio::test]
async fn readyz_returns_503_when_redis_unavailable() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await else {
        return Ok(());
    };
    let state = AppState::new(
        config(&database_url(), UNREACHABLE_REDIS),
        pool,
        redis_client(UNREACHABLE_REDIS)?,
    );
    let addr = spawn(state).await?;

    let response = reqwest::Client::new()
        .get(format!("http://{addr}/readyz"))
        .send()
        .await?;

    assert_eq!(
        response.status(),
        reqwest::StatusCode::SERVICE_UNAVAILABLE,
        "при недоступном Redis ожидаем 503"
    );
    let body: serde_json::Value = response.json().await?;
    assert_eq!(body["error"]["code"], "not_ready");
    Ok(())
}

#[tokio::test]
async fn readyz_returns_200_when_dependencies_are_up() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await else {
        return Ok(());
    };
    let url = redis_url();
    let client = redis_client(&url)?;
    if !redis_is_alive(&client).await {
        eprintln!("[пропуск] Redis недоступен ({url})");
        eprintln!("[пропуск] поднять стенд: podman-compose -f deploy/compose.yaml up -d redis");
        return Ok(());
    }

    let state = AppState::new(config(&database_url(), &url), pool, client);
    let addr = spawn(state).await?;

    let response = reqwest::Client::new()
        .get(format!("http://{addr}/readyz"))
        .send()
        .await?;

    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let body: serde_json::Value = response.json().await?;
    assert_eq!(body["status"], "ready");
    Ok(())
}
