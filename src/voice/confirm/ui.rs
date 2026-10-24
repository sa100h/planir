//! Интерфейс подтверждения: тексты сообщений и клавиатура.
//!
//! Вспомогательные функции для экрана подтверждения задачи — разбор сообщения,
//! проверка вводимых данных и клавиатура подтверждения.
//!
//! Форматирование Telegram отделено от разбора/валидации (`apply.rs`) и от
//! записи задачи в хранилище/базу (`mod.rs`).

use serde_json::Value;
use teloxide::types::{InlineKeyboardButton, InlineKeyboardMarkup};

use crate::bot::handlers::callbacks::CallbackAction;
use crate::bot::send::dedup_key;
use crate::voice::extract::dates::PREVIEW_DEDUP_KIND;

use super::*;
/// Текст превью для бота: транскрипт, заголовок и срок.
pub fn preview_text(payload: &Value) -> String {
    let transcript = payload
        .get("transcript")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let title = payload
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let due = payload.get("due_at").and_then(Value::as_str);

    let mut text = String::from("🎤 Разобрал голосовое:\n«");
    text.push_str(transcript);
    text.push_str("»\n\nЗадача: ");
    text.push_str(title);
    text.push('\n');
    match due {
        Some(due) => {
            text.push_str("Срок: ");
            text.push_str(due);
            text.push('\n');
        }
        None => text.push_str("Срок: не указан\n"),
    }
    text.push_str("\nПодтвердите создание:");
    text
}

/// Клавиатура подтверждения: «✅ Создать / ✏️ Изменить / 🗑 Отменить».
pub fn confirm_keyboard(pending_id: Uuid) -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::new(vec![
        vec![InlineKeyboardButton::callback(
            "✅ Создать",
            CallbackAction::ConfirmCreate { pending_id }.encode(),
        )],
        vec![
            InlineKeyboardButton::callback(
                "✏️ Изменить",
                CallbackAction::ConfirmEdit { pending_id }.encode(),
            ),
            InlineKeyboardButton::callback(
                "🗑 Отменить",
                CallbackAction::ConfirmCancel { pending_id }.encode(),
            ),
        ],
    ])
}
