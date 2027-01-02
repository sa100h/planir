//! Слоты занятости календаря (v0.8.0-3).

use chrono::{DateTime, Utc};
use sqlx::PgPool;
use uuid::Uuid;

/// Слот занятости из БД.
#[derive(Debug, Clone)]
pub struct BusySlotRecord {
    /// Первичный ключ.
    pub id: Uuid,
    /// Подключение.
    pub connection_id: Uuid,
    /// Начало вхождения в UTC.
    pub starts_at: DateTime<Utc>,
    /// Окончание вхождения в UTC.
    pub ends_at: DateTime<Utc>,
    /// All-day.
    pub is_all_day: bool,
    /// SUMMARY.
    pub summary: Option<String>,
}

/// Прочитать слоты занятости пользователя за окно (v0.8.0-3).
///
/// # Ошибки
/// [`sqlx::Error`] — сбой запроса.
pub async fn list_busy_slots(
    pool: &PgPool,
    user_id: Uuid,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Result<Vec<BusySlotRecord>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT id, connection_id, starts_at, ends_at, is_all_day, summary \
         FROM calendar_busy_slots \
         WHERE user_id = $1 AND starts_at < $3 AND ends_at > $2 \
         ORDER BY starts_at",
    )
    .bind(user_id)
    .bind(from)
    .bind(to)
    .fetch_all(pool)
    .await?;

    use sqlx::Row as _;
    rows.iter()
        .map(|row| {
            Ok(BusySlotRecord {
                id: row.try_get("id")?,
                connection_id: row.try_get("connection_id")?,
                starts_at: row.try_get("starts_at")?,
                ends_at: row.try_get("ends_at")?,
                is_all_day: row.try_get("is_all_day")?,
                summary: row.try_get("summary")?,
            })
        })
        .collect()
}

/// Очистить слоты занятости для подключения (v0.8.0-3).
///
/// # Ошибки
/// [`sqlx::Error`] — сбой запроса.
pub async fn clear_busy_slots(pool: &PgPool, connection_id: Uuid) -> Result<u64, sqlx::Error> {
    let result = sqlx::query("DELETE FROM calendar_busy_slots WHERE connection_id = $1")
        .bind(connection_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected())
}
