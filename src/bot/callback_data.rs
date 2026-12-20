//! Низкоуровневый кодек `callback_data` и типы кнопок бота (P3-T2).
//!
//! Telegram отдаёт `callback_data` строкой, которую **пишет клиент**: её можно
//! подделать или испортить (кнопка из старого сообщения, чужой `task_id`).
//! Поэтому здесь только разбор строки в перечисление с жёсткой проверкой
//! формы — решение о правах принимается отдельно, по БД (`repo::get` с
//! `user_id` из апдейта), а не по содержимому callback-данных.
//!
//! Формат (жёстко, без «попробуем угадать»):
//!
//! | Данные | Смысл |
//! |---|---|
//! | `c:ok` | согласие на обработку данных |
//! | `tk:l` | «к списку задач» |
//! | `tk:i:<uuid>` | подробности задачи |
//! | `tk:s:<uuid>:<status>` | смена статуса |
//! | `tk:d:<uuid>` | удаление задачи |
//! | `st:n:on` / `st:n:off` | напоминания вкл/выкл |
//! | `st:o:<минуты>` | смещение напоминания |
//! | `cf:c:<uuid>` | подтверждение голосовой задачи (P4-T5) |
//! | `cf:e:<uuid>` | правка полей голосовой задачи |
//! | `cf:x:<uuid>` | отмена голосовой задачи |
//! | `fb:take:<short8>` | «Взять» — triage (§8) |
//! | `fb:reject:<short8>` | «Отклонить» — reject (§8) |
//! | `fb:ask:<short8>` | «Уточнить» — admin_note + вопрос (§8) |
//!
//! Ограничение Telegram — 64 байта на `callback_data`; самое длинное значение
//! (`tk:s:<uuid>:canceled` — 50 байт, `cf:c:<uuid>` — 41 байт) проверяется
//! испытанием.

use std::str::FromStr as _;

use uuid::Uuid;

use crate::tasks::TaskStatus;
use crate::users::{MAX_REMINDER_OFFSET_MIN, MIN_REMINDER_OFFSET_MIN};

/// Команда бота (ТЗ §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Начало работы и согласие.
    Start,
    /// Список команд.
    Help,
    /// Напоминания и их смещение.
    Settings,
    /// Ближайшие задачи.
    Tasks,
    /// Состояние подключения календаря.
    Calendar,
    /// Подсказка про голосовые сообщения (разбор — P4).
    Voice,
}

impl Command {
    /// Имя команды без слеша — для `callback_data` кнопок меню.
    pub fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Help => "help",
            Self::Settings => "settings",
            Self::Tasks => "tasks",
            Self::Calendar => "calendar",
            Self::Voice => "voice",
        }
    }

    /// Команда по имени из `callback_data` (регистр не важен).
    pub fn by_name(name: &str) -> Option<Self> {
        match name {
            "start" => Some(Self::Start),
            "help" => Some(Self::Help),
            "settings" => Some(Self::Settings),
            "tasks" => Some(Self::Tasks),
            "calendar" => Some(Self::Calendar),
            "voice" => Some(Self::Voice),
            _ => None,
        }
    }
}

/// Согласие на обработку персональных данных (кнопка «Согласовываю», ТЗ §7).
pub const CONSENT_ACCEPT: &str = "c:ok";

/// К списку задач (возврат из подробностей).
pub const TASK_LIST: &str = "tk:l";

/// Префикс кнопок подтверждения голосовой задачи (P4-T5).
pub const CONFIRM_PREFIX: &str = "cf";

/// Префикс кнопок уведомления владельцу о заявке (§8).
pub const FEEDBACK_PREFIX: &str = "fb";

/// Префикс кнопок PWA-входа по коду из бота (ТЗ §3.5).
pub const PWA_PREFIX: &str = "pwa";

/// Предел Telegram на длину `callback_data`.
pub const MAX_CALLBACK_DATA: usize = 64;

/// Действие, закодированное в `callback_data`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallbackAction {
    /// Согласие на обработку данных.
    ConsentAccept,
    /// Та же команда, что и текстом (`/tasks`, `/settings`, …): кнопки меню.
    Command(Command),
    /// Показать список задач заново.
    TaskList,
    /// Подробности задачи.
    TaskDetails { task_id: Uuid },
    /// Сменить статус задачи.
    TaskStatus { task_id: Uuid, status: TaskStatus },
    /// Удалить задачу.
    TaskDelete { task_id: Uuid },
    /// Включить/выключить напоминания.
    SettingsNotify { enabled: bool },
    /// Смещение напоминания, минуты.
    SettingsOffset { minutes: i32 },
    /// Подтвердить голосовую задачу (P4-T5).
    ConfirmCreate { pending_id: Uuid },
    /// Изменить поля голосовой задачи (следующий текст — новая формулировка).
    ConfirmEdit { pending_id: Uuid },
    /// Отменить голосовую задачу: задача не создаётся.
    ConfirmCancel { pending_id: Uuid },
    /// Кнопка «Взять» уведомления владельцу (§8).
    FeedbackTake { short_id: String },
    /// Кнопка «Отклонить» уведомления владельцу (§8).
    FeedbackReject { short_id: String },
    /// Кнопка «Уточнить» уведомления владельцу (§8).
    FeedbackAsk { short_id: String },
    /// Кнопка «Войти» на запросе-заявке PWA (§3.5).
    PwaApprove { request_id: Uuid },
    /// Кнопка «Отмена» на запросе-заявке PWA (§3.5).
    PwaReject { request_id: Uuid },
    /// Кнопка «Отозвать» в уведомлении о новом устройстве (§3.6).
    PwaRevoke { device_id: Uuid },
}

impl CallbackAction {
    /// Данные для кнопки. Длина гарантированно укладывается в
    /// [`MAX_CALLBACK_DATA`] (проверено испытанием для всех вариантов).
    pub fn encode(&self) -> String {
        match self {
            Self::ConsentAccept => CONSENT_ACCEPT.to_owned(),
            Self::Command(command) => format!("cmd:{}", command.name()),
            Self::TaskList => TASK_LIST.to_owned(),
            Self::TaskDetails { task_id } => format!("tk:i:{task_id}"),
            Self::TaskStatus { task_id, status } => {
                format!("tk:s:{task_id}:{}", status.as_str())
            }
            Self::TaskDelete { task_id } => format!("tk:d:{task_id}"),
            Self::SettingsNotify { enabled } => {
                if *enabled {
                    "st:n:on".to_owned()
                } else {
                    "st:n:off".to_owned()
                }
            }
            Self::SettingsOffset { minutes } => format!("st:o:{minutes}"),
            Self::ConfirmCreate { pending_id } => format!("{CONFIRM_PREFIX}:c:{pending_id}"),
            Self::ConfirmEdit { pending_id } => format!("{CONFIRM_PREFIX}:e:{pending_id}"),
            Self::ConfirmCancel { pending_id } => format!("{CONFIRM_PREFIX}:x:{pending_id}"),
            Self::FeedbackTake { short_id } => format!("{FEEDBACK_PREFIX}:take:{short_id}"),
            Self::FeedbackReject { short_id } => format!("{FEEDBACK_PREFIX}:reject:{short_id}"),
            Self::FeedbackAsk { short_id } => format!("{FEEDBACK_PREFIX}:ask:{short_id}"),
            Self::PwaApprove { request_id } => format!("{PWA_PREFIX}:ok:{request_id}"),
            Self::PwaReject { request_id } => format!("{PWA_PREFIX}:no:{request_id}"),
            Self::PwaRevoke { device_id } => format!("{PWA_PREFIX}:rv:{device_id}"),
        }
    }
}

/// Проверить короткое id заявки (§8): ровно 8 hex-символов.
fn valid_short_id(short: &str) -> Option<String> {
    if short.len() == 8 && short.chars().all(|ch| ch.is_ascii_hexdigit()) {
        Some(short.to_owned())
    } else {
        None
    }
}

/// Разобрать `callback_data`. `None` — кнопка чужая, испорченная или из другой
/// версии бота: обработчик обязан отказать, ничего не меняя.
///
/// Разбор идёт по точному набору частей (slice-шаблоны): лишние или недостающие
/// части — отказ. Так «почти подходящее» значение не превращается в действие.
pub fn parse(data: &str) -> Option<CallbackAction> {
    if data.len() > MAX_CALLBACK_DATA {
        return None;
    }
    let parts: Vec<&str> = data.split(':').collect();
    match parts.as_slice() {
        ["c", "ok"] => Some(CallbackAction::ConsentAccept),
        ["cmd", name] => Command::by_name(name).map(CallbackAction::Command),
        ["tk", "l"] => Some(CallbackAction::TaskList),
        ["tk", "i", id] => Some(CallbackAction::TaskDetails {
            task_id: Uuid::parse_str(id).ok()?,
        }),
        ["tk", "d", id] => Some(CallbackAction::TaskDelete {
            task_id: Uuid::parse_str(id).ok()?,
        }),
        ["tk", "s", id, status] => Some(CallbackAction::TaskStatus {
            task_id: Uuid::parse_str(id).ok()?,
            status: TaskStatus::from_str(status).ok()?,
        }),
        ["st", "n", "on"] => Some(CallbackAction::SettingsNotify { enabled: true }),
        ["st", "n", "off"] => Some(CallbackAction::SettingsNotify { enabled: false }),
        ["st", "o", minutes] => {
            let minutes: i32 = minutes.parse().ok()?;
            (MIN_REMINDER_OFFSET_MIN..=MAX_REMINDER_OFFSET_MIN)
                .contains(&minutes)
                .then_some(CallbackAction::SettingsOffset { minutes })
        }
        // Кнопки подтверждения: только точная форма «cf:<действие>:<uuid>»,
        // `pending_id` — из данных клиента, право проверяется по БД (P4-T5).
        [CONFIRM_PREFIX, "c", id] => Some(CallbackAction::ConfirmCreate {
            pending_id: Uuid::parse_str(id).ok()?,
        }),
        [CONFIRM_PREFIX, "e", id] => Some(CallbackAction::ConfirmEdit {
            pending_id: Uuid::parse_str(id).ok()?,
        }),
        [CONFIRM_PREFIX, "x", id] => Some(CallbackAction::ConfirmCancel {
            pending_id: Uuid::parse_str(id).ok()?,
        }),
        // Кнопки уведомления владельцу (§8): 8 hex-символов — короткое id,
        // право по БД проверяет вызывающая сторона, не разбор.
        [FEEDBACK_PREFIX, "take", short] => {
            valid_short_id(short).map(|short_id| CallbackAction::FeedbackTake { short_id })
        }
        [FEEDBACK_PREFIX, "reject", short] => {
            valid_short_id(short).map(|short_id| CallbackAction::FeedbackReject { short_id })
        }
        [FEEDBACK_PREFIX, "ask", short] => {
            valid_short_id(short).map(|short_id| CallbackAction::FeedbackAsk { short_id })
        }
        // Кнопки PWA-входа (§3.5/§3.6): `request_id`/`device_id` — из данных
        // клиента, право и состояние проверяются по БД в обработчике.
        [PWA_PREFIX, "ok", id] => Some(CallbackAction::PwaApprove {
            request_id: Uuid::parse_str(id).ok()?,
        }),
        [PWA_PREFIX, "no", id] => Some(CallbackAction::PwaReject {
            request_id: Uuid::parse_str(id).ok()?,
        }),
        [PWA_PREFIX, "rv", id] => Some(CallbackAction::PwaRevoke {
            device_id: Uuid::parse_str(id).ok()?,
        }),
        _ => None,
    }
}

/// Тело сообщения пользователя, если оно — код PWA-входа: ровно 6 цифр
/// (протокол слабых клавиатур, ТЗ §3.5).
pub fn text_code(text: &str) -> Option<&str> {
    let trimmed = text.trim();
    if trimmed.len() == 6 && trimmed.chars().all(|c| c.is_ascii_digit()) {
        Some(trimmed)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::users::{MAX_REMINDER_OFFSET_MIN, MIN_REMINDER_OFFSET_MIN};

    fn sample_id() -> Uuid {
        Uuid::parse_str("6f1a1c9e-3b1e-4a5a-9c7d-2b0f4e6a8c11").expect("uuid")
    }

    #[test]
    fn settings_offset_is_bounded_by_the_domain_range() {
        for minutes in [MIN_REMINDER_OFFSET_MIN, 0, 30, MAX_REMINDER_OFFSET_MIN] {
            let data = CallbackAction::SettingsOffset { minutes }.encode();
            assert_eq!(
                parse(&data),
                Some(CallbackAction::SettingsOffset { minutes }),
                "«{data}» внутри допустимого диапазона"
            );
        }

        for minutes in [MIN_REMINDER_OFFSET_MIN - 1, MAX_REMINDER_OFFSET_MIN + 1] {
            let data = format!("st:o:{minutes}");
            assert_eq!(parse(&data), None, "«{data}» вне диапазона — отказ");
        }
    }

    #[test]
    fn encode_and_parse_round_trip() {
        let variants = [
            CallbackAction::ConsentAccept,
            CallbackAction::TaskList,
            CallbackAction::TaskDetails {
                task_id: sample_id(),
            },
            CallbackAction::TaskDelete {
                task_id: sample_id(),
            },
            CallbackAction::SettingsNotify { enabled: true },
            CallbackAction::SettingsNotify { enabled: false },
            CallbackAction::SettingsOffset { minutes: 30 },
            CallbackAction::SettingsOffset {
                minutes: MAX_REMINDER_OFFSET_MIN,
            },
            CallbackAction::ConfirmCreate {
                pending_id: sample_id(),
            },
            CallbackAction::ConfirmEdit {
                pending_id: sample_id(),
            },
            CallbackAction::ConfirmCancel {
                pending_id: sample_id(),
            },
            CallbackAction::FeedbackTake {
                short_id: "abcd1234".to_owned(),
            },
            CallbackAction::FeedbackReject {
                short_id: "abcd1234".to_owned(),
            },
            CallbackAction::FeedbackAsk {
                short_id: "abcd1234".to_owned(),
            },
            // PWA-вход (§3.6): pwa:ok:/pwa:no:/pwa:rv: <uuid>.
            CallbackAction::PwaApprove {
                request_id: sample_id(),
            },
            CallbackAction::PwaReject {
                request_id: sample_id(),
            },
            CallbackAction::PwaRevoke {
                device_id: sample_id(),
            },
        ];
        for action in variants {
            let data = action.encode();
            assert!(
                data.len() <= MAX_CALLBACK_DATA,
                "«{data}» длиннее предела Telegram: {} байт",
                data.len()
            );
            assert_eq!(parse(&data), Some(action), "круговой разбор «{data}»");
        }

        // Статусы — отдельно: один вариант на каждое значение перечисления.
        for status in TaskStatus::ALL {
            let action = CallbackAction::TaskStatus {
                task_id: sample_id(),
                status,
            };
            let data = action.encode();
            assert!(
                data.len() <= MAX_CALLBACK_DATA,
                "«{data}» длиннее предела Telegram: {} байт",
                data.len()
            );
            assert_eq!(parse(&data), Some(action));
        }
    }

    #[test]
    fn malformed_data_is_rejected() {
        let id = sample_id();
        let broken = [
            String::new(),
            "c".to_owned(),
            "c:no".to_owned(),
            "c:ok:лишнее".to_owned(),
            "grant".to_owned(),
            "tk".to_owned(),
            "tk:i".to_owned(),
            "tk:i:не-uuid".to_owned(),
            format!("tk:s:{id}:летающий"),
            format!("tk:s:{id}"),
            format!("tk:s:{id}:done:лишнее"),
            "st:n:maybe".to_owned(),
            "st:o:много".to_owned(),
            "st:o:999999".to_owned(),
            "ст:o:30".to_owned(),
            "x".repeat(MAX_CALLBACK_DATA + 1),
            // Кнопки подтверждения: чужая/испорченная форма — отказ (P4-T5).
            "cf".to_owned(),
            "cf:c".to_owned(),
            "cf:c:не-uuid".to_owned(),
            "cf:z:6f1a1c9e-3b1e-4a5a-9c7d-2b0f4e6a8c11".to_owned(),
            format!("cf:c:{id}:лишнее"),
            format!("st:c:{id}"),
            // Кнопки уведомления владельцу (§8): чужие/испорченные формы — отказ.
            "fb:take:abc".to_owned(),
            "fb:take:abcd12345".to_owned(),
            "fb:take:xyz1234".to_owned(),
            "fb:take:abcd12GH".to_owned(),
            "fb:take:abcd1234:extra".to_owned(),
            "fb:whatever:abcd1234".to_owned(),
            "fb:take:\u{1F199}".to_owned(),
            // Кнопки PWA (§3.6): чужие формы — отказ.
            "pwa:ok:не-uuid".to_owned(),
            "pwa:no:не-uuid".to_owned(),
            "pwa:rv:не-uuid".to_owned(),
            "pwa:ok:6f1a1c9e-3b1e-4a5a-9c7d-2b0f4e6a8c11:лишнее".to_owned(),
            "pwa:no:6f1a1c9e-3b1e-4a5a-9c7d-2b0f4e6a8c11:на".to_owned(),
            "pwa:rv:6f1a1c9e-3b1e-4a5a-9c7d-2b0f4e6a8c11:лишние".to_owned(),
            "pwa:whatever:6f1a1c9e-3b1e-4a5a-9c7d-2b0f4e6a8c11".to_owned(),
        ];
        for data in broken {
            assert_eq!(parse(&data), None, "«{data}» обязан быть отвергнут");
        }
    }
}
