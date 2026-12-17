//! Тело запросов и ответы API обратной связи (ТЗ §6.1–§6.4).

use serde::{Deserialize, Serialize};

use super::{FeedbackKind, FeedbackRow, Importance};

/// Ответ `POST /api/v1/feedback` (201, §6.1).
#[derive(Debug, Clone, Serialize)]
pub struct CreateFeedbackResponse {
    pub id: uuid::Uuid,
    pub short: String,
    pub status: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

impl CreateFeedbackResponse {
    pub fn from_row(row: &FeedbackRow) -> Self {
        Self {
            id: row.id,
            short: row.short(),
            status: row.status.clone(),
            created_at: row.created_at,
        }
    }
}

/// Элемент списка (§6.2): мои заявки, новые сверху.
#[derive(Debug, Clone, Serialize)]
pub struct FeedbackItem {
    pub id: uuid::Uuid,
    pub short: String,
    pub kind: String,
    pub screen: String,
    pub title: String,
    pub body: String,
    pub importance: String,
    pub status: String,
    pub has_screenshot: bool,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

impl FeedbackItem {
    pub fn from_row(row: &FeedbackRow) -> Self {
        Self {
            id: row.id,
            short: row.short(),
            kind: row.kind.clone(),
            screen: row.screen.clone(),
            title: row.title.clone(),
            body: row.body.clone(),
            importance: row.importance.clone(),
            status: row.status.clone(),
            has_screenshot: row.screenshot_key.is_some(),
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

/// Ответ списка (§6.2).
#[derive(Debug, Clone, Serialize)]
pub struct FeedbackListResponse {
    pub items: Vec<FeedbackItem>,
    pub total: i64,
}

/// Элемент админ-списка (§6.4): без `user_id`/`tg_user_id`, под `short`.
#[derive(Debug, Clone, Serialize)]
pub struct AdminFeedbackItem {
    pub short: String,
    pub title: String,
    pub kind: String,
    pub screen: String,
    pub body: String,
    pub importance: String,
    pub context: serde_json::Value,
    pub status: String,
    pub admin_note: Option<String>,
    pub has_screenshot: bool,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

impl AdminFeedbackItem {
    pub fn from_row(row: &FeedbackRow) -> Self {
        Self {
            short: row.short(),
            title: row.title.clone(),
            kind: row.kind.clone(),
            screen: row.screen.clone(),
            body: row.body.clone(),
            importance: row.importance.clone(),
            context: row.context.clone(),
            status: row.status.clone(),
            admin_note: row.admin_note.clone(),
            has_screenshot: row.screenshot_key.is_some(),
            created_at: row.created_at,
        }
    }
}

/// Ответ админ-списка (§6.4).
#[derive(Debug, Clone, Serialize)]
pub struct AdminFeedbackListResponse {
    pub items: Vec<AdminFeedbackItem>,
    pub total: i64,
}

/// Тело `PATCH /api/v1/admin/feedback/{id}` (§6.4).
#[derive(Debug, Clone, Deserialize)]
pub struct PatchFeedbackRequest {
    /// Цель перехода (`triaged|planned|done|rejected`). Поле обязательно:
    /// отсутствие статуса оставило бы состояние заявки неизменным, но
    /// тело могло быть валидным — жёсткая разметка заставляет отправителя
    /// назвать целевой статус явно.
    pub status: String,
    /// Заметка оператора, ≤ 500 символов (§6.4). Необязательна: `null` —
    /// заявка сохраняется без замены заметки.
    #[serde(default)]
    pub note: Option<String>,
}

/// Сообщение владельцу (§8 ТЗ).
///
/// Полей `user_id`/`tg_user_id` нет принципиально: их нельзя держать в логах
/// и уведомлениях (§10). Только `short` и доменные значения — то, что нужно
/// шапке уведомления и клавиатуре.
#[derive(Debug, Clone)]
pub struct OwnerNotification {
    pub chat_id: i64,
    pub short_id: String,
    pub kind: FeedbackKind,
    pub screen: String,
    pub title: String,
    pub importance: Importance,
    pub body: String,
    pub context: serde_json::Value,
}

impl OwnerNotification {
    /// Собрать уведомление из строки заявки (общий конструктор для
    /// create-маршрута и обработчиков бота после смены статуса).
    pub fn from_row(chat_id: i64, row: &FeedbackRow) -> Self {
        Self {
            chat_id,
            short_id: row.short(),
            kind: row.kind_enum().unwrap_or(FeedbackKind::Ux),
            screen: row.screen.clone(),
            title: row.title.clone(),
            importance: row.importance_enum().unwrap_or(Importance::Sometimes),
            body: row.body.clone(),
            context: row.context.clone(),
        }
    }
}
