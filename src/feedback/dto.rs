//! Тело запросов и ответы API обратной связи (ТЗ §6.1–§6.4).

use serde::{Deserialize, Serialize};

use super::{FeedbackKind, FeedbackStatus, FeedbackRow};

/// Минимальный ответ `POST /api/v1/feedback` (201).
#[derive(Debug, Clone, Serialize)]
pub struct CreateFeedbackResponse {
    pub id: uuid::Uuid,
    pub kind: String,
    pub status: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

impl CreateFeedbackResponse {
    pub fn from_row(row: &FeedbackRow) -> Self {
        Self {
            id: row.id,
            kind: row.kind.clone(),
            status: row.status.clone(),
            created_at: row.created_at,
        }
    }
}

/// Элемент списка заявок (§6.1 / §6.4).
#[derive(Debug, Clone, Serialize)]
pub struct FeedbackItem {
    pub id: uuid::Uuid,
    pub kind: String,
    pub screen: String,
    pub title: String,
    pub body: String,
    pub importance: String,
    pub status: String,
    pub admin_note: Option<String>,
    pub duplicate_of: Option<uuid::Uuid>,
    pub screenshot_key: Option<String>,
    pub tg_message_id: Option<i64>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

impl FeedbackItem {
    pub fn from_row(row: &FeedbackRow) -> Self {
        Self {
            id: row.id,
            kind: row.kind.clone(),
            screen: row.screen.clone(),
            title: row.title.clone(),
            body: row.body.clone(),
            importance: row.importance.clone(),
            status: row.status.clone(),
            admin_note: row.admin_note.clone(),
            duplicate_of: row.duplicate_of,
            screenshot_key: row.screenshot_key.clone(),
            tg_message_id: row.tg_message_id,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

/// Ответ списка (§6.1). `next_cursor` — `null`, если страниц больше нет.
#[derive(Debug, Clone, Serialize)]
pub struct FeedbackListResponse {
    pub items: Vec<FeedbackItem>,
    pub next_cursor: Option<String>,
}

/// Метаданные скриншота, отдаёмые `GET /api/v1/me/feedback/{id}/screenshot`.
#[derive(Debug, Clone)]
pub struct ScreenshotMeta {
    pub key: String,
    pub mime: String,
}

/// Тело `PATCH /api/v1/admin/feedback/{id}` (§6.4).
#[derive(Debug, Clone, Deserialize)]
pub struct PatchFeedbackRequest {
    pub status: String,
    #[serde(default)]
    pub admin_note: Option<String>,
}

/// Структура для сообщения владельцу (§8; хук здесь, 0.5.0-4 включит).
#[derive(Debug, Clone)]
pub struct OwnerNotification {
    pub chat_id: i64,
    pub short_id: String,
    pub title: String,
    pub kind: FeedbackKind,
    pub user_id: uuid::Uuid,
    pub status: FeedbackStatus,
    pub screenshot_key: Option<String>,
}
