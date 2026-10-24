//! Доступ к таблице `pending_confirms`: запись, чтение, правка, истечение.
//!
//! Вынесено из `mod.rs`, чтобы модуль не держал вместе SQL и job-пайплайн:
//! вся работа с таблицей — здесь, `mod.rs` вызывает эти функции по имени.

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::postgres::PgPool;
use uuid::Uuid;

use crate::error::AppError;

use super::{CHAT_TYPE_MINIAPP, CHAT_TYPE_PRIVATE, KEY_EDIT_ATTEMPTS, KEY_EDITING, PendingConfirm};

/// Записать подтверждение в `pending_confirms`.
///
/// # Ошибки
/// `AppError::BadRequest` — `chat_type` вне CHECK-а схемы (`private`/`miniapp`);
/// `AppError::Database` — сбой запроса.
pub async fn save_pending(
    pool: &PgPool,
    user_id: Uuid,
    tg_user_id: i64,
    chat_type: &str,
    payload: &Value,
    ttl_minutes: i64,
) -> Result<PendingConfirm, AppError> {
    if !matches!(chat_type, CHAT_TYPE_PRIVATE | CHAT_TYPE_MINIAPP) {
        return Err(AppError::BadRequest(
            "chat_type подтверждения — private или miniapp".to_owned(),
        ));
    }

    let row = sqlx::query(
        "INSERT INTO pending_confirms (user_id, tg_user_id, chat_type, payload, expires_at) \
         VALUES ($1, $2, $3, $4::jsonb, now() + make_interval(mins => $5::int)) \
         RETURNING id, user_id, tg_user_id, chat_type, payload, expires_at",
    )
    .bind(user_id)
    .bind(tg_user_id)
    .bind(chat_type)
    .bind(payload.to_string())
    // `make_interval(mins => …)` ждёт целое: секунды-дроби здесь не нужны, а
    // f64 в этом месте Postgres отвергает как несовпадение типов.
    .bind(i32::try_from(ttl_minutes).unwrap_or(i32::MAX))
    .fetch_one(pool)
    .await
    .map_err(|err| {
        tracing::error!(error = %err, "подтверждение не записано");
        AppError::Database(err)
    })?;

    PendingConfirm::from_row(&row)
}

/// Прочитать подтверждение.
///
/// Истёкшая строка удаляется и возвращается как `None`: подтверждать её нельзя,
/// а мусор в таблице не копится до общего прохода [`purge_expired`].
///
/// # Ошибки
/// `AppError::Database` — сбой запроса.
pub async fn load_pending(pool: &PgPool, id: Uuid) -> Result<Option<PendingConfirm>, AppError> {
    let row = sqlx::query(
        "SELECT id, user_id, tg_user_id, chat_type, payload, expires_at \
         FROM pending_confirms WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;

    let Some(row) = row else {
        return Ok(None);
    };
    let pending = PendingConfirm::from_row(&row)?;
    if !pending.is_expired(Utc::now()) {
        return Ok(Some(pending));
    }

    tracing::info!(pending_id = %id, "подтверждение истекло — строка удалена");
    delete_pending(pool, id).await?;
    Ok(None)
}

/// Удалить подтверждение (идемпотентно: отсутствие строки — не ошибка).
///
/// # Ошибки
/// `AppError::Database` — сбой запроса.
pub async fn delete_pending(pool: &PgPool, id: Uuid) -> Result<(), AppError> {
    sqlx::query("DELETE FROM pending_confirms WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Удалить все подтверждения со сроком не позже `now`; возвращает их число.
///
/// # Ошибки
/// `AppError::Database` — сбой запроса.
pub async fn purge_expired(pool: &PgPool, now: DateTime<Utc>) -> Result<u64, AppError> {
    let removed = sqlx::query("DELETE FROM pending_confirms WHERE expires_at <= $1")
        .bind(now)
        .execute(pool)
        .await?
        .rows_affected();
    Ok(removed)
}

/// Пометить, что ждём новую формулировку от пользователя.
///
/// # Ошибки
/// `AppError::Database` — сбой запроса.
pub async fn mark_editing(pool: &PgPool, id: Uuid, attempts: i32) -> Result<(), AppError> {
    let patch = json!({ KEY_EDITING: true, KEY_EDIT_ATTEMPTS: attempts });
    sqlx::query("UPDATE pending_confirms SET payload = payload || $2::jsonb WHERE id = $1")
        .bind(id)
        .bind(patch.to_string())
        .execute(pool)
        .await?;
    Ok(())
}

/// Последнее не истёкшее подтверждение, которое ждёт правки от `tg_user_id`.
///
/// # Ошибки
/// `AppError::Database` — сбой запроса.
pub async fn find_editing(
    pool: &PgPool,
    tg_user_id: i64,
) -> Result<Option<PendingConfirm>, AppError> {
    let row = sqlx::query(
        "SELECT id, user_id, tg_user_id, chat_type, payload, expires_at \
         FROM pending_confirms \
         WHERE tg_user_id = $1 AND payload->>'editing' = 'true' AND expires_at > now() \
         ORDER BY expires_at DESC LIMIT 1",
    )
    .bind(tg_user_id)
    .fetch_optional(pool)
    .await?;

    row.as_ref().map(PendingConfirm::from_row).transpose()
}

/// Живое (не истёкшее и не подтверждённое) подтверждение по загрузке.
///
/// Нужно пайплайну: повторная обработка той же задачи `voice.process` не должна
/// плодить второе подтверждение — у пользователя будет ровно одно превью.
///
/// # Ошибки
/// `AppError::Database` — сбой запроса.
pub async fn find_pending_for_upload(
    pool: &PgPool,
    user_id: Uuid,
    upload_id: Uuid,
) -> Result<Option<PendingConfirm>, AppError> {
    let row = sqlx::query(
        "SELECT id, user_id, tg_user_id, chat_type, payload, expires_at \
         FROM pending_confirms \
         WHERE user_id = $1 AND payload->>'upload_id' = $2 AND expires_at > now() \
           AND payload->>'consumed' IS DISTINCT FROM 'true' \
         ORDER BY expires_at DESC LIMIT 1",
    )
    .bind(user_id)
    .bind(upload_id.to_string())
    .fetch_optional(pool)
    .await?;

    row.as_ref().map(PendingConfirm::from_row).transpose()
}

/// Есть ли у пользователя активное подключение календаря.
///
/// # Ошибки
/// `AppError::Database` — сбой запроса.
pub async fn has_active_calendar(pool: &PgPool, user_id: Uuid) -> Result<bool, AppError> {
    let exists = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM calendar_connections \
         WHERE user_id = $1 AND active)",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await?;
    Ok(exists)
}
