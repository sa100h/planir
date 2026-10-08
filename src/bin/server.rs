//! Точка входа HTTP-сервиса (P0-T5).
//!
//! Поднимает axum-сервер (health-эндпоинты, лимит тела, request-id, трейсинг),
//! пул PostgreSQL, клиент Redis и корректно завершается по SIGINT/SIGTERM.
//!
//! P0-T5: бизнес-логики нет — webhook teloxide, route-ы Mini App и установка
//! webhook добавляются на этапах P1/P3/P4.

use std::error::Error;

use plannir::config::Config;
use plannir::db::{self, PoolConfig};
use plannir::http;
use plannir::state::AppState;
use plannir::telemetry;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let config = Config::load();
    telemetry::init(config.log_format)?;

    let pool = db::create_pool(config.database_url.expose(), &PoolConfig::default()).await?;
    let redis = redis::Client::open(config.redis_url.expose())?;
    let state = AppState::new(config.clone(), pool, redis);

    let listener = tokio::net::TcpListener::bind(config.bind_addr).await?;
    tracing::info!(addr = %listener.local_addr()?, "HTTP-сервис запущен");

    axum::serve(listener, http::router(state))
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    tracing::info!("HTTP-сервис остановлен");
    Ok(())
}

/// Дождаться SIGINT (`Ctrl+C`) или SIGTERM.
async fn shutdown_signal() {
    let interrupt = async {
        if tokio::signal::ctrl_c().await.is_ok() {
            tracing::info!("получен SIGINT — завершаемся");
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
                tracing::info!("получен SIGTERM — завершаемся");
            }
            Err(err) => tracing::error!(error = %err, "не удалось подписаться на SIGTERM"),
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = interrupt => {}
        _ = terminate => {}
    }
}
