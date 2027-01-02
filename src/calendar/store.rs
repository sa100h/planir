//! P5-T6: хранилище подключений календаря.
//!
//! SQL подключений живёт здесь, а не в HTTP-обработчиках: маршрут Mini App
//! работает с подключением как с объектом домена (создать, перечислить,
//! выключить, убрать строку), а запросы в слое HTTP повторили бы раскладку
//! `tasks`/`users`, где маршрут разговаривает с репозиторием.
//!
//! Секретов этот модуль не знает: `config` читается как `Value` и передаётся
//! тому, кто умеет его расшифровывать ([`crate::calendar::sync`]).

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

/// Провайдер, реализованный в v1 (Google перенесён в v1.1, решение D7).
pub const PROVIDER_CALDAV: &str = "caldav";

/// Режимы доступа к календарю (v0.8.0-3, t_45356f10 · блокер 1/3).
///
/// Значения совпадают с CHECK-констрейнтом миграции
/// `20270103000000_calendar_access_mode.sql`; валидация в HTTP-слое
/// использует эти же константы, чтобы 422 не расходился с 500 из БД.
pub const ACCESS_READ: &str = "read";
/// Режим `write`: двусторонняя синхронизация (прежнее поведение).
pub const ACCESS_WRITE: &str = "write";
/// Режим `read_write`: чтение занятости + запись задач.
pub const ACCESS_READ_WRITE: &str = "read_write";

/// Папка календаря по умолчанию для подключения из Mini App.
pub const DEFAULT_FOLDER: &str = "/tasks";

/// Подключение календаря без секретов — то, что видит пользователь.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    /// Первичный ключ подключения.
    pub id: Uuid,
    /// Провайдер (`caldav`; `google` в v1 отвергается).
    pub provider: String,
    /// Папка календаря у провайдера.
    pub folder: String,
    /// Режим доступа (v0.8.0-3): `read`, `write`, `read_write`.
    pub access_mode: String,
    /// Отображаемое имя календаря (v0.8.0-3).
    pub display_name: Option<String>,
    /// Подключение активно: по нему идёт синхронизация.
    pub active: bool,
    /// Время последней успешной синхронизации.
    pub last_sync_at: Option<DateTime<Utc>>,
    /// Когда подключение создано.
    pub created_at: DateTime<Utc>,
}

/// Строка подключения вместе с `config` — для задач очереди.
///
/// `config` может нести конверт секретов, поэтому структура не попадает в
/// HTTP-ответы: наружу уходит только [`Connection`].
#[derive(Debug, Clone)]
pub struct ConnectionWithConfig {
    /// Подключение без секретов.
    pub connection: Connection,
    /// Владелец подключения.
    pub user_id: Uuid,
    /// JSONB: конверт секретов или открытые поля (dev-стенд).
    pub config: Value,
}

/// Прочитать подключение из строки выборки.
fn from_row(row: &sqlx::postgres::PgRow) -> Result<Connection, sqlx::Error> {
    use sqlx::Row as _;
    Ok(Connection {
        id: row.try_get("id")?,
        provider: row.try_get("provider")?,
        folder: row.try_get("folder")?,
        access_mode: row.try_get("access_mode")?,
        display_name: row.try_get("display_name")?,
        active: row.try_get("active")?,
        last_sync_at: row.try_get("last_sync_at")?,
        created_at: row.try_get("created_at")?,
    })
}

/// Создать подключение.
///
/// `config` приходит уже готовым (конверт или открытые поля): шифрование —
/// забота вызывающего, у которого есть [`crate::crypto::envelope::Keyring`].
///
/// # Ошибки
/// [`sqlx::Error`] — сбой запроса (в том числе отказ ограничения провайдера).
pub async fn create(
    pool: &PgPool,
    user_id: Uuid,
    provider: &str,
    folder: &str,
    access_mode: &str,
    display_name: Option<&str>,
    config: &Value,
) -> Result<Connection, sqlx::Error> {
    let row = sqlx::query(
        "INSERT INTO calendar_connections (user_id, provider, folder, access_mode, display_name, config) \
         VALUES ($1, $2, $3, $4, $5, $6::jsonb) \
         RETURNING id, provider, folder, access_mode, display_name, active, last_sync_at, created_at",
    )
    .bind(user_id)
    .bind(provider)
    .bind(folder)
    .bind(access_mode)
    .bind(display_name)
    .bind(config)
    .fetch_one(pool)
    .await?;
    from_row(&row)
}

/// Подключения пользователя: сначала свежие.
///
/// # Ошибки
/// [`sqlx::Error`] — сбой запроса.
pub async fn list(pool: &PgPool, user_id: Uuid) -> Result<Vec<Connection>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT id, provider, folder, access_mode, display_name, active, last_sync_at, created_at FROM calendar_connections WHERE user_id = $1 ORDER BY created_at DESC"
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    rows.iter().map(from_row).collect()
}

/// Подключение пользователя по `id` — любое, включая выключенное.
///
/// # Ошибки
/// [`sqlx::Error`] — сбой запроса.
pub async fn get(
    pool: &PgPool,
    user_id: Uuid,
    connection_id: Uuid,
) -> Result<Option<Connection>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT id, provider, folder, access_mode, display_name, active, last_sync_at, created_at FROM calendar_connections WHERE user_id = $1 AND id = $2"
    )
    .bind(user_id)
    .bind(connection_id)
    .fetch_optional(pool)
    .await?;
    row.as_ref().map(from_row).transpose()
}

/// Подключение по `id` вместе с `config` — без фильтра владельца.
///
/// Вызывается задачей очереди: владельца видит сама строка, а подключение
/// приходит из `payload`-а, который поставил HTTP-слой после проверки прав.
///
/// # Ошибки
/// [`sqlx::Error`] — сбой запроса.
pub async fn load_with_config(
    pool: &PgPool,
    connection_id: Uuid,
) -> Result<Option<ConnectionWithConfig>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT id, provider, folder, access_mode, display_name, active, last_sync_at, created_at, user_id, config FROM calendar_connections WHERE id = $1"
    )
    .bind(connection_id)
    .fetch_optional(pool)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let connection = from_row(&row)?;
    use sqlx::Row as _;
    Ok(Some(ConnectionWithConfig {
        connection,
        user_id: row.try_get("user_id")?,
        config: row.try_get("config")?,
    }))
}

/// Выключить подключение (`active = false`).
///
/// Возвращает выключенную строку; `None` — подключения нет, оно чужое или уже
/// выключено. Отдельного «удалить» здесь нет намеренно: строку убирает задача
/// `calendar.purge` после чистки календаря, иначе она потеряет `config` для
/// подключения к провайдеру.
///
/// # Ошибки
/// [`sqlx::Error`] — сбой запроса.
pub async fn deactivate(
    pool: &PgPool,
    user_id: Uuid,
    connection_id: Uuid,
) -> Result<Option<Connection>, sqlx::Error> {
    let row = sqlx::query(
        "UPDATE calendar_connections SET active = false \
         WHERE user_id = $1 AND id = $2 AND active \
         RETURNING id, provider, folder, access_mode, display_name, active, last_sync_at, created_at",
    )
    .bind(user_id)
    .bind(connection_id)
    .fetch_optional(pool)
    .await?;
    row.as_ref().map(from_row).transpose()
}

/// Обновить `access_mode` и `display_name` подключения (v0.8.0-3).
///
/// Возвращает обновлённую строку; `None` — подключения нет или оно чужое.
///
/// # Ошибки
/// [`sqlx::Error`] — сбой запроса.
pub async fn update_access(
    pool: &PgPool,
    user_id: Uuid,
    connection_id: Uuid,
    access_mode: Option<&str>,
    display_name: Option<&str>,
) -> Result<Option<Connection>, sqlx::Error> {
    let row = sqlx::query(
        "UPDATE calendar_connections SET \
           access_mode = COALESCE($3, access_mode), \
           display_name = COALESCE($4, display_name) \
         WHERE user_id = $1 AND id = $2 \
         RETURNING id, provider, folder, access_mode, display_name, active, last_sync_at, created_at",
    )
    .bind(user_id)
    .bind(connection_id)
    .bind(access_mode)
    .bind(display_name)
    .fetch_optional(pool)
    .await?;
    row.as_ref().map(from_row).transpose()
}

/// Убрать строки привязок подключения.
///
/// # Ошибки
/// [`sqlx::Error`] — сбой запроса.
pub async fn drop_events(pool: &PgPool, connection_id: Uuid) -> Result<u64, sqlx::Error> {
    let result = sqlx::query("DELETE FROM calendar_events WHERE connection_id = $1")
        .bind(connection_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected())
}

/// Убрать строку подключения.
///
/// # Ошибки
/// [`sqlx::Error`] — сбой запроса.
pub async fn remove(pool: &PgPool, connection_id: Uuid) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM calendar_connections WHERE id = $1")
        .bind(connection_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() > 0)
}
