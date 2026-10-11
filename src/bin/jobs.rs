//! Точка входа воркер-процесса: очередь фоновых работ (P4-T1).
//!
//! Порядок работы:
//! 1. конфигурация (`Config::load`, `DATABASE_URL` — через `Secret`);
//! 2. трейсинг как в `src/bin/server.rs` (`telemetry::init`);
//! 3. пул `PostgreSQL`;
//! 4. реестр обработчиков: `voice.process` (P4-T5) — разбор голосового и
//!    подтверждение. Прочие `calendar`/`reminder` приходят своими картами;
//! 5. сигнал остановки ОС → цикл останавливается сам, начатая работа доводится
//!    (дренаж `DRAIN_TIMEOUT`), процесс выходит с кодом 0.
//!
//! Токен бота и Redis нужны только превью подтверждения: без токена
//! подтверждение всё равно сохраняется в БД (пользователь увидит его в Mini App),
//! а без Redis очередь отправки работает в режиме fail-open — недоступность кэша
//! не должна останавливать разбор голосовых.

use std::error::Error;
use std::sync::Arc;

use plannir::bot::api::BotApi;
use plannir::bot::limits::SendLimits;
use plannir::bot::send::{SendConfig, SendQueue};
use plannir::config::Config;
use plannir::db::{self, PoolConfig};
use plannir::jobs::worker::{Handlers, RunConfig, run};
use plannir::shutdown::{self, Shutdown};
use plannir::storage;
use plannir::telemetry;
use plannir::voice::confirm::VoiceProcessHandler;
use plannir::voice::intake::VOICE_JOB_KIND;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let config = Config::load();
    telemetry::init(config.log_format)?;

    let pool = db::create_pool(config.database_url.expose(), &PoolConfig::default()).await?;

    let shutdown = Shutdown::new();
    shutdown::watch_os_signals(shutdown.clone());

    let store = storage::from_config(&config);
    let sender = build_sender(&config, shutdown.clone());

    let mut handlers = Handlers::new();
    handlers.register(
        VOICE_JOB_KIND,
        Arc::new(VoiceProcessHandler::new(
            pool.clone(),
            config.clone(),
            store,
            sender,
        )),
    );
    if handlers.is_empty() {
        tracing::warn!(
            "jobs: обработчики не зарегистрированы — очередь ждёт их появления, задачи не берутся"
        );
    }

    run(&pool, handlers, shutdown.clone(), RunConfig::default()).await?;

    tracing::info!("jobs: воркер остановлен");
    Ok(())
}

/// Очередь исходящей отправки для превью подтверждения.
///
/// `None` — нет токена бота или Redis-клиент не собрался: подтверждение всё
/// равно сохраняется в БД, превью просто не уходит (в логе — предупреждение).
fn build_sender(config: &Config, shutdown: Shutdown) -> Option<Arc<SendQueue>> {
    let Some(token) = config.telegram_bot_token.clone() else {
        tracing::warn!(
            "jobs: TELEGRAM_BOT_TOKEN не задан — превью подтверждения отправляться не будет"
        );
        return None;
    };

    let client = match redis::Client::open(config.redis_url.expose()) {
        Ok(client) => client,
        Err(err) => {
            // Строку подключения в лог не пишем — только причину.
            tracing::warn!(error = %err, "jobs: REDIS_URL не разбирается — очередь отправки без лимитов");
            return None;
        }
    };

    Some(Arc::new(SendQueue::new(
        BotApi::new(token),
        SendLimits::new(client),
        shutdown,
        SendConfig::default(),
    )))
}
