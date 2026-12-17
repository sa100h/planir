//! Точка входа HTTP-сервиса (P0-T5, P3-T1).
//!
//! Поднимает axum-сервер (health-эндпоинты, лимит тела, request-id, трейсинг,
//! webhook-маршрут — P3-T1), пул PostgreSQL, клиент Redis и корректно
//! завершается по SIGINT/SIGTERM:
//!
//! 1. сигнал → [`plannir::shutdown::Shutdown::trigger`] (новые апдейты и
//!    соединения не принимаются);
//! 2. `axum` доводит текущие запросы;
//! 3. [`plannir::shutdown::Shutdown::wait_idle`] ждёт задачи, запущенные
//!    обработчиками принятых апдейтов (ТЗ §7: «после shutdown — update_id в
//!    Redis»; незавершённый дренаж виден в логе).
//!
//! С `--register-webhook` сервис при старте вызывает `setWebhook` и печатает
//! `getWebhookInfo` (нужны `TELEGRAM_BOT_TOKEN`, `WEBHOOK_PATH_TOKEN`,
//! `WEBHOOK_SECRET_TOKEN`, `WEBHOOK_PUBLIC_URL`).
//!
//! С `--migrate` сервис применяет миграции к базе (`plannir::db::run_migrations`)
//! и завершается с кодом 0, **не** поднимая HTTP-сервер. Это отдельный шаг
//! деплоя: контейнерный стенд запускает его как одноразовый сервис
//! (`deploy/compose.yaml`: `migrate`) до старта `app`. Повторный прогон
//! идемпотентен — `sqlx` пропускает уже применённые миграции.

use std::error::Error;
use std::sync::Arc;

use plannir::bot::handlers::Dispatcher;
use plannir::bot::webhook::{WebhookApi, WebhookSettings, is_clean};
use plannir::config::Config;
use plannir::db::{self, PoolConfig};
use plannir::http;
use plannir::shutdown::{self, DRAIN_TIMEOUT};
use plannir::state::AppState;
use plannir::telemetry;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let config = Config::load();
    telemetry::init(&config)?;

    // `--migrate`: отдельный шаг деплоя до старта приложения — применить
    // миграции и завершиться, не поднимая HTTP-сервер (deploy/compose.yaml:
    // одноразовый сервис `migrate`).
    if config.migrate {
        run_migrations_command(&config).await?;
        return Ok(());
    }

    // Конфигурация webhook-а проверяется до старта: неверный скрытый путь не
    // должен превращаться в молчаливо недоступный маршрут.
    let webhook = WebhookSettings::from_config(&config)?;
    if let Some(settings) = &webhook {
        tracing::info!(path = settings.path(), "webhook настроен");
    }
    if config.register_webhook {
        register_webhook(&config, webhook.as_ref()).await?;
    }

    let pool = db::create_pool(config.database_url.expose(), &PoolConfig::default()).await?;
    let redis = redis::Client::open(config.redis_url.expose())?;
    let state = build_state(&config, pool, redis);

    // P9-T2: экспозиция метрикас Prometheus (`/metrics` — best-effort: лог при отказе;
    // worker-сервис продолжает работу, даже если exposition не включена).
    if let Err(err) = plannir::metrics::install() {
        tracing::warn!(error = %err, "metrics: exposition не включена — /metrics не отвечает");
    }

    let listener = tokio::net::TcpListener::bind(config.bind_addr).await?;
    tracing::info!(addr = %listener.local_addr()?, "HTTP-сервис запущен");

    let stop = state.shutdown().clone();
    shutdown::watch_os_signals(stop.clone());
    let mut token = stop.token();

    // `ConnectInfo<SocketAddr>` обязателен: лимитер берёт из него адрес сокет-пира,
    // чтобы решить, доверять ли заголовкам прокси (`TRUSTED_PROXY_CIDRS`). Без него
    // пир не виден вовсе и субъект лимита вырождается в `anon:unknown` для всех.
    axum::serve(
        listener,
        http::router(state).into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(async move { token.cancelled().await })
    .await?;

    // Принятые апдейты обрабатываются вне ответа Telegram: ждём их отдельно.
    if stop.in_flight() > 0 {
        tracing::info!(
            in_flight = stop.in_flight(),
            "ждём завершения принятых апдейтов"
        );
    }
    if stop.wait_idle(DRAIN_TIMEOUT).await {
        tracing::info!("дренаж завершён: незавершённой работы нет");
    } else {
        tracing::warn!(
            in_flight = stop.in_flight(),
            "дренаж не успел: незавершённая работа осталась"
        );
    }

    tracing::info!("HTTP-сервис остановлен");
    Ok(())
}

/// Состояние сервиса: с токеном бота подключаются команды (P3-T2), без токена
/// апдейты только логируются — но принимаются и дедуплицируются одинаково.
fn build_state(config: &Config, pool: sqlx::PgPool, redis: redis::Client) -> AppState {
    // Объектное хранилище (P4-T2): одно на сервис — и HTTP-приём, и бот.
    let store = plannir::storage::from_config(config);
    if store.is_none() {
        tracing::warn!("storage: S3 не сконфигурирован — приём аудио недоступен");
    }
    // Ключи конверта календаря (P5-T6): без них создание подключения из Mini App
    // отвечает 503 — пароль приложения открытым текстом не пишется.
    let keyring = plannir::calendar::keyring_from_env();
    if keyring.is_none() {
        tracing::warn!(
            "календарь: CALENDAR_ENCRYPTION_KEY не задан — подключение из Mini App недоступно"
        );
    }

    let Some(token) = config.telegram_bot_token.clone() else {
        tracing::warn!(
            "бот: TELEGRAM_BOT_TOKEN не задан — команды не отвечают, апдейты только в логе"
        );
        return AppState::new(config.clone(), pool, redis)
            .with_storage(store)
            .with_calendar_keyring(keyring);
    };

    // Один BotApi на сервис: диспетчер и HTTP-роутеры (уведомление владельцу, §8).
    let bot_api = Arc::new(plannir::bot::BotApi::new(token));
    let dispatcher = Dispatcher::new(pool.clone(), bot_api.as_ref().clone(), config)
        .with_storage(store.clone())
        .with_redis(redis.clone());
    tracing::info!("бот: команды включены (/start, /tasks, /settings, /calendar)");
    AppState::with_updates(config.clone(), pool, redis, Arc::new(dispatcher))
        .with_storage(store)
        .with_bot_api(Some(bot_api))
        .with_calendar_keyring(keyring)
}

/// `--migrate`: создать пул к базе, применить миграции, доложить результат и
/// завершиться. Пул закрывается при выходе из области — соединение не удерживаем.
///
/// # Ошибки
/// Возвращает ошибку, если база недоступна или миграция сломалась; код
/// возврата процесса — 1 (не 0), чтобы `service_completed_successfully` в
/// compose не пропустил сломанный шаг.
async fn run_migrations_command(config: &Config) -> Result<(), Box<dyn Error>> {
    let pool = db::create_pool(config.database_url.expose(), &PoolConfig::default()).await?;
    db::run_migrations(&pool).await?;
    // Явное закрытие пула до возврата из main.
    pool.close().await;
    tracing::info!("--migrate: миграции применены, завершение");
    Ok(())
}

/// Зарегистрировать webhook в Telegram (`setWebhook`) и показать состояние.
async fn register_webhook(
    config: &Config,
    webhook: Option<&WebhookSettings>,
) -> Result<(), Box<dyn Error>> {
    let settings =
        webhook.ok_or("--register-webhook требует WEBHOOK_PATH_TOKEN и WEBHOOK_SECRET_TOKEN")?;
    let url = settings
        .webhook_url()
        .ok_or("--register-webhook требует WEBHOOK_PUBLIC_URL")?;
    let token = config
        .telegram_bot_token
        .clone()
        .ok_or("--register-webhook требует TELEGRAM_BOT_TOKEN")?;

    let api = WebhookApi::new(token);
    api.set_webhook(&url, settings.secret(), false).await?;

    let info = api.get_webhook_info().await?;
    tracing::info!(
        pending_update_count = info.pending_update_count,
        clean = is_clean(&info, &url),
        "webhook зарегистрирован"
    );
    Ok(())
}
