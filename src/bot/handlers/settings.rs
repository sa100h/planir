//! `/settings`: напоминания (ТЗ §7).
//!
//! Пользователь видит и меняет две вещи: включены ли напоминания и за сколько
//! до срока их присылать. Значения живут в `users` (`notify_enabled`,
//! `reminder_offset_min`) — бот их не дублирует, а читает тем же репозиторием,
//! что и HTTP-слой: `/me` и бот видят одно и то же.

use teloxide::types::{InlineKeyboardButton, InlineKeyboardMarkup};

use super::callbacks::CallbackAction;
use super::{Dispatcher, Links};
use crate::error::AppError;
use crate::users::{
    MAX_REMINDER_OFFSET_MIN, MIN_REMINDER_OFFSET_MIN, UserProfile, repo as users_repo,
};

/// Смещения в кнопках: четверть часа, полчаса, час, два часа, сутки.
pub const OFFSET_PRESETS: [i32; 5] = [15, 30, 60, 120, 1440];

/// Смещение в минутах словами.
pub fn offset_label(minutes: i32) -> String {
    match minutes {
        60 => "1 час".to_owned(),
        120 => "2 часа".to_owned(),
        1440 => "сутки".to_owned(),
        other if other % 60 == 0 => format!("{} ч", other / 60),
        other => format!("{other} мин"),
    }
}

/// Текст `/settings`.
pub fn render(profile: &UserProfile, links: &Links) -> String {
    let state = if profile.notify_enabled {
        "🔔 включены"
    } else {
        "🔕 выключены"
    };
    let mut text = format!(
        "⚙️ Напоминания\n\n\
         Состояние: {state}\n\
         Смещение: за {} до срока\n\n\
         Смещение — за сколько до срока присылать напоминание.",
        offset_label(profile.reminder_offset_min)
    );
    if !profile.notify_enabled {
        text.push_str("\nСейчас напоминания выключены: смещение сохранится, но присылать нечего.");
    }
    if let Some(policy) = &links.policy {
        text.push_str(&format!("\n\nПолитика обработки данных: {policy}"));
    }
    text
}

/// Клавиатура настроек: переключатель и готовые смещения.
pub fn keyboard(profile: &UserProfile) -> InlineKeyboardMarkup {
    let toggle = if profile.notify_enabled {
        InlineKeyboardButton::callback(
            "🔕 Выключить",
            CallbackAction::SettingsNotify { enabled: false }.encode(),
        )
    } else {
        InlineKeyboardButton::callback(
            "🔔 Включить",
            CallbackAction::SettingsNotify { enabled: true }.encode(),
        )
    };

    let offsets: Vec<InlineKeyboardButton> = OFFSET_PRESETS
        .iter()
        .map(|&minutes| {
            let label = if minutes == profile.reminder_offset_min {
                format!("• {}", offset_label(minutes))
            } else {
                offset_label(minutes)
            };
            InlineKeyboardButton::callback(
                label,
                CallbackAction::SettingsOffset { minutes }.encode(),
            )
        })
        .collect();

    let rows: Vec<Vec<InlineKeyboardButton>> =
        vec![vec![toggle], offsets[..3].to_vec(), offsets[3..].to_vec()];
    InlineKeyboardMarkup::new(rows)
}

impl Dispatcher {
    /// `/settings`: показать состояние напоминаний.
    pub(crate) async fn cmd_settings(
        &self,
        chat_id: i64,
        profile: &UserProfile,
    ) -> Result<(), AppError> {
        self.api
            .send_message(
                chat_id,
                &render(profile, &self.links),
                Some(&keyboard(profile)),
            )
            .await
    }

    /// Переключатель напоминаний.
    pub(crate) async fn settings_set_notify(
        &self,
        callback_id: &str,
        chat_id: i64,
        position: Option<(i64, i32)>,
        profile: &UserProfile,
        enabled: bool,
    ) -> Result<(), AppError> {
        let profile =
            users_repo::update_settings(&self.pool, profile.tg_user_id, None, Some(enabled))
                .await?;
        let toast = if enabled {
            "Напоминания включены"
        } else {
            "Напоминания выключены"
        };
        self.api
            .answer_callback_query(callback_id, Some(toast), false)
            .await?;
        self.repaint_settings(chat_id, position, &profile).await
    }

    /// Смещение напоминания. Диапазон проверяет и кодек кнопки, и репозиторий:
    /// подделанное значение не доходит до БД.
    pub(crate) async fn settings_set_offset(
        &self,
        callback_id: &str,
        chat_id: i64,
        position: Option<(i64, i32)>,
        profile: &UserProfile,
        minutes: i32,
    ) -> Result<(), AppError> {
        if !(MIN_REMINDER_OFFSET_MIN..=MAX_REMINDER_OFFSET_MIN).contains(&minutes) {
            tracing::warn!(
                tg_user_id = profile.tg_user_id,
                minutes,
                "бот: смещение вне диапазона"
            );
            return self
                .api
                .answer_callback_query(callback_id, Some("Такое смещение не поддерживается"), true)
                .await;
        }

        let profile =
            users_repo::update_settings(&self.pool, profile.tg_user_id, Some(minutes), None)
                .await?;
        let toast = format!("Напомню за {}", offset_label(minutes));
        self.api
            .answer_callback_query(callback_id, Some(&toast), false)
            .await?;
        self.repaint_settings(chat_id, position, &profile).await
    }

    /// Перерисовать сообщение настроек: правим на месте, если сообщение с
    /// кнопкой доступно (иначе каждое нажатие плодило бы новые сообщения).
    async fn repaint_settings(
        &self,
        chat_id: i64,
        position: Option<(i64, i32)>,
        profile: &UserProfile,
    ) -> Result<(), AppError> {
        let text = render(profile, &self.links);
        let keyboard = keyboard(profile);
        match position {
            Some((chat_id, message_id)) => {
                self.api
                    .edit_message_text(chat_id, message_id, &text, Some(&keyboard))
                    .await
            }
            None => self.api.send_message(chat_id, &text, Some(&keyboard)).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::callbacks::parse;
    use super::*;

    fn profile(notify_enabled: bool, offset: i32) -> UserProfile {
        UserProfile {
            id: uuid::Uuid::nil(),
            tg_user_id: 42,
            first_name: None,
            consent_at: Some(chrono::Utc::now()),
            cross_border_consent_at: Some(chrono::Utc::now()),
            reminder_offset_min: offset,
            notify_enabled,
            tz_offset_minutes: 180,
        }
    }

    #[test]
    fn offset_labels_are_human_readable() {
        assert_eq!(offset_label(15), "15 мин");
        assert_eq!(offset_label(60), "1 час");
        assert_eq!(offset_label(120), "2 часа");
        assert_eq!(offset_label(240), "4 ч");
        assert_eq!(offset_label(1440), "сутки");
    }

    #[test]
    fn settings_show_state_offset_and_policy() {
        let links = Links {
            policy: Some("https://planner.example.com/privacy-policy".to_owned()),
            mini_app: None,
        };
        let text = render(&profile(true, 30), &links);
        assert!(text.contains("включены"));
        assert!(text.contains("за 30 мин"));
        assert!(text.contains("https://planner.example.com/privacy-policy"));

        let text = render(&profile(false, 1440), &links);
        assert!(text.contains("выключены"));
        assert!(text.contains("за сутки"));
        assert!(text.contains("присылать нечего"), "честно про выключенные");
    }

    #[test]
    fn keyboard_marks_current_offset_and_toggles_state() {
        let markup = keyboard(&profile(true, 60));
        let labels: Vec<String> = markup
            .inline_keyboard
            .iter()
            .flatten()
            .map(|button| button.text.clone())
            .collect();
        assert!(labels.iter().any(|label| label == "• 1 час"), "{labels:?}");
        assert!(labels.iter().any(|label| label.contains("Выключить")));

        let markup = keyboard(&profile(false, 30));
        let labels: Vec<String> = markup
            .inline_keyboard
            .iter()
            .flatten()
            .map(|button| button.text.clone())
            .collect();
        assert!(labels.iter().any(|label| label.contains("Включить")));
        assert!(labels.iter().any(|label| label == "• 30 мин"));

        // Пресеты — те же, что в коде: расхождение поймает это испытание.
        for minutes in OFFSET_PRESETS {
            assert!(
                parse(&CallbackAction::SettingsOffset { minutes }.encode()).is_some(),
                "пресет {minutes} должен разбираться кодеком"
            );
            assert!((MIN_REMINDER_OFFSET_MIN..=MAX_REMINDER_OFFSET_MIN).contains(&minutes));
        }
    }
}
