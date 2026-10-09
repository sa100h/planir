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

use crate::bot::webhook::{LoggingUpdateHandler, UpdateHandler};
use crate::config::Config;
use crate::error::AppError;
use crate::shutdown::Shutdown;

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
            }),
        }
    }

    /// Конфигурация сервиса.
    pub fn config(&self) -> &Config {
        &self.inner.config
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
