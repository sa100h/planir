//! `/calendar`: состояние подключения календаря (ТЗ §7).
//!
//! Полный модуль календаря — этап P5 (OAuth, синхронизация, `calendar.sync`).
//! Боту нужно ровно одно: знать, есть ли у пользователя активное подключение, и
//! дать ссылку в Mini App, где подключение настраивается.
//!
//! Читается только `provider`, `folder` и `last_sync_at`: колонка `config`
//! (зашифрованные секреты подключения) не читается вовсе — бот не должен видеть
//! секреты календаря, даже случайно.

use chrono::{DateTime, Utc};
use sqlx::{PgPool, Row as _};
use teloxide::types::{InlineKeyboardButton, InlineKeyboardMarkup};
use uuid::Uuid;

use super::{Dispatcher, Links};
use crate::error::AppError;
use crate::users::UserProfile;

/// Активное подключение календаря — без секретов.
#[derive(Debug, Clone)]
pub struct Connection {
    /// Провайдер: `google` или `caldav` (значения CHECK-а схемы).
    pub provider: String,
    /// Папка/аккаунт подключения (`google` — адрес, `caldav` — путь).
    pub folder: String,
    /// Когда синхронизировали последний раз.
    pub last_sync_at: Option<DateTime<Utc>>,
}

/// Активное подключение пользователя, если оно есть.
///
/// # Ошибки
/// `sqlx::Error` — сбой запроса.
pub async fn active_connection(
    pool: &PgPool,
    user_id: Uuid,
) -> Result<Option<Connection>, sqlx::Error> {
    let row = sqlx::query(
        "SELECT provider, folder, last_sync_at FROM calendar_connections \
         WHERE user_id = $1 AND active ORDER BY created_at DESC LIMIT 1",
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?;

    row.as_ref()
        .map(|row| {
            Ok(Connection {
                provider: row.try_get("provider")?,
                folder: row.try_get("folder")?,
                last_sync_at: row.try_get("last_sync_at")?,
            })
        })
        .transpose()
}

/// Провайдер для человека.
pub fn provider_ru(provider: &str) -> &str {
    match provider {
        "google" => "Google Календарь",
        "caldav" => "CalDAV",
        other => other,
    }
}

/// Текст `/calendar`.
pub fn render(connection: Option<&Connection>, links: &Links, tz_offset_minutes: i32) -> String {
    let Some(connection) = connection else {
        let mut text = String::from(
            "📅 Календарь не подключён.\n\n\
             Подключите его в Mini App — тогда задачи будут видны в календаре, \
             а события календаря — в списке задач",
        );
        match &links.mini_app {
            Some(mini_app) => text.push_str(&format!(": {mini_app}")),
            None => text.push('.'),
        }
        return text;
    };

    let last_sync = match connection.last_sync_at {
        Some(at) => crate::timefmt::fmt_short(at, tz_offset_minutes, true),
        None => "ещё не было".to_owned(),
    };
    format!(
        "📅 Календарь подключён.\n\n\
         Провайдер: {}\n\
         Папка: {}\n\
         Последняя синхронизация: {last_sync}\n\n\
         Двусторонняя синхронизация — в разработке; сейчас задачи можно \
         посмотреть в Mini App.",
        provider_ru(&connection.provider),
        connection.folder
    )
}

/// Клавиатура: ссылка в Mini App, если адрес задан.
pub fn keyboard(links: &Links) -> Option<InlineKeyboardMarkup> {
    let url = links
        .mini_app
        .as_deref()
        .and_then(|url| reqwest::Url::parse(url).ok())?;
    Some(InlineKeyboardMarkup::new([[InlineKeyboardButton::url(
        "Открыть Mini App",
        url,
    )]]))
}

impl Dispatcher {
    /// `/calendar`: статус подключения и ссылка в Mini App.
    pub(crate) async fn cmd_calendar(
        &self,
        chat_id: i64,
        profile: &UserProfile,
    ) -> Result<(), AppError> {
        let connection = active_connection(&self.pool, profile.id).await?;
        self.api
            .send_message(
                chat_id,
                &render(connection.as_ref(), &self.links, profile.tz_offset_minutes),
                keyboard(&self.links).as_ref(),
            )
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn links() -> Links {
        Links {
            policy: None,
            mini_app: Some("https://planner.example.com".to_owned()),
        }
    }

    #[test]
    fn without_connection_suggests_mini_app() {
        let text = render(None, &links(), 0);
        assert!(text.contains("не подключён"));
        assert!(text.contains("https://planner.example.com"));
        assert!(keyboard(&links()).is_some(), "кнопка Mini App есть");
        assert!(
            keyboard(&Links::default()).is_none(),
            "без адреса кнопки нет"
        );
    }

    #[test]
    fn connected_shows_provider_folder_and_sync_time() {
        let connection = Connection {
            provider: "google".to_owned(),
            folder: "testuser@example.com".to_owned(),
            last_sync_at: Some(
                chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 10, 9, 12, 0, 0).unwrap(),
            ),
        };
        let text = render(Some(&connection), &links(), 0);
        assert!(text.contains("подключён"));
        assert!(text.contains("Google Календарь"));
        assert!(text.contains("testuser@example.com"));
        assert!(text.contains("09.10 12:00 UTC"));

        // Местное время профиля: 09.10 12:00 UTC → 15:00 при +180.
        let text = render(Some(&connection), &links(), 180);
        assert!(text.contains("09.10 15:00"), "{text}");
        assert!(!text.contains("UTC"), "{text}");

        let mut never = connection.clone();
        never.last_sync_at = None;
        assert!(render(Some(&never), &links(), 0).contains("ещё не было"));
    }

    #[test]
    fn provider_names_are_translated() {
        assert_eq!(provider_ru("google"), "Google Календарь");
        assert_eq!(provider_ru("caldav"), "CalDAV");
        assert_eq!(provider_ru("unknown"), "unknown", "незнакомое — как есть");
    }
}
