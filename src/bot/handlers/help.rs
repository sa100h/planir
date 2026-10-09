//! `/help`, `/voice` и тексты-подсказки.
//!
//! Эти команды ничего не читают из БД, поэтому согласие для них не нужно: они
//! объясняют, что бот умеет. Всё, что меняет данные, живёт в других модулях.

use super::{Dispatcher, Links};
use crate::error::AppError;

/// Список команд (`/help`).
pub(crate) const HELP: &str = "\
Я планировщик задач. Что я умею:

/tasks — пять ближайших задач, у каждой кнопки: подробности, следующий статус, удаление
/settings — напоминания: включить, выключить, смещение (за сколько до срока)
/calendar — подключён ли календарь
/voice — что делать с голосовыми сообщениями
/start — согласие и знакомство
/help — этот список

Всё остальное — описание, теги, приоритеты, повторяющиеся задачи — в Mini App.";

/// Ответ на сообщение, которое не является командой.
pub(crate) const NOT_A_COMMAND: &str = "\
Текст я пока не разбираю — задачи создаются в Mini App. Что я понимаю: /tasks, /settings, /calendar, /help, /voice.";

/// Ответ на неизвестную команду.
pub(crate) fn unknown_command(name: &str) -> String {
    format!("Команды «{name}» я не знаю. /help — список того, что умею.")
}

/// Плашка на нажатие нераспознанной кнопки.
pub(crate) const BAD_BUTTON: &str = "Эта кнопка устарела — откройте список задач заново: /tasks";

/// Плашка, когда для действия не хватает согласия.
pub(crate) const NEED_CONSENT: &str = "Сначала нужно согласие на обработку данных: /start";

/// Подсказка про голосовые сообщения.
pub(crate) fn voice_hint(links: &Links) -> String {
    let mut text = String::from(
        "Голосовые я пока не разбираю — расшифровка и превращение речи в задачу в работе.\n\n\
         Пока задачу можно добавить в Mini App",
    );
    match &links.mini_app {
        Some(mini_app) => text.push_str(&format!(": {mini_app}")),
        None => text.push('.'),
    }
    text
}

impl Dispatcher {
    /// `/help`: список команд.
    pub(crate) async fn cmd_help(&self, chat_id: i64) -> Result<(), AppError> {
        self.api.send_message(chat_id, HELP, None).await
    }

    /// `/voice` и любое голосовое сообщение: честная подсказка вместо тишины.
    pub(crate) async fn cmd_voice(&self, chat_id: i64) -> Result<(), AppError> {
        self.api
            .send_message(chat_id, &voice_hint(&self.links), None)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_lists_every_command_of_v1() {
        for command in [
            "/tasks",
            "/settings",
            "/calendar",
            "/start",
            "/help",
            "/voice",
        ] {
            assert!(HELP.contains(command), "в /help нет {command}");
        }
    }

    #[test]
    fn unknown_command_is_quoted_back_safely() {
        let text = unknown_command("/непонятно");
        assert!(text.contains("/непонятно"));
        assert!(text.len() < 200, "ответ короткий, без простыни");
    }

    #[test]
    fn voice_hint_mentions_mini_app_only_when_configured() {
        assert!(voice_hint(&Links::default()).ends_with('.'));
        let links = Links {
            policy: None,
            mini_app: Some("https://planner.example.com".to_owned()),
        };
        assert!(voice_hint(&links).contains("https://planner.example.com"));
    }
}
