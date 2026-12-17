//! Репозиторий заявок обратной связи (0.5.0-1).
//!
//! Все пути — привязные параметры, без конкатенации SQL (инвариант репозитория).

use sqlx::PgPool;
use uuid::Uuid;

use super::FeedbackRow;

/// Новое поле заявки из multipart-запроса.
#[derive(Debug, Clone)]
pub struct NewFeedback<'a> {
    /// Идентификатор заявки — генерируется вызывающим до S3-пути
    /// (`feedback/<id>/<uuid>.<ext>`), вставка сохраняет его явно.
    pub id: Uuid,
    pub user_id: Uuid,
    pub kind: &'a str,
    pub screen: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    pub importance: &'a str,
    pub context: &'a serde_json::Value,
    pub screenshot_key: Option<&'a str>,
    pub screenshot_mime: Option<&'a str>,
}

/// Сохранить заявку; вернуть строку из БД.
pub async fn create(pool: &PgPool, new: NewFeedback<'_>) -> Result<FeedbackRow, sqlx::Error> {
    sqlx::query_as::<_, FeedbackRow>(
        "INSERT INTO feedback (id, user_id, kind, screen, title, body, importance, context, screenshot_key, screenshot_mime)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
         RETURNING id, user_id, kind, screen, title, body, importance, context,
                   screenshot_key, screenshot_mime, status, admin_note, voice_transcript,
                   duplicate_of, tg_message_id, created_at, updated_at",
    )
    .bind(new.id)
    .bind(new.user_id)
    .bind(new.kind)
    .bind(new.screen)
    .bind(new.title)
    .bind(new.body)
    .bind(new.importance)
    .bind(new.context)
    .bind(new.screenshot_key)
    .bind(new.screenshot_mime)
    .fetch_one(pool)
    .await
}

/// Список моих заявок (новые сверху) со счётчиком всего.
pub async fn list_for_user(
    pool: &PgPool,
    user_id: Uuid,
    limit: i64,
    offset: i64,
) -> Result<(Vec<FeedbackRow>, i64), sqlx::Error> {
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM feedback WHERE user_id = $1")
        .bind(user_id)
        .fetch_one(pool)
        .await?;
    let rows = sqlx::query_as::<_, FeedbackRow>(
        "SELECT id, user_id, kind, screen, title, body, importance, context,
                screenshot_key, screenshot_mime, status, admin_note, voice_transcript,
                duplicate_of, tg_message_id, created_at, updated_at
         FROM feedback
         WHERE user_id = $1
         ORDER BY created_at DESC
         LIMIT $2 OFFSET $3",
    )
    .bind(user_id)
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await?;
    Ok((rows, total))
}

/// Своя заявка по id (чужая → `None`; HTTP-слой отдаёт 404, не 403).
pub async fn find_for_user(
    pool: &PgPool,
    user_id: Uuid,
    id: Uuid,
) -> Result<Option<FeedbackRow>, sqlx::Error> {
    sqlx::query_as::<_, FeedbackRow>(
        "SELECT id, user_id, kind, screen, title, body, importance, context,
                screenshot_key, screenshot_mime, status, admin_note, voice_transcript,
                duplicate_of, tg_message_id, created_at, updated_at
         FROM feedback
         WHERE id = $1 AND user_id = $2",
    )
    .bind(id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
}

/// Любая заявка по id (админ).
pub async fn find(pool: &PgPool, id: Uuid) -> Result<Option<FeedbackRow>, sqlx::Error> {
    sqlx::query_as::<_, FeedbackRow>(
        "SELECT id, user_id, kind, screen, title, body, importance, context,
                screenshot_key, screenshot_mime, status, admin_note, voice_transcript,
                duplicate_of, tg_message_id, created_at, updated_at
         FROM feedback
         WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
}

/// Список заявок для админа (новые сверху), фильтр по статусу, со счётчиком.
pub async fn list_admin(
    pool: &PgPool,
    status: Option<&str>,
    limit: i64,
    offset: i64,
) -> Result<(Vec<FeedbackRow>, i64), sqlx::Error> {
    let total: i64 = match status {
        Some(status) => {
            sqlx::query_scalar("SELECT count(*) FROM feedback WHERE status = $1")
                .bind(status)
                .fetch_one(pool)
                .await?
        }
        None => {
            sqlx::query_scalar("SELECT count(*) FROM feedback")
                .fetch_one(pool)
                .await?
        }
    };
    let rows = match status {
        Some(status) => {
            sqlx::query_as::<_, FeedbackRow>(
                "SELECT id, user_id, kind, screen, title, body, importance, context,
                        screenshot_key, screenshot_mime, status, admin_note, voice_transcript,
                        duplicate_of, tg_message_id, created_at, updated_at
                 FROM feedback
                 WHERE status = $1
                 ORDER BY created_at DESC
                 LIMIT $2 OFFSET $3",
            )
            .bind(status)
            .bind(limit)
            .bind(offset)
            .fetch_all(pool)
            .await?
        }
        None => {
            sqlx::query_as::<_, FeedbackRow>(
                "SELECT id, user_id, kind, screen, title, body, importance, context,
                        screenshot_key, screenshot_mime, status, admin_note, voice_transcript,
                        duplicate_of, tg_message_id, created_at, updated_at
                 FROM feedback
                 ORDER BY created_at DESC
                 LIMIT $1 OFFSET $2",
            )
            .bind(limit)
            .bind(offset)
            .fetch_all(pool)
            .await?
        }
    };
    Ok((rows, total))
}

/// Сменить статус и (опционально) admin-note заявки; вернуть обновлённую строку.
///
/// `updated_at` обновляется явно (как в `tasks`): триггера у таблицы нет.
pub async fn update_status(
    pool: &PgPool,
    id: Uuid,
    status: &str,
    admin_note: Option<&str>,
) -> Result<FeedbackRow, sqlx::Error> {
    sqlx::query_as::<_, FeedbackRow>(
        "UPDATE feedback
         SET status = $2,
             admin_note = COALESCE($3, admin_note),
             updated_at = now()
         WHERE id = $1
         RETURNING id, user_id, kind, screen, title, body, importance, context,
                   screenshot_key, screenshot_mime, status, admin_note, voice_transcript,
                   duplicate_of, tg_message_id, created_at, updated_at",
    )
    .bind(id)
    .bind(status)
    .bind(admin_note)
    .fetch_one(pool)
    .await
}

/// Ключ скриншота по id заявки (для `GET .../screenshot` и удаления при
/// каскаде). `None` — заявки нет или скриншота нет.
pub async fn screenshot_key(
    pool: &PgPool,
    id: Uuid,
) -> Result<Option<(Option<String>, Option<String>)>, sqlx::Error> {
    sqlx::query_as::<_, (Option<String>, Option<String>)>(
        "SELECT screenshot_key, screenshot_mime FROM feedback WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
}

/// Все ключи скриншотов пользователя (для удаления при каскаде).
pub async fn screenshot_keys_for_user(
    pool: &PgPool,
    user_id: Uuid,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar::<_, String>(
        "SELECT screenshot_key FROM feedback WHERE user_id = $1 AND screenshot_key IS NOT NULL",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await
}

/// Заявка по 8-символьному короткому id (§8: кнопки уведомления).
///
/// `short` — первые 8 символов `id::text` (`FeedbackRow::short()`).
/// `None` — заявки нет. При нескольких совпадениях (практически невозможно
/// из-за 32 бит энтропии) берётся новейшая — идемпотентный edit по статусу
/// не полагается на уникальность, а аудит пишет тот же short.
pub async fn find_by_short(
    pool: &PgPool,
    short: &str,
) -> Result<Option<FeedbackRow>, sqlx::Error> {
    sqlx::query_as::<_, FeedbackRow>(
        "SELECT id, user_id, kind, screen, title, body, importance, context,
                screenshot_key, screenshot_mime, status, admin_note, voice_transcript,
                duplicate_of, tg_message_id, created_at, updated_at
         FROM feedback
         WHERE left(id::text, 8) = $1
         ORDER BY created_at DESC
         LIMIT 1",
    )
    .bind(short)
    .fetch_optional(pool)
    .await
}

/// Сохранить `tg_message_id` уведомления владельцу (§8). Возвращает строку заявки.
pub async fn set_tg_message_id(
    pool: &PgPool,
    id: Uuid,
    tg_message_id: i64,
) -> Result<FeedbackRow, sqlx::Error> {
    sqlx::query_as::<_, FeedbackRow>(
        "UPDATE feedback
         SET tg_message_id = $2,
             updated_at = now()
         WHERE id = $1
         RETURNING id, user_id, kind, screen, title, body, importance, context,
                   screenshot_key, screenshot_mime, status, admin_note, voice_transcript,
                   duplicate_of, tg_message_id, created_at, updated_at",
    )
    .bind(id)
    .bind(tg_message_id)
    .fetch_one(pool)
    .await
}
