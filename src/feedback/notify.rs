//! Уведомление владельцу о новой заявке (§8 ТЗ `docs/ops/feedback-tz.md`).
//!
//! Формат сообщения — по §8: заголовок с типом/экраном, заголовок, важность,
//! описание, контекст. Пользовательский текст (заголовок, описание, контекст)
//! экранируется — сообщение уходит с `parse_mode=HTML`.
//!
//! Отправка — после сохранения заявки (вызывается из `POST /api/v1/feedback`).
//! Ошибка Telegram не валит создание: вызывающий логгирует её и отдаёт 201.
//! Возвращает `message_id`: его пишет `tg_message_id` в заявку (§8, идемпотентность
//! при edit-сообщении).

use teloxide::types::{InlineKeyboardButton, InlineKeyboardMarkup};

use crate::bot::api::BotApi;
use crate::bot::handlers::callbacks::CallbackAction;
use crate::error::AppError;
use crate::feedback::dto::OwnerNotification;
use crate::feedback::{FeedbackKind, FeedbackStatus, Importance};

/// Эмодзи и подписи кнопок (§8).
pub const BTN_TAKE: &str = "Взять";
pub const BTN_REJECT: &str = "Отклонить";
pub const BTN_ASK: &str = "Уточнить";

/// Переход состояния при нажатии «Взять» (§8).
pub const TAKE_TARGET: FeedbackStatus = FeedbackStatus::Triaged;

/// Подпись типа заявки (§8: «неудобно» — как в примере ТЗ, но с заглавной).
pub fn kind_label(kind: FeedbackKind) -> &'static str {
    match kind {
        FeedbackKind::Bug => "Не работает",
        FeedbackKind::Ux => "Неудобно",
        FeedbackKind::Feature => "Хочу функцию",
    }
}

/// Подпись важности (§8).
pub fn importance_label(importance: Importance) -> &'static str {
    match importance {
        Importance::Daily => "Мешает каждый день",
        Importance::Sometimes => "Иногда",
        Importance::Minor => "Мелочь",
    }
}

/// Подпись экрана: iд из справочника (§2.2) или сам id — неизвестные экраны
/// не роняют уведомление.
pub fn screen_label(screen: &str) -> String {
    match screen {
        "backlog" => "Список".to_owned(),
        "matrix" => "Матрица".to_owned(),
        "calendar" => "Календарь".to_owned(),
        "settings" => "Настройки".to_owned(),
        "voice" => "Новый голосовой".to_owned(),
        "create" => "Создание".to_owned(),
        "feedback" => "Обратная связь".to_owned(),
        other => other.to_owned(),
    }
}

/// Статусы, из которых `reject` разрешён (§8: `new|triaged → rejected`).
pub fn reject_allowed(status: FeedbackStatus) -> bool {
    matches!(status, FeedbackStatus::New | FeedbackStatus::Triaged)
}

/// Экранирование пользовательского текста для HTML-сообщения (§8).
pub fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Строка контекста (§8): `v{app_version} · {platform} · {viewport.w}×{viewport.h} · {screen}`.
///
/// Два последних элемента — `{platform}: {w}×{h} · {screen}`; отсутствующие
/// ключи пропускаются, порядок сохраняется.
pub fn context_line(context: &serde_json::Value) -> String {
    let app_version = context
        .get("app_version")
        .and_then(serde_json::Value::as_str)
        .map(|v| format!("v{v}"));
    let platform = context.get("platform").and_then(serde_json::Value::as_str);
    let viewport = context.get("viewport");
    let viewport_label = viewport.and_then(|v| {
        let w = v.get("w").and_then(serde_json::Value::as_i64)?;
        let h = v.get("h").and_then(serde_json::Value::as_i64)?;
        Some(format!("{w}×{h}"))
    });
    let screen = context
        .get("screen")
        .or_else(|| context.get("route"))
        .and_then(serde_json::Value::as_str);

    let parts: Vec<String> = [
        app_version,
        platform.map(str::to_owned),
        viewport_label,
        screen.map(str::to_owned),
    ]
    .into_iter()
    .flatten()
    .collect();

    if parts.is_empty() {
        "—".to_owned()
    } else {
        parts.join(" · ")
    }
}

/// Текст уведомления по §8. Пользовательский текст экранирован.
pub fn message_text(n: &OwnerNotification) -> String {
    let kind = kind_label(n.kind);
    let screen = screen_label(&n.screen);
    let importance = importance_label(n.importance);
    let context = context_line(&n.context);

    format!(
        "🆕 Заявка #{short} · {kind} · экран: {screen}\n\nЗаголовок: {title}\nВажность: {importance}\n\n{body}\n\nКонтекст: {context}",
        short = escape_html(&n.short_id),
        kind = kind,
        screen = escape_html(&screen),
        title = escape_html(n.title.trim()),
        importance = importance,
        body = escape_html(n.body.trim()),
        context = escape_html(&context),
    )
}

/// Клавиатура уведомления: «Взять» / «Отклонить» / «Уточнить» (§8).
///
/// Порядок кнопок — по §8 (строка на кнопку: на узком экране Telegram
/// предпочитает узкие кнопки).
pub fn keyboard(n: &OwnerNotification) -> InlineKeyboardMarkup {
    let take = CallbackAction::FeedbackTake {
        short_id: n.short_id.clone(),
    };
    let reject = CallbackAction::FeedbackReject {
        short_id: n.short_id.clone(),
    };
    let ask = CallbackAction::FeedbackAsk {
        short_id: n.short_id.clone(),
    };

    InlineKeyboardMarkup::new(vec![
        vec![InlineKeyboardButton::callback(BTN_TAKE, take.encode())],
        vec![InlineKeyboardButton::callback(BTN_REJECT, reject.encode())],
        vec![InlineKeyboardButton::callback(BTN_ASK, ask.encode())],
    ])
}

/// Отправить уведомление владельцу. Возвращает `message_id` (его пишет
/// `tg_message_id` в заявку).
pub async fn send_owner_notification(
    api: &BotApi,
    notification: &OwnerNotification,
) -> Result<i64, AppError> {
    let text = message_text(notification);
    let keyboard = keyboard(notification);
    api.send_message_html_id(notification.chat_id, &text, Some(&keyboard))
        .await
}

/// Текст сообщения после смены статуса: исходное сообщение + строка статуса
/// (§8 — edit, убрать кнопки).
pub fn status_line(action: &str, short_id: &str) -> String {
    format!("{action}: #{short_id}")
}

/// Сообщение владельцу при нажатии «Взять» (§8): edit сообщения + ответ.
pub fn take_reply(short_id: &str) -> String {
    format!("Взято: #{}", escape_html(short_id))
}

/// Сообщение владельцу при нажатии «Отклонить» (§8).
pub fn reject_reply(short_id: &str) -> String {
    format!("Отклонено: #{}", escape_html(short_id))
}

/// Подсказка владельцу при нажатии «Уточнить» (§8).
pub fn ask_reply(short_id: &str) -> String {
    format!(
        "Напишите уточнение ответом на это сообщение — запишу в заявку #{}",
        escape_html(short_id)
    )
}

/// Строка-статусв середину отредактированного сообщения.
pub fn with_status_line(original_text: &str, status_line_text: &str) -> String {
    format!("{original_text}\n\n{status_line_text}")
}
