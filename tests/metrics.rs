//! P9-T2 · экспозиция `/metrics` и контракт метрик.
//!
//! Проверяет критерии приёмки карточки:
//! 1. `/metrics` отвечает 200 и отдаёт текст в формате Prometheus;
//! 2. в выдаче присутствуют все пять имён из ТЗ §12.5;
//! 3. кардинальность меток ограничена: `user_id`/`task_id` как метки не выводятся.
//!
//! Испытания поднимают реальный axum-сервер на эфемерном порту и ходят в него
//! HTTP-клиентом (`reqwest`), как `tests/health.rs`. Стенда (PostgreSQL/Redis)
//! не требуют: роутер собирается на `connect_lazy`-пуле и заведомо недоступном
//! Redis — `/metrics` от зависимостей не зависит.

use std::error::Error;
use std::net::SocketAddr;
use std::sync::OnceLock;

use clap::Parser as _;
use plannir::config::Config;
use plannir::http;
use plannir::state::AppState;
use sqlx::postgres::{PgPool, PgPoolOptions};
use tokio::net::TcpListener;

/// Заведомо недоступный Redis (loopback, порт 1).
const UNREACHABLE_REDIS: &str = "redis://127.0.0.1:1";
/// Строка PG, до которой соединение не устанавливается (`connect_lazy`).
const UNUSED_PG: &str = "postgres://unused:***@127.0.0.1:5432/unused";

/// Пять имён метрик по контракту правил `deploy/prometheus/rules/app.rules.yml`
/// (заданы ТЗ §12.5; имена не переименовывать — правила отвяжутся).
const CONTRACT_METRICS: [&str; 5] = [
    "planner_webhook_requests_total",
    "planner_telegram_updates_total",
    "planner_http_request_duration_seconds",
    "planner_jobs_queue_depth",
    "planner_calendar_sync_failures_total",
];

fn config(database_url: &str) -> Config {
    Config::parse_from([
        "plannir",
        "--database-url",
        database_url,
        "--redis-url",
        UNREACHABLE_REDIS,
    ])
}

/// Пул без установки соединения — `/metrics` БД не трогает.
fn lazy_pool(url: &str) -> Result<PgPool, Box<dyn Error>> {
    Ok(PgPoolOptions::new().max_connections(1).connect_lazy(url)?)
}

/// Поставить global recorder один раз на процесс.
///
/// `metrics` хранит recorder глобально, а `cargo test` гоняет испытания в одном
/// процессе: вторая установка — noop, поэтому ставим через `OnceLock` и не
/// считаем это ошибкой. Значения пишутся в общий recorder, поэтому проверки ниже
/// смотрят на *наличие имени* в выдаче, а не на конкретные числа.
static INSTALL: OnceLock<Result<(), String>> = OnceLock::new();

fn install_metrics() -> Result<(), String> {
    INSTALL.get_or_init(plannir::metrics::install).clone()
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

/// Поднять сервер и вернуть адрес вместе с ним живущим recorder'ом.
async fn server_with_metrics() -> Result<SocketAddr, Box<dyn Error>> {
    install_metrics().map_err(|err| format!("recorder не установлен: {err}"))?;

    // Все точки съёма — «прогрев»: без вызовов `metrics` не создаёт серий,
    // и экспортёр не выведет ни одного имени. Значения произвольные, контракт
    // проверяется по именам.
    plannir::metrics::record_webhook(axum::http::StatusCode::UNAUTHORIZED);
    plannir::metrics::record_http_duration_secs(0.02);
    plannir::metrics::record_telegram_updates(1);
    plannir::metrics::record_jobs_queue_depth("reminder", 1);
    plannir::metrics::record_calendar_sync_failure("test-connection");

    let state = AppState::new(
        config(UNUSED_PG),
        lazy_pool(UNUSED_PG)?,
        redis::Client::open(UNREACHABLE_REDIS)?,
    );
    spawn(state).await
}

/// Выдача `/metrics` и её код ответа.
async fn scrape(addr: SocketAddr) -> Result<(reqwest::StatusCode, String), Box<dyn Error>> {
    let response = reqwest::Client::new()
        .get(format!("http://{addr}/metrics"))
        .send()
        .await?;
    let status = response.status();
    let text = response.text().await?;
    Ok((status, text))
}

#[tokio::test]
async fn metrics_endpoint_returns_200_with_prometheus_text() -> Result<(), Box<dyn Error>> {
    let addr = server_with_metrics().await?;
    let (status, body) = scrape(addr).await?;

    assert_eq!(
        status,
        reqwest::StatusCode::OK,
        "ожидаем 200 на /metrics, тело: {}",
        &body[..body.len().min(200)]
    );
    // Формат Prometheus: строки комментариев `# HELP`/`# TYPE` и пары `имя{метки} значение`.
    assert!(
        body.contains("# TYPE") || body.contains("# HELP"),
        "выдача не похожа на формат Prometheus: {}",
        &body[..body.len().min(200)]
    );
    Ok(())
}

#[tokio::test]
async fn metrics_endpoint_exposes_all_five_contract_names() -> Result<(), Box<dyn Error>> {
    let addr = server_with_metrics().await?;
    let (status, body) = scrape(addr).await?;
    assert_eq!(status, reqwest::StatusCode::OK);

    for name in CONTRACT_METRICS {
        assert!(
            body.contains(name),
            "метрика {name} отсутствует в выдаче /metrics"
        );
    }
    Ok(())
}

#[tokio::test]
async fn metrics_labels_do_not_leak_high_cardinality_ids() -> Result<(), Box<dyn Error>> {
    let addr = server_with_metrics().await?;
    let (_status, body) = scrape(addr).await?;

    // Инвариант `src/metrics/mod.rs`: в метки идут только `code`, `kind`,
    // `connection_id`. `user_id`/`task_id` в метках взорвали бы кардинальность.
    for forbidden in ["user_id", "task_id"] {
        assert!(
            !body.contains(forbidden),
            "метка {forbidden} попала в /metrics — это взорвёт кардинальность"
        );
    }
    Ok(())
}
