//! Общее состояние приложения (P0-T5): конфиг, пул PostgreSQL, клиент Redis.
//!
//! `redis::Client` хранится в состоянии, а соединение создаётся по требованию —
//! поэтому состояние собирается даже при недоступном Redis, а проверка готовности
//! честно отдаёт 503.
//!
//! Семантика ошибок: недоступная зависимость — это «не готов» (`NotReady` → 503),
//! а не внутренняя ошибка. Детали (текст ошибки драйвера) уходят в лог.

use std::sync::Arc;
use std::time::Duration;

use redis::aio::MultiplexedConnection;
use sqlx::PgPool;

use crate::bot::api::BotApi;
use crate::bot::webhook::{LoggingUpdateHandler, UpdateHandler};
use crate::config::Config;
use crate::crypto::envelope::Keyring;
use crate::error::AppError;
use crate::shutdown::Shutdown;
use crate::storage::ObjectStore;

/// Таймаут проверок готовности (PG/Redis) для `/readyz`.
pub const READINESS_TIMEOUT: Duration = Duration::from_secs(2);

/// Разделяемое состояние HTTP-слоя.
#[derive(Clone)]
pub struct AppState {
    inner: Arc<Inner>,
}

struct Inner {
    config: Config,
    pool: PgPool,
    redis: redis::Client,
    shutdown: Shutdown,
    updates: Arc<dyn UpdateHandler>,
    storage: Option<Arc<dyn ObjectStore>>,
    /// Клиент Bot API (уведомление владельцу, §8 ТЗ); `None` — не сконфигурирован.
    bot_api: Option<Arc<BotApi>>,
    /// Ключи конверта секретов календаря (P5-T6); `None` — создание
    /// подключения из Mini App отвечает 503, а не пишет пароль открытым текстом.
    calendar_keyring: Option<Keyring>,
}

impl AppState {
    /// Собрать состояние с обработчиком апдейтов по умолчанию.
    ///
    /// Команды бота подключаются на P3-T2 через [`AppState::with_updates`].
    pub fn new(config: Config, pool: PgPool, redis: redis::Client) -> Self {
        Self::with_updates(config, pool, redis, Arc::new(LoggingUpdateHandler))
    }

    /// Собрать состояние с заданным обработчиком апдейтов (webhook, P3-T1).
    pub fn with_updates(
        config: Config,
        pool: PgPool,
        redis: redis::Client,
        updates: Arc<dyn UpdateHandler>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                config,
                pool,
                redis,
                shutdown: Shutdown::new(),
                updates,
                storage: None,
                bot_api: None,
                calendar_keyring: None,
            }),
        }
    }

    /// Подключить приватное объектное хранилище (P4-T2).
    ///
    /// Без хранилища приём аудио отвечает 503: независимые от него маршруты
    /// работают как прежде.
    pub fn with_storage(mut self, storage: Option<Arc<dyn ObjectStore>>) -> Self {
        match Arc::get_mut(&mut self.inner) {
            Some(inner) => inner.storage = storage,
            // Состояние уже разделено — вернуть хранилище некуда: пишем в лог,
            // а не паникуем (`expect` на живом пути запрещён).
            None => tracing::warn!(
                "storage: состояние уже разделено — объектное хранилище не подключено"
            ),
        }
        self
    }

    /// Конфигурация сервиса.
    pub fn config(&self) -> &Config {
        &self.inner.config
    }

    /// Подключить ключи конверта секретов календаря (P5-T6).
    ///
    /// Без них создание подключения отвечает 503: сохранить пароль приложения
    /// можно только конвертом AES-256-GCM.
    pub fn with_calendar_keyring(mut self, keyring: Option<Keyring>) -> Self {
        match Arc::get_mut(&mut self.inner) {
            Some(inner) => inner.calendar_keyring = keyring,
            // Состояние уже разделено — вернуть ключи некуда: пишем в лог, а не
            // паникуем (`expect` на живом пути запрещён).
            None => {
                tracing::warn!("календарь: состояние уже разделено — ключи конверта не подключены")
            }
        }
        self
    }

    /// Подключить клиент Bot API (уведомление владельцу, §8 ТЗ).
    ///
    /// Без него `POST /api/v1/feedback` создаёт заявку без уведомления и логом.
    pub fn with_bot_api(mut self, bot_api: Option<Arc<BotApi>>) -> Self {
        match Arc::get_mut(&mut self.inner) {
            Some(inner) => inner.bot_api = bot_api,
            // Состояние уже разделено — вернуть клиент некуда: пишем в лог,
            // а не паникуем (`expect` на живом пути запрещён).
            None => tracing::warn!("bot_api: состояние уже разделено — клиент не подключён"),
        }
        self
    }

    /// Клиент Bot API; `None` — не сконфигурирован (уведомления отключаются).
    pub fn bot_api(&self) -> Option<&Arc<BotApi>> {
        self.inner.bot_api.as_ref()
    }

    /// Ключи конверта секретов календаря; `None` — не сконфигурированы (P5-T6).
    pub fn calendar_keyring(&self) -> Option<&Keyring> {
        self.inner.calendar_keyring.as_ref()
    }

    /// Пул PostgreSQL.
    pub fn pool(&self) -> &PgPool {
        &self.inner.pool
    }

    /// Клиент Redis (соединение берётся по требованию).
    pub fn redis_client(&self) -> &redis::Client {
        &self.inner.redis
    }

    /// Сигнал остановки и счётчик дренажа (P3-T1).
    pub fn shutdown(&self) -> &Shutdown {
        &self.inner.shutdown
    }

    /// Обработчик принятых апдейтов Telegram (P3-T1).
    pub fn updates(&self) -> &Arc<dyn UpdateHandler> {
        &self.inner.updates
    }

    /// Приватное объектное хранилище; `None` — не сконфигурировано (P4-T2).
    pub fn storage(&self) -> Option<&Arc<dyn ObjectStore>> {
        self.inner.storage.as_ref()
    }

    /// Соединение с Redis: создаётся по требованию, с таймаутом.
    ///
    /// # Ошибки
    /// `AppError::NotReady` — Redis недоступен или не ответил за [`READINESS_TIMEOUT`].
    pub async fn redis_connection(&self) -> Result<MultiplexedConnection, AppError> {
        match tokio::time::timeout(
            READINESS_TIMEOUT,
            self.inner.redis.get_multiplexed_async_connection(),
        )
        .await
        {
            Ok(Ok(conn)) => Ok(conn),
            Ok(Err(err)) => {
                tracing::warn!(error = %err, "redis: подключение не удалось");
                Err(AppError::NotReady("redis: недоступен"))
            }
            Err(_) => Err(AppError::NotReady("redis: таймаут подключения")),
        }
    }

    /// Готовность сервиса: PostgreSQL отвечает `SELECT 1`, Redis — `PONG`.
    ///
    /// # Ошибки
    /// `AppError::NotReady` — любая из зависимостей не готова (HTTP-код 503).
    pub async fn readiness(&self) -> Result<(), AppError> {
        match tokio::time::timeout(
            READINESS_TIMEOUT,
            sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(&self.inner.pool),
        )
        .await
        {
            Ok(Ok(1)) => {}
            Ok(Ok(_)) => return Err(AppError::NotReady("postgres: неожиданный ответ")),
            Ok(Err(err)) => {
                tracing::warn!(error = %err, "readiness: postgres недоступен");
                return Err(AppError::NotReady("postgres: недоступен"));
            }
            Err(_) => return Err(AppError::NotReady("postgres: таймаут")),
        }

        let mut conn = self.redis_connection().await?;
        match tokio::time::timeout(
            READINESS_TIMEOUT,
            redis::cmd("PING").query_async::<String>(&mut conn),
        )
        .await
        {
            Ok(Ok(pong)) if pong == "PONG" => {}
            Ok(Ok(_)) => return Err(AppError::NotReady("redis: неожиданный ответ")),
            Ok(Err(err)) => {
                tracing::warn!(error = %err, "readiness: redis не ответил на PING");
                return Err(AppError::NotReady("redis: не отвечает"));
            }
            Err(_) => return Err(AppError::NotReady("redis: таймаут ответа")),
        }
        Ok(())
    }
}
