//! Уведомление владельцу о новой заявке (ТЗ §8).
//!
//! В карте 0.5.0-1 реализован только **хук**: логирование и честный
//! no-op. Реальный канал (бот → чат владельца) подключат в 0.5.0-4.
//!
//! В лог попадает только то, что §10 разрешает: `short` заявки и доменные
//! значения. `user_id`, `tg_user_id`, текст заявки и `chat_id` — никогда.

use super::dto::OwnerNotification;
use crate::error::AppError;

/// Хук уведомления. Вызывается после успешного создания заявки (§8).
///
/// Текущее поведение — лог + возврат `Ok`: доставка делается в 0.5.0-4.
/// Возвращает [`Result`], чтобы будущий реал-канал мог отвалиться без
/// отката заявки (заявка уже записана в БД).
pub async fn send_owner_notification(
    chat_id: i64,
    notification: OwnerNotification,
) -> Result<(), AppError> {
    let _ = chat_id;
    tracing::info!(
        short_id = %notification.short_id,
        kind = notification.kind.as_str(),
        status = notification.status.as_str(),
        has_screenshot = notification.has_screenshot,
        "feedback: новая заявка — уведомление владельцу (хук, 0.5.0-4)"
    );
    Ok(())
}
