//! Представление задач в боте: значки, статусы, подписи сроков, клавиатура.
//!
//! Действия (чтение по владельцу, запись, синхронизация) живут в `super`; этот
//! модуль только рисует результат — как и Mini App.
use crate::bot::handlers::Links;
use crate::bot::handlers::callbacks::CallbackAction;
use crate::tasks::{Task, TaskStatus};
use chrono::{DateTime, Utc};
use teloxide::types::{InlineKeyboardButton, InlineKeyboardMarkup};
/// Ограничение длины заголовка в списке: сообщение должно оставаться читаемым.
pub const TITLE_LIMIT: usize = 60;

/// Ограничение длины описания в подробностях.
pub const DESCRIPTION_LIMIT: usize = 500;

/// Значок статуса в списке.
pub fn status_icon(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Backlog => "☁️",
        TaskStatus::Todo => "📌",
        TaskStatus::Doing => "🚧",
        TaskStatus::Done => "✅",
        TaskStatus::Canceled => "🚫",
    }
}

/// Название статуса для человека.
pub fn status_ru(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Backlog => "в бэклоге",
        TaskStatus::Todo => "запланирована",
        TaskStatus::Doing => "в работе",
        TaskStatus::Done => "завершена",
        TaskStatus::Canceled => "отменена",
    }
}

/// Подпись кнопки «следующий статус»; `None` — двигать некуда.
pub fn status_button(status: TaskStatus) -> Option<&'static str> {
    match status {
        TaskStatus::Backlog => Some("▶️ Запланировать"),
        TaskStatus::Todo => Some("🚀 В работу"),
        TaskStatus::Doing => Some("✅ Готово"),
        TaskStatus::Done | TaskStatus::Canceled => None,
    }
}

/// Срок для человека: местное время профиля (`tz_offset_minutes`).
/// Сдвиг 0 — честный UTC (пометкой); без времени — только дата.
pub fn due_text(due: Option<DateTime<Utc>>, tz_offset_minutes: i32, has_time: bool) -> String {
    match due {
        Some(due) => crate::timefmt::fmt_short(due, tz_offset_minutes, has_time),
        None => "без срока".to_owned(),
    }
}

/// Обрезать длинный текст по границе символа.
pub fn truncate(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(limit.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Одна строка списка: значок, срок, заголовок.
pub fn line(task: &Task, tz_offset_minutes: i32) -> String {
    format!(
        "{} {} · {}",
        status_icon(task.status),
        due_text(task.due_at, tz_offset_minutes, task.due_has_time),
        truncate(task.title.trim(), TITLE_LIMIT)
    )
}

/// Текст `/tasks`.
pub fn render_list(tasks: &[Task], links: &Links, tz_offset_minutes: i32) -> String {
    if tasks.is_empty() {
        return empty_list(links);
    }
    let mut text = String::from("📋 Ближайшие задачи:\n\n");
    for (index, task) in tasks.iter().enumerate() {
        text.push_str(&format!(
            "{}. {}\n",
            index + 1,
            line(task, tz_offset_minutes)
        ));
    }
    text.push_str("\nКнопки под сообщением: подробности, следующий статус, удаление.");
    text
}

/// Текст пустого списка.
pub fn empty_list(links: &Links) -> String {
    let mut text = String::from("Задач нет. Добавить можно в Mini App");
    match &links.mini_app {
        Some(mini_app) => text.push_str(&format!(": {mini_app}")),
        None => text.push('.'),
    }
    text
}

/// Клавиатура списка: на каждую задачу — подробности; для **открытой**
/// задачи — следующий статус и удаление. Заложенная (done/canceled) задача
/// — только подробности: кнопки «статус»/«удалить» над закрытой задачей
/// оставались бы жить вечно на устаревшем сообщении (0.4.7).
///
/// Пустой список даёт клавиатуру без рядов: Telegram воспринимает
/// `{"inline_keyboard":[]}` как «кнопок нет», и после удаления последней задачи
/// в сообщении не остаётся кнопок-призраков.
pub fn keyboard(tasks: &[Task]) -> InlineKeyboardMarkup {
    let rows: Vec<Vec<InlineKeyboardButton>> = tasks
        .iter()
        .map(|task| {
            let mut row = vec![InlineKeyboardButton::callback(
                "🔎 Детали",
                CallbackAction::TaskDetails { task_id: task.id }.encode(),
            )];
            // Закрытая задача (done/canceled) некуда двинуть и из мини-апе
            // уже управляема только там: статус и удаление — недоступны.
            let open = task.status.next().is_some();
            if let Some(next) = task.status.next() {
                row.push(InlineKeyboardButton::callback(
                    status_button(task.status).unwrap_or("Дальше"),
                    CallbackAction::TaskStatus {
                        task_id: task.id,
                        status: next,
                    }
                    .encode(),
                ));
            }
            if open {
                row.push(InlineKeyboardButton::callback(
                    "🗑 Удалить",
                    CallbackAction::TaskDelete { task_id: task.id }.encode(),
                ));
            }
            row
        })
        .collect();
    InlineKeyboardMarkup::new(rows)
}

/// Подробности задачи.
pub fn render_details(task: &Task, tz_offset_minutes: i32) -> String {
    let mut text = format!(
        "{}\n\nСтатус: {}\nСрок: {}\nНапоминание: {}\nПриоритет: {}",
        task.title.trim(),
        status_ru(task.status),
        due_text(task.due_at, tz_offset_minutes, task.due_has_time),
        due_text(task.remind_at, tz_offset_minutes, true),
        task.priority
    );
    if !task.tags.is_empty() {
        text.push_str(&format!("\nТеги: {}", task.tags.join(", ")));
    }
    match task.description.as_deref().map(str::trim) {
        Some(description) if !description.is_empty() => {
            text.push_str(&format!("\n\n{}", truncate(description, DESCRIPTION_LIMIT)));
        }
        _ => text.push_str("\n\nОписание пустое."),
    }
    text.push_str(&format!("\n\nid: {}", task.id));
    text
}

/// Клавиатура подробностей: возврат к списку.
pub fn details_keyboard() -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::new([[InlineKeyboardButton::callback(
        "← К списку",
        CallbackAction::TaskList.encode(),
    )]])
}
