//! iCalendar-слой: событие из задачи и безопасный разбор чужого ICS.
//!
//! P5-T1, v0.8.0-3. Здесь только преобразование «задача ⇄ VEVENT» — транспорт к
//! провайдерам (CalDAV, Google) и синхронизация живут в P5-T3…P5-T6.
//!
//! # Зафиксированные решения
//!
//! * В ICS время всегда **UTC** (`…Z`); локальное время — задача интерфейса.
//! * Задача без [`Task::due_at`] события не даёт: это [`IcsError::NoDueAt`].
//!   Решение «пропустить такую задачу» принимает вызывающий (sync, P5-T5), а не
//!   этот слой — молча выдумывать дату нельзя.
//! * `STATUS`: отменённая задача → `CANCELLED`, остальные → `CONFIRMED`
//!   (завершённая задача остаётся в календаре как факт).
//! * Чужое событие (без маркера [`TASK_MARKER`]) — не ошибка: у него
//!   [`ParsedEvent::task_id`] равен `None`, а [`ParsedEvent::is_ours`] — `false`.
//! * Разбор чужого ICS не паникует и не расширяется до бесконечности: слишком
//!   большой вход → [`IcsError::TooLarge`], битый → [`IcsError::InvalidCalendar`],
//!   непонятное время → `starts_at == None` плюс сырое значение в
//!   [`ParsedEvent::raw_dtstart`].
//! * v0.8.0-3: `TZID` разбирается через `chrono_tz::Tz`. Если зона неизвестна —
//!   прежнее поведение (`starts_at == None`), без паники.
//! * v0.8.0-3: `RECURRENCE-ID` извлекается для поддержки повторяющихся событий.
//! * v0.8.0-3: `VALUE=DATE` (all-day событие) → полночь UTC.

use std::fmt;
use std::str::FromStr;

use chrono::{DateTime, Duration, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;
use icalendar::{
    Calendar, CalendarDateTime, Component, DatePerhapsTime, Event, EventLike, EventStatus, Property,
};
use uuid::Uuid;

use crate::tasks::domain::{Task, TaskStatus};

/// Свойство-маркер, по которому событие опознаётся как задача «Планира».
pub const TASK_MARKER: &str = "X-PERSONAL-PLANNER-TASK-ID";

/// Длительность события по умолчанию (минут): у задачи есть только срок.
pub const DEFAULT_DURATION_MINUTES: i64 = 30;

/// Предел размера разбираемого ICS (байт). Защита от мусора на входе.
pub const MAX_ICS_BYTES: usize = 1024 * 1024;

/// Ошибка iCalendar-слоя.
#[derive(Debug, thiserror::Error)]
pub enum IcsError {
    /// У задачи нет срока — событие строить не из чего.
    #[error("у задачи {0} нет срока: событие календаря не строится")]
    NoDueAt(Uuid),
    /// Вход не разобрался как iCalendar.
    #[error("не удалось разобрать ICS: {0}")]
    InvalidCalendar(String),
    /// Вход больше [`MAX_ICS_BYTES`].
    #[error("ICS слишком велик: {bytes} байт при пределе {limit}")]
    TooLarge {
        /// Сколько байт пришло.
        bytes: usize,
        /// Предел, объявленный модулем.
        limit: usize,
    },
}

/// Детерминированный `UID` события для задачи.
///
/// Функция от одного аргумента: тот же `task_id` даёт тот же `UID` в любом
/// процессе и после перезапуска — на этом стоит сравнение «наше событие или
/// чужое» при синхронизации.
pub fn uid_for_task(task_id: Uuid) -> String {
    format!("{task_id}@personal-planner")
}

/// Событие календаря для задачи, как текст iCalendar.
///
/// # Ошибки
///
/// [`IcsError::NoDueAt`], если у задачи нет срока.
pub fn event_from_task(task: &Task) -> Result<String, IcsError> {
    let start = task.due_at.ok_or(IcsError::NoDueAt(task.id))?;
    let end = start + Duration::minutes(DEFAULT_DURATION_MINUTES);

    let mut event = Event::new();
    event
        .uid(&uid_for_task(task.id))
        .summary(&task.title)
        .starts(start)
        .ends(end)
        .status(status_for(task.status))
        .append_property(Property::new(TASK_MARKER, task.id.to_string()))
        .append_property(Property::new("LAST-MODIFIED", format_utc(task.updated_at)));
    event.description(&description_for(task));

    let mut calendar = Calendar::new();
    calendar.push(event.done());
    Ok(calendar.to_string())
}

/// Разобранное событие календаря.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedEvent {
    /// `UID` события, если он был.
    pub uid: Option<String>,
    /// Идентификатор задачи, если событие помечено нашим маркером.
    pub task_id: Option<Uuid>,
    /// Заголовок.
    pub summary: String,
    /// Описание, если было.
    pub description: Option<String>,
    /// Начало в UTC, если его удалось получить без догадок.
    pub starts_at: Option<DateTime<Utc>>,
    /// Конец в UTC, если его удалось получить без догадок.
    pub ends_at: Option<DateTime<Utc>>,
    /// `STATUS` строкой, как он записан в ICS.
    pub status: Option<String>,
    /// Сырое значение `DTSTART` — сохраняется, когда перевод в UTC невозможен.
    pub raw_dtstart: Option<String>,
    /// Время было «плавающим» (без зоны) и принято как UTC.
    pub time_floating: bool,
    /// `RECURRENCE-ID` (v0.8.0-3) — для повторяющихся событий.
    pub recurrence_id: Option<String>,
    /// All-day событие (v0.8.0-3): `VALUE=DATE` без времени.
    pub is_all_day: bool,
}

impl ParsedEvent {
    /// Событие помечено нашим маркером, то есть это задача «Планира».
    pub fn is_ours(&self) -> bool {
        self.task_id.is_some()
    }
}

/// Разобрать календарь: вернуть все события, ничего не потеряв.
///
/// # Ошибки
///
/// [`IcsError::TooLarge`] на вход больше [`MAX_ICS_BYTES`],
/// [`IcsError::InvalidCalendar`] на структурно битый вход. Паник нет: любой
/// вход либо разбирается, либо возвращает ошибку.
pub fn parse_events(ics: &str) -> Result<Vec<ParsedEvent>, IcsError> {
    if ics.len() > MAX_ICS_BYTES {
        return Err(IcsError::TooLarge {
            bytes: ics.len(),
            limit: MAX_ICS_BYTES,
        });
    }

    let calendar =
        Calendar::from_str(ics).map_err(|err| IcsError::InvalidCalendar(err.to_string()))?;

    Ok(calendar.events().map(parsed_event).collect())
}

/// Одно событие календаря в наши поля.
fn parsed_event(event: &Event) -> ParsedEvent {
    let (starts_at, raw_dtstart, time_floating, is_all_day) = convert_time(event.get_start());
    let (ends_at, _, _, _) = convert_time(event.get_end());

    // RECURRENCE-ID из property (v0.8.0-3).
    let recurrence_id = event.property_value("RECURRENCE-ID").map(str::to_owned);

    ParsedEvent {
        uid: event.property_value("UID").map(str::to_owned),
        task_id: event
            .property_value(TASK_MARKER)
            .and_then(|raw| Uuid::parse_str(raw.trim()).ok()),
        summary: event
            .property_value("SUMMARY")
            .unwrap_or_default()
            .trim()
            .to_owned(),
        description: event
            .property_value("DESCRIPTION")
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty()),
        starts_at,
        ends_at,
        status: status_text(event.get_status()),
        raw_dtstart,
        time_floating,
        recurrence_id,
        is_all_day,
    }
}

/// Перевести время события в UTC, не угадывая.
///
/// Возвращает `(момент в UTC, сырое значение, было ли время плавающим, all_day)`.
/// `None` в первом элементе означает «перевести нельзя» — например `TZID`
/// с зоной, которую мы не умеем разобрать.
fn convert_time(
    value: Option<DatePerhapsTime>,
) -> (Option<DateTime<Utc>>, Option<String>, bool, bool) {
    let Some(value) = value else {
        return (None, None, false, false);
    };

    match value {
        DatePerhapsTime::DateTime(CalendarDateTime::Utc(at)) => {
            (Some(at), Some(format_utc(at)), false, false)
        }
        DatePerhapsTime::DateTime(CalendarDateTime::Floating(naive)) => (
            Some(naive_to_utc(naive)),
            Some(naive.format("%Y%m%dT%H%M%S").to_string()),
            true,
            false,
        ),
        DatePerhapsTime::DateTime(CalendarDateTime::WithTimezone { date_time, tzid }) => {
            let raw = format!("{};TZID={}", date_time.format("%Y%m%dT%H%M%S"), tzid);
            if is_utc_tzid(&tzid) {
                (Some(naive_to_utc(date_time)), Some(raw), false, false)
            } else if let Ok(tz) = Tz::from_str(&tzid) {
                // v0.8.0-3: разбираем TZID через chrono_tz.
                match tz.from_local_datetime(&date_time).single() {
                    Some(local_dt) => (Some(local_dt.with_timezone(&Utc)), Some(raw), false, false),
                    None => (None, Some(raw), false, false),
                }
            } else {
                // Зона неизвестна: момент не вычисляем и не выдумываем.
                (None, Some(raw), false, false)
            }
        }
        DatePerhapsTime::Date(date) => {
            // v0.8.0-3: VALUE=DATE (all-day) — полночь UTC.
            let converted = date.and_hms_opt(0, 0, 0).map(naive_to_utc);
            (
                converted,
                Some(date.format("%Y%m%d").to_string()),
                true,
                true,
            )
        }
    }
}

/// Зона в `TZID` — это UTC (тогда наивное время и есть UTC).
fn is_utc_tzid(tzid: &str) -> bool {
    matches!(tzid.trim(), "UTC" | "Etc/UTC" | "GMT" | "Etc/GMT" | "Z")
}

/// Наивное время, принятое за UTC. Догадка только про то, что зоны нет.
fn naive_to_utc(naive: NaiveDateTime) -> DateTime<Utc> {
    DateTime::from_naive_utc_and_offset(naive, Utc)
}

/// `STATUS` для задачи: отменённая — `CANCELLED`, остальные — `CONFIRMED`.
fn status_for(status: TaskStatus) -> EventStatus {
    match status {
        TaskStatus::Canceled => EventStatus::Cancelled,
        _ => EventStatus::Confirmed,
    }
}

/// `STATUS` строкой, без опоры на `Debug`-представление крейта.
fn status_text(status: Option<EventStatus>) -> Option<String> {
    status.map(|status| {
        match status {
            EventStatus::Tentative => "TENTATIVE",
            EventStatus::Confirmed => "CONFIRMED",
            EventStatus::Cancelled => "CANCELLED",
        }
        .to_owned()
    })
}

/// Описание события: текст задачи, приоритет, теги, ссылка на задачу.
fn description_for(task: &Task) -> String {
    let mut parts: Vec<String> = Vec::new();

    if let Some(text) = task
        .description
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        parts.push(text.to_owned());
    }

    parts.push(format!("Приоритет: {}", task.priority));

    if !task.tags.is_empty() {
        parts.push(format!("Теги: {}", task.tags.join(", ")));
    }

    parts.push(format!("Задача: {}", task.id));

    parts.join("\n")
}

/// Время в формате iCalendar (`YYYYMMDDTHHMMSSZ`).
fn format_utc(at: DateTime<Utc>) -> String {
    at.format("%Y%m%dT%H%M%SZ").to_string()
}

impl fmt::Display for ParsedEvent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.task_id, &self.starts_at) {
            (Some(task_id), Some(starts_at)) => {
                write!(f, "задача {task_id} с {starts_at}")
            }
            (Some(task_id), None) => write!(f, "задача {task_id} (время не переведено)"),
            (None, _) => write!(f, "чужое событие «{}»", self.summary),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Timelike;

    #[test]
    fn tzid_moscow_converted_to_utc() {
        let ics = r#"BEGIN:VCALENDAR
VERSION:2.0
PRODID:-//Test//Test//EN
BEGIN:VEVENT
UID:test-moscow@example.com
DTSTART;TZID=Europe/Moscow:20270101T100000
DTEND;TZID=Europe/Moscow:20270101T110000
SUMMARY:Test
END:VEVENT
END:VCALENDAR"#;
        let events = parse_events(ics).unwrap();
        assert_eq!(events.len(), 1);
        let ev = &events[0];
        assert!(
            ev.starts_at.is_some(),
            "TZID=Europe/Moscow должен быть разобран"
        );
        // Europe/Moscow UTC+3: 10:00 MSK = 07:00 UTC.
        assert_eq!(ev.starts_at.unwrap().naive_utc().hour(), 7);
    }

    #[test]
    fn tzid_new_york_converted_to_utc() {
        let ics = r#"BEGIN:VCALENDAR
VERSION:2.0
PRODID:-//Test//Test//EN
BEGIN:VEVENT
UID:test-ny@example.com
DTSTART;TZID=America/New_York:20270101T100000
SUMMARY:Test
END:VEVENT
END:VCALENDAR"#;
        let events = parse_events(ics).unwrap();
        assert_eq!(events.len(), 1);
        let ev = &events[0];
        assert!(
            ev.starts_at.is_some(),
            "TZID=America/New_York должен быть разобран"
        );
        // America/New_York UTC-5: 10:00 EST = 15:00 UTC.
        assert_eq!(ev.starts_at.unwrap().naive_utc().hour(), 15);
    }

    #[test]
    fn value_date_all_day() {
        let ics = r#"BEGIN:VCALENDAR
VERSION:2.0
PRODID:-//Test//Test//EN
BEGIN:VEVENT
UID:test-allday@example.com
DTSTART;VALUE=DATE:20270101
SUMMARY:All day
END:VEVENT
END:VCALENDAR"#;
        let events = parse_events(ics).unwrap();
        assert_eq!(events.len(), 1);
        let ev = &events[0];
        assert!(ev.is_all_day, "VALUE=DATE должен быть all-day");
        assert_eq!(ev.starts_at.unwrap().naive_utc().hour(), 0);
        assert_eq!(ev.starts_at.unwrap().naive_utc().minute(), 0);
    }

    #[test]
    fn unknown_tzid_returns_none() {
        let ics = r#"BEGIN:VCALENDAR
VERSION:2.0
PRODID:-//Test//Test//EN
BEGIN:VEVENT
UID:test-unknown@example.com
DTSTART;TZID=Mars/Olympus_Mons:20270101T100000
SUMMARY:Unknown TZ
END:VEVENT
END:VCALENDAR"#;
        let events = parse_events(ics).unwrap();
        assert_eq!(events.len(), 1);
        let ev = &events[0];
        assert!(
            ev.starts_at.is_none(),
            "неизвестная TZID → starts_at = None"
        );
        assert!(ev.raw_dtstart.is_some(), "raw_dtstart сохраняется");
    }

    #[test]
    fn recurrence_id_extracted() {
        let ics = r#"BEGIN:VCALENDAR
VERSION:2.0
PRODID:-//Test//Test//EN
BEGIN:VEVENT
UID:test-recurring@example.com
DTSTART:20270101T100000Z
RECURRENCE-ID:20270101T100000Z
SUMMARY:Recurring
END:VEVENT
END:VCALENDAR"#;
        let events = parse_events(ics).unwrap();
        assert_eq!(events.len(), 1);
        let ev = &events[0];
        assert_eq!(ev.recurrence_id.as_deref(), Some("20270101T100000Z"));
    }
}
