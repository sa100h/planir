//! Структура данных модуля `users` (P1-T2).
//!
//! Источник: `docs/tasks/P1-T2.md`, AC. Полотно таблицы `users` — миграция
//! `migrations/20261003000000_initial_schema.sql`.
//!
//! `UserRecord` — строка из `users`, возвращаемая клиентам; `UpdateProfile` —
//! группа полей для обновления из `PUT /api/v1/me`.

/// Полная запись о пользователе (таблица `users`).
///
/// `first_name` — PII, хранится только при наличии согласия (AC «Приватность»).
/// В ответе `/me` возвращается, только если пользователь согласовал обработку.
#[derive(Debug, Clone, serde::Serialize)]
pub struct UserRecord {
    /// Уникальный идентификатор в `users` (UUID PK).
    pub id: uuid::Uuid,
    /// Telegram user id (UNIQUE). Идентификатор пользователя в системе.
    pub tg_user_id: i64,
    /// Имя в профилях Telegram (PII). Устанавливается только при согласии.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_name: Option<String>,
    /// Язык уведомлений.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Когда пользователь согласовал обработку (NULL — нет согласия).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consent_at: Option<chrono::DateTime<chrono::Utc>>,
    /// Включены ли уведомления.
    pub notify_enabled: bool,
    /// Смещение дефолного напоминания в минутах.
    pub reminder_offset_min: i32,
    /// Время создания записи.
    pub created_at: chrono::DateTime<chrono::Utc>,
    /// Время последнего обновления записи.
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

impl UserRecord {
    /// Собирает `UserRecord` из строки БД (20261003).
    pub(crate) fn from_row(row: &sqlx::postgres::PgRow) -> Self {
        Self {
            id: row.get("id"),
            tg_user_id: row.get("tg_user_id"),
            first_name: row.get("first_name"),
            language: row.get("language"),
            consent_at: row.get("consent_at"),
            notify_enabled: row.get("notify_enabled"),
            reminder_offset_min: row.get("reminder_offset_min"),
            created_at: row.get("created_at"),
            updated_at: row.get("updated_at"),
        }
    }
}

/// Поля для обновления профиля (`PUT /api/v1/me`).
///
/// Все поля опбуется: обновляется только то, что пришло в запросе.
#[derive(Debug, Clone)]
pub struct UpdateProfile {
    /// Имя в профилях Telegram (PII). Ставится только при наличии согласия.
    pub first_name: Option<String>,
    /// Язык уведомлений.
    pub language: Option<String>,
    /// Смещение дефолного напоминания в минутах.
    pub reminder_offset_min: Option<i32>,
    /// Включены ли уведомления.
    pub notify_enabled: Option<bool>,
}
