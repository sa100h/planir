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

use crate::config::Config;
use crate::error::AppError;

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
}

impl AppState {
    /// Собрать состояние.
    pub fn new(config: Config, pool: PgPool, redis: redis::Client) -> Self {
        Self {
            inner: Arc::new(Inner {
                config,
                pool,
                redis,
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
