//! Точка входа воркер-процесса: очередь фоновых работ (P4-T1).
//!
//! Порядок работы:
//! 1. конфигурация (`Config::load`, `DATABASE_URL` — через `Secret`);
//! 2. трейсинг как в `src/bin/server.rs` (`telemetry::init`);
//! 3. пул `PostgreSQL`;
//! 4. реестр обработчиков — в P4-T1 он **пуст**: конкретные `voice`/`calendar`/
//!    `reminder` приходят своими картами. Пустой реестр означает «цикл работает,
//!    но задачи не берёт» — попытки живых задач не списываются впустую;
//! 5. сигнал остановки ОС → цикл останавливается сам, начатая работа доводится
//!    (дренаж `DRAIN_TIMEOUT`), процесс выходит с кодом 0.

use std::error::Error;

use plannir::config::Config;
use plannir::db::{self, PoolConfig};
use plannir::jobs::worker::{Handlers, RunConfig, run};
use plannir::shutdown::{self, Shutdown};
use plannir::telemetry;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let config = Config::load();
    telemetry::init(config.log_format)?;

    let pool = db::create_pool(config.database_url.expose(), &PoolConfig::default()).await?;

    // P4-T1: обработчиков нет — это отдельные карты (voice, calendar, reminder).
    let handlers = Handlers::new();
    if handlers.is_empty() {
        tracing::warn!(
            "jobs: обработчики не зарегистрированы — очередь ждёт их появления, задачи не берутся"
        );
    }

    let shutdown = Shutdown::new();
    shutdown::watch_os_signals(shutdown.clone());

    run(&pool, handlers, shutdown.clone(), RunConfig::default()).await?;

    tracing::info!("jobs: воркер остановлен");
    Ok(())
}
