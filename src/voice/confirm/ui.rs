//! Интерфейс подтверждения: тексты сообщений и клавиатура.
//!
//! Вспомогательные функции для экрана подтверждения задачи — разбор сообщения,
//! проверка вводимых данных и клавиатура подтверждения.
//!
//! Форматирование Telegram отделено от разбора/валидации (`apply.rs`) и от
//! записи задачи в хранилище/базу (`mod.rs`).

use chrono::{DateTime, Utc};
use serde_json::Value;
use teloxide::types::{InlineKeyboardButton, InlineKeyboardMarkup};

use crate::bot::handlers::callbacks::CallbackAction;
use crate::timefmt;

use uuid::Uuid;
/// Текст превью для бота: описание целиком, заголовок и срок.
///
/// Показываем **полный транскрипт** дословно — как в задаче, без сокращений и
/// пересказа модели. Старые payload-ы без ключа `transcript` оправляются на
/// `description` — содержательно то же самое.
pub fn preview_text(payload: &Value) -> String {
    let description = payload
        .get("transcript")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            payload
                .get("description")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
        });
    let title = payload
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let due = payload.get("due_at").and_then(Value::as_str);
    let tz_offset_minutes = payload
        .get("tz_offset_minutes")
        .and_then(Value::as_i64)
        .and_then(|v| i32::try_from(v).ok())
        .unwrap_or(0);
    // Старые payload-ы без флага срока-с-временем: время было (поведение v-1).
    let due_has_time = payload
        .get("due_has_time")
        .and_then(Value::as_bool)
        .unwrap_or(true);

    let mut text = String::from("🎤 Разобрал голосовое:\n«");
    text.push_str(description.as_deref().unwrap_or_default());
    text.push_str("»\n\nЗадача: ");
    text.push_str(title);
    text.push('\n');
    match due {
        Some(raw) => {
            let due_local = DateTime::parse_from_rfc3339(raw)
                .ok()
                .map(|due| due.with_timezone(&Utc));
            text.push_str("Срок: ");
            match due_local {
                Some(due) => {
                    text.push_str(&timefmt::fmt_full(due, tz_offset_minutes, due_has_time))
                }
                // Битый срок — не прячем сырую строку: видно, что там что-то не так.
                None => text.push_str(raw),
            }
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
