//! Уведомление владельцу о новой заявке (ТЗ §8).
//!
//! В карте 0.5.0-1 реализован только **хук**: логирование и честный
//! no-op. Реальный канал (бот → чат владельца) подключат в 0.5.0-4.
//! Никаких секретов здесь нет — `chat_id` владельца берётся из конфига,
//! не из кода.

use super::dto::OwnerNotification;

/// Хук уведомления. Вызывается после успешного создания заявки (§8).
///
/// Текущее поведение — лог + возврат `Ok`: доставка делается в 0.5.0-4.
/// Возвращает [`Result`], чтобы будущий реал-канал мог отвалиться без
/// отката заявки (заявка уже записана в БД).
pub async fn send_owner_notification(
    chat_id: i64,
    notification: OwnerNotification,
) -> Result<(), anyhow::Error> {
    tracing::info!(
        chat_id,
        short_id = %notification.short_id,
        title = %notification.title,
        kind = notification.kind.as_str(),
        user_id = %notification.user_id,
        status = notification.status.as_str(),
        has_screenshot = notification.screenshot_key.is_some(),
        "feedback: новая заявка — уведомление владельцу (хук, 0.5.0-4)"
    );
    let _ = chat_id;
    Ok(())
}
