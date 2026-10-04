//! «Планир» — модуль управления соединениями с базой данных и миграциями.
//!
//! P0-T3: создание `sqlx::PgPool` из конфига/перем.окружения, применение
//! миграций (compile-time `sqlx::migrate!`), RBI/таймауты пула.
//!
//! Реальные секреты (DATABASE_URL) — в systemd credentials / secret-менеджере
//! (prod), а не в коде (см. §12 ТЗ).

use std::time::Duration;

use sqlx::postgres::{PgPool, PgPoolOptions};

/// Настройки пула соединений.
#[derive(Clone, Debug)]
pub struct PoolConfig {
    /// Максимальное число соединений в пуле.
    pub max_connections: u32,
    /// Минимальное число соединений в пуле.
    pub min_connections: u32,
    /// Таймаут ожидания ответа в idle-соединении (0 = отключено).
    pub idle_timeout: Duration,
}

impl Default for PoolConfig {
    fn default() -> Self {
        Self {
            max_connections: 10,
            min_connections: 0,
            idle_timeout: Duration::from_secs(30 * 60),
        }
    }
}

/// Создать `PgPool` из строки подключения.
///
/// # Ошибки
/// Возвращает ошибку, если не удалось установить хотя бы одно соединение
/// (таймаут, неверные учётные данные, БД недоступна).
pub async fn create_pool(database_url: &str, cfg: &PoolConfig) -> Result<PgPool, sqlx::Error> {
    let pool = PgPoolOptions::new()
        .max_connections(cfg.max_connections)
        .min_connections(cfg.min_connections)
        .idle_timeout(cfg.idle_timeout)
        .connect(database_url)
        .await?;
    Ok(pool)
}

/// Создать `PgPool` из переменной окружения `DATABASE_URL` и настроек по умолчанию.
///
/// # Ошибки
/// Возвращает ошибку `Missing DATABASE_URL`, если переменная не задана.
pub async fn create_pool_from_env() -> Result<PgPool, sqlx::Error> {
    let database_url = std::env::var("DATABASE_URL")
        .map_err(|_| sqlx::Error::Configuration(Box::new(MissingDatabaseUrl)))?;
    create_pool(&database_url, &PoolConfig::default()).await
}

/// Ошибка: не задана переменная окружения `DATABASE_URL`.
#[derive(Debug)]
pub struct MissingDatabaseUrl;

impl std::error::Error for MissingDatabaseUrl {}

impl std::fmt::Display for MissingDatabaseUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DATABASE_URL не задана")
    }
}

/// Применить все миграции из директории `migrations/` к подключённой БД.
///
/// Использует compile-time макрос `sqlx::migrate!` (директория резолвится
/// относительно `CARGO_MANIFEST_DIR`). Применение уже применённых миграций —
/// безоопасно (идемпотентно): sqlx проверяет `applied` таблицу
/// `__sqlx_migrations` и пропускает их.
///
/// # Ошибки
/// Возвращает ошибку если миграция сломалась или БД недоступна.
pub async fn run_migrations(pool: &PgPool) -> Result<(), sqlx::migrate::MigrateError> {
    // `sqlx::migrate!` требует literal-диреторию; резолвится относительно
    // CARGO_MANIFEST_DIR. Вместо переменной — используем literal напрямую.
    sqlx::migrate!("./migrations").run(pool).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_pool_config_has_sane_bounds() {
        let cfg = PoolConfig::default();
        assert!(cfg.max_connections >= 1);
        assert!(cfg.min_connections <= cfg.max_connections);
        assert!(cfg.idle_timeout.as_secs() >= 1);
    }

    #[test]
    fn missing_database_url_display_is_human_readable() {
        let err = MissingDatabaseUrl;
        assert!(err.to_string().contains("DATABASE_URL"));
    }
}
