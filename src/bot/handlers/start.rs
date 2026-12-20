//! `/start`: знакомство и согласие на обработку данных (ТЗ §3, §7).
//!
//! Согласие — не формальность: без него бот не читает данные пользователя
//! (`/tasks`, `/settings`, `/calendar` отвечают требованием согласия), а запись
//! в `users` заводится при первом обращении и живёт без ПДн (`first_name`
//! заполняется только вместе с согласием).

use teloxide::types::{InlineKeyboardButton, InlineKeyboardMarkup};

use super::callbacks::{CONSENT_ACCEPT, CallbackAction};
use super::{Command, Dispatcher, Links};
use crate::error::AppError;
use crate::users::{UserProfile, repo as users_repo};

/// Плашка на кнопке после выдачи согласия.
pub(crate) const CONSENT_ACCEPTED: &str = "Согласие получено";

/// Текст запроса согласия.
pub(crate) fn consent_request(links: &Links) -> String {
    let mut text = String::from(
        "Привет! Я планировщик задач.\n\n\
         Чтобы работать, мне нужно ваше согласие на обработку данных: я буду \
         хранить ваши задачи, сроки и напоминания и присылать напоминания в этот чат.\n\n\
         Данные можно удалить в любой момент — командой в Mini App.",
    );
    if let Some(policy) = &links.policy {
        text.push_str(&format!("\n\nПолитика обработки данных: {policy}"));
    }
    text.push_str("\n\nБез согласия я не смогу ничего сохранить: нажмите кнопку ниже.");
    text
}

/// Приветствие после согласия.
pub(crate) fn welcome(profile: &UserProfile, links: &Links) -> String {
    let name = match profile.first_name.as_deref() {
        Some(name) if !name.trim().is_empty() => format!(", {}", name.trim()),
        _ => String::new(),
    };
    let mut text = format!(
        "Готово{name}! Согласие получено, можно работать.\n\n\
         /tasks — пять ближайших задач\n\
         /settings — напоминания\n\
         /calendar — подключение календаря\n\
         /help — все команды",
    );
    if let Some(mini_app) = &links.mini_app {
        text.push_str(&format!(
            "\n\nВсё остальное — создание, описание, теги — в Mini App: {mini_app}"
        ));
    }
    text
}

/// Ответ на повторный `/start`, когда согласие уже дано.
pub(crate) fn already_started(profile: &UserProfile, links: &Links) -> String {
    format!(
        "Мы уже знакомы. Согласие выдано {}.{}",
        profile
            .consent_at
            .map(|at| at.format("%d.%m.%Y").to_string())
            .unwrap_or_else(|| "ранее".to_owned()),
        match &links.mini_app {
            Some(mini_app) => format!("\nMini App: {mini_app}"),
            None => String::new(),
        }
    )
}

/// Клавиатура главного меню: задачи, настройки и (если настроено) Mini App.
pub(crate) fn main_keyboard(links: &Links) -> InlineKeyboardMarkup {
    let row = vec![
        InlineKeyboardButton::callback(
            "📋 Задачи",
            CallbackAction::Command(Command::Tasks).encode(),
        ),
        InlineKeyboardButton::callback(
            "⚙️ Настройки",
            CallbackAction::Command(Command::Settings).encode(),
        ),
    ];
    match links
        .mini_app
        .as_deref()
        .and_then(|url| reqwest::Url::parse(url).ok())
    {
        Some(url) => InlineKeyboardMarkup::new([
            row,
            vec![InlineKeyboardButton::url("Открыть Mini App", url)],
        ]),
        None => InlineKeyboardMarkup::new([row]),
    }
}

impl Dispatcher {
    /// `/start`: завести профиль, запросить согласие или поздороваться.
    pub(crate) async fn cmd_start(&self, chat_id: i64, tg_user_id: i64) -> Result<(), AppError> {
        let profile = self.profile(tg_user_id).await?;
        if profile.consent_at.is_some() {
            let text = already_started(&profile, &self.links);
            return self
                .api
                .send_message(chat_id, &text, Some(&main_keyboard(&self.links)))
                .await;
        }
        self.ask_consent(chat_id).await
    }

    /// Запрос согласия с кнопкой (ТЗ §3: `consent_at` без согласия пуст).
    pub(crate) async fn ask_consent(&self, chat_id: i64) -> Result<(), AppError> {
        let keyboard = InlineKeyboardMarkup::new([[InlineKeyboardButton::callback(
            "✅ Согласен",
            CONSENT_ACCEPT,
        )]]);
        self.api
            .send_message(chat_id, &consent_request(&self.links), Some(&keyboard))
            .await
    }

    /// Нажатие «Согласовываю»: согласие записывается один раз.
    pub(crate) async fn accept_consent(
        &self,
        callback_id: &str,
        chat_id: i64,
        profile: UserProfile,
    ) -> Result<(), AppError> {
        let granted_now = profile.consent_at.is_none();
        let profile = if granted_now {
            users_repo::grant_consent(&self.pool, profile.tg_user_id).await?
        } else {
            profile
        };

        self.api
            .answer_callback_query(callback_id, Some(CONSENT_ACCEPTED), false)
            .await?;
        let text = if granted_now {
            welcome(&profile, &self.links)
        } else {
            already_started(&profile, &self.links)
        };
        self.api
            .send_message(chat_id, &text, Some(&main_keyboard(&self.links)))
            .await
    }
    /// Профиль пользователя; запись заводится при первом обращении.
    ///
    /// # Ошибки
    /// `AppError::Database` — сбой БД.
    pub(crate) async fn profile(&self, tg_user_id: i64) -> Result<UserProfile, AppError> {
        users_repo::ensure_user(&self.pool, tg_user_id).await
    }

    /// Профиль для команды, читающей данные: без согласия отвечает требованием
    /// согласия и возвращает `None` (ТЗ §3).
    pub(crate) async fn require_consent(
        &self,
        chat_id: i64,
        tg_user_id: i64,
    ) -> Result<Option<UserProfile>, AppError> {
        let profile = self.profile(tg_user_id).await?;
        if profile.consent_at.is_some() {
            return Ok(Some(profile));
        }
        self.ask_consent(chat_id).await?;
        Ok(None)
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn links() -> Links {
        Links {
            policy: Some("https://planner.example.com/privacy-policy".to_owned()),
            mini_app: Some("https://planner.example.com".to_owned()),
        }
    }

    fn profile(consent_at: Option<chrono::DateTime<chrono::Utc>>) -> UserProfile {
        UserProfile {
            id: uuid::Uuid::nil(),
            tg_user_id: 42,
            first_name: Some("Owner".to_owned()),
            consent_at,
            cross_border_consent_at: consent_at,
            reminder_offset_min: 60,
            notify_enabled: true,
            tz_offset_minutes: 180,
        }
    }

    #[test]
    fn consent_request_mentions_policy_and_consequences() {
        let text = consent_request(&links());
        assert!(text.contains("https://planner.example.com/privacy-policy"));
        assert!(text.contains("согласие на обработку данных"));
    }

    #[test]
    fn welcome_uses_name_only_after_consent_and_links_mini_app() {
        let text = welcome(&profile(None), &links());
        assert!(text.contains("Owner"), "имя из Telegram в приветствии");
        assert!(text.contains("https://planner.example.com"));
        assert!(text.contains("/tasks"));
    }

    #[test]
    fn welcome_without_name_and_without_links_stays_readable() {
        let mut profile = profile(None);
        profile.first_name = None;
        let text = welcome(&profile, &Links::default());
        assert!(!text.contains("Готово,"), "без имени нет висячей запятой");
        assert!(text.contains("Готово!"));
        assert!(!text.contains("Mini App"));
    }

    #[test]
    fn main_keyboard_has_mini_app_button_only_when_configured() {
        let with = main_keyboard(&links());
        assert_eq!(
            with.inline_keyboard.len(),
            2,
            "ряд команд + кнопка Mini App"
        );
        let without = main_keyboard(&Links::default());
        assert_eq!(without.inline_keyboard.len(), 1);
    }
}
