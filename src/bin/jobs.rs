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
use std::time::Duration;

use plannir::bot::api::BotApi;
use plannir::bot::limits::SendLimits;
use plannir::bot::send::{SendConfig, SendQueue, SendRequest};
use plannir::calendar::caldav::CalDavProvider;
use plannir::calendar::keyring_from_env;
use plannir::calendar::purge::{
    CLEANUP_REMOTE_JOB_KIND, CalendarCleanupRemoteHandler, CalendarPurgeHandler, PURGE_JOB_KIND,
};
use plannir::calendar::sync::{
    AlertFuture, CalendarSyncHandler, NotifyAlert, REALIGN_TICK_SECS, SYNC_JOB_KIND,
    realign_connections,
};
use plannir::config::Config;
use plannir::db::{self, PoolConfig};
use plannir::jobs::worker::{Handlers, RunConfig, run};
use plannir::privacy::{DELETION_JOB_KIND, DeletionHandler, RETENTION_JOB_KIND, RetentionHandler};
use plannir::reminders::REMINDER_JOB_KIND;
use plannir::reminders::dispatch::{
    DEPTH_ALERT_THRESHOLD, DEPTH_TICK_SECS, ReminderDispatchHandler, check_depth,
};
use plannir::shutdown::{self, Shutdown};
use plannir::storage;
use plannir::telemetry;
use plannir::voice::confirm::VoiceProcessHandler;
use plannir::voice::intake::VOICE_JOB_KIND;
use uuid::Uuid;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let config = Config::load();
    telemetry::init(&config)?;

    let pool = db::create_pool(config.database_url.expose(), &PoolConfig::default()).await?;

    let shutdown = Shutdown::new();
    shutdown::watch_os_signals(shutdown.clone());

    let store = storage::from_config(&config);
    let sender = build_sender(&config, shutdown.clone());

    // P5-T5c: алерт о серии неудачных синхронизаций идёт через ту же очередь
    // отправки, что и превью подтверждения (лимиты и остановка — её забота).
    // Собирается до передачи очереди обработчику голосовых: он её забирает.
    let alert: Option<Arc<dyn NotifyAlert>> = sender
        .clone()
        .map(|sender| Arc::new(BotAlert { sender }) as Arc<dyn NotifyAlert>);

    // P6-T1b: отправка напоминаний забирает очередь отправки себе, а алерт о
    // глубине очереди идёт тем же каналом, что у синхронизации (P5-T5c) — оба
    // клонируем до того, как очередь уйдёт обработчику голосовых.
    let dispatch_sender = sender.clone();
    let depth_alert = alert.clone();

    let mut handlers = Handlers::new();
    handlers.register(
        VOICE_JOB_KIND,
        Arc::new(VoiceProcessHandler::new(
            pool.clone(),
            config.clone(),
            store.clone(),
            sender,
        )),
    );
    // P5-T5: синхронизация календаря. Провайдер в v1 один — CalDAV (D7);
    // подключения `google` обработчик отвергает постоянным отказом.
    // Провайдер один на процесс: он без состояния (P5-T3).
    let provider: Arc<dyn plannir::calendar::provider::CalendarProvider> =
        Arc::new(CalDavProvider::new());
    handlers.register(
        SYNC_JOB_KIND,
        Arc::new(
            CalendarSyncHandler::new(pool.clone(), provider.clone(), keyring_from_env())
                .with_notifier(alert),
        ),
    );
    // P5-T6: чистка календаря при отключении — задача, а не работа HTTP-запроса
    // (`DELETE /calendars/{id}` только выключает подключение и ставит её).
    handlers.register(
        PURGE_JOB_KIND,
        Arc::new(CalendarPurgeHandler::new(
            pool.clone(),
            provider.clone(),
            keyring_from_env(),
        )),
    );
    // t_8a0b02a2 · блокер 3: очистка серверных событий при понижении до read
    // с cleanupRemote=true. Строка подключения остаётся, удаляются только события.
    handlers.register(
        CLEANUP_REMOTE_JOB_KIND,
        Arc::new(CalendarCleanupRemoteHandler::new(
            pool.clone(),
            provider.clone(),
            keyring_from_env(),
        )),
    );
    // P6-T1b: напоминание — обычный обработчик вида `reminder.send`. Повторная
    // проверка задачи (удалена/завершена/уведомления выключены), джиттер и
    // перевод отказа отправки в ретраи — его забота (см. reminders::dispatch).
    handlers.register(
        REMINDER_JOB_KIND,
        Arc::new(ReminderDispatchHandler::new(pool.clone(), dispatch_sender)),
    );
    // P8-T1: удаление данных по требованию субъекта (152-ФЗ). Хранилище то же,
    // что у приёма аудио: без него задача удаления не выполнится (временный
    // отказ), потому что удалять объекты нечем.
    handlers.register(
        DELETION_JOB_KIND,
        Arc::new(DeletionHandler::new(pool.clone(), store.clone())),
    );
    // P8-T1: ретеншн — аудио 7 суток, следы очереди 7 суток, аудит 90 суток.
    handlers.register(
        RETENTION_JOB_KIND,
        Arc::new(RetentionHandler::new(pool.clone(), store)),
    );
    if handlers.is_empty() {
        tracing::warn!(
            "jobs: обработчики не зарегистрированы — очередь ждёт их появления, задачи не берутся"
        );
    }

    // P8-T1: первый проход ретеншна на сегодня. Ключ идемпотентности — сутки
    // UTC, поэтому перезапуск воркера второй строки не создаёт, а после
    // успешного прохода следующий ставит сам обработчик (+24 часа). Ждать
    // внешнего планировщика (cron/systemd timer) не нужно: расписание живёт в
    // очереди, и оно переживает перезапуск процесса.
    match plannir::privacy::schedule_retention(&pool, chrono::Utc::now()).await {
        Ok(Some(id)) => tracing::info!(job_id = id, "jobs: проход ретеншна поставлен"),
        Ok(None) => tracing::info!("jobs: проход ретеншна на сегодня уже поставлен"),
        Err(err) => tracing::warn!(error = %err, "jobs: проход ретеншна не поставлен"),
    }

    // P5-T5c: плановое выравнивание. Подключение, по которому сутки не было
    // триггеров, всё равно синхронизируется; ключ идемпотентности — сутки,
    // поэтому повторный тик вторую строку не создаёт.
    let realign_pool = pool.clone();
    let realign_shutdown = shutdown.clone();
    tokio::spawn(async move {
        loop {
            if realign_shutdown.is_stopping() {
                break;
            }
            match realign_connections(&realign_pool).await {
                Ok(0) => {}
                Ok(queued) => {
                    tracing::info!(queued, "jobs: выравнивание календарей поставлено");
                }
                Err(err) => {
                    tracing::warn!(error = %err, "jobs: выравнивание календарей не поставлено");
                }
            }
            tokio::time::sleep(Duration::from_secs(REALIGN_TICK_SECS)).await;
        }
    });

    // P6-T1b: глубина очереди напоминаний. Метрика — строка лога (сборщика
    // метрик в проекте нет), алерт при переполнении — очередь отправки бота
    // оператору; если `ADMIN_TG_ID` не задан, остаётся предупреждение в логе.
    let depth_pool = pool.clone();
    let depth_shutdown = shutdown.clone();
    let operator_tg_id = config.admin_tg_id;
    tokio::spawn(async move {
        loop {
            if depth_shutdown.is_stopping() {
                break;
            }
            match check_depth(
                &depth_pool,
                depth_alert.as_deref(),
                operator_tg_id,
                DEPTH_ALERT_THRESHOLD,
            )
            .await
            {
                Ok(report) if report.alerted => {
                    tracing::warn!(
                        depth = report.depth,
                        threshold = DEPTH_ALERT_THRESHOLD,
                        "jobs: очередь напоминаний переполнена"
                    );
                }
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!(error = %err, "jobs: глубина очереди напоминаний не измерена");
                }
            }
            tokio::time::sleep(Duration::from_secs(DEPTH_TICK_SECS)).await;
        }
    });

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

/// Канал алертов синхронизации: очередь отправки бота (P5-T5c).
///
/// Собирается только при наличии токена и Redis — без них синхронизация
/// работает как раньше, но о серии неудач сообщает лишь лог.
struct BotAlert {
    /// Очередь отправки (лимиты, остановка, дедупликация — её забота).
    sender: Arc<SendQueue>,
}

impl NotifyAlert for BotAlert {
    fn alert<'a>(&'a self, tg_user_id: i64, user_id: Uuid, text: String) -> AlertFuture<'a> {
        Box::pin(async move {
            // Ключ дедупликации — на пользователя и текст: повторная отправка
            // того же алерта лимитером не удвоится.
            let key = format!("calendar-sync-alert:{user_id}:{text}");
            let request = SendRequest::new(tg_user_id, tg_user_id, &key, &text);
            self.sender
                .send(request)
                .await
                .map(|_| ())
                .map_err(|err| err.to_string())
        })
    }
}

// Ключи конверта секретов календаря — общий помощник библиотеки
// (`plannir::calendar::keyring_from_env`): тот же ключ читает HTTP-сервис,
// когда создаётся подключение из Mini App (P5-T6).
