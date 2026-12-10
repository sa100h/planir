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

use uuid::Uuid;
/// Текст превью для бота: описание целиком, заголовок и срок.
///
/// Показываем **описание**, а не сырой транскрипт: у LLM-извлечения описание —
/// это транскрипт без изменений, но у деградации без LLM оно может совпадать с
/// заголовком (тогда дублирование в превью не нужно). Старые payload-ы без ключа
/// `description` оправляют на `transcript` — содержательно то же самое.
pub fn preview_text(payload: &Value) -> String {
    let description = payload
        .get("description")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            payload
                .get("transcript")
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

    let mut text = String::from("🎤 Разобрал голосовое:\n«");
    text.push_str(description.as_deref().unwrap_or_default());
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
