//! Испытания iCalendar-слоя (P5-T1): построение события, round-trip, чужой ICS.
//!
//! Требования карты: round-trip полей, стабильный `UID`, отсутствие паник на
//! битом входе, распознавание чужого события, время только в UTC.

use chrono::{TimeZone, Utc};
use plannir::calendar::ics::{
    IcsError, ParsedEvent, TASK_MARKER, event_from_task, parse_events, uid_for_task,
};
use plannir::tasks::domain::{Task, TaskStatus};
use uuid::Uuid;

const TASK_ID: &str = "6f1a1c9e-3b1e-4a5a-9c7d-2b0f4e6a8c11";
const USER_ID: &str = "1b2c3d4e-5f60-4a7b-8c9d-0e1f2a3b4c5d";

/// Задача-образец: срок есть, описание и теги есть.
fn task() -> Task {
    Task {
        id: Uuid::parse_str(TASK_ID).expect("образец задачи разбирается"),
        user_id: Uuid::parse_str(USER_ID).expect("образец пользователя разбирается"),
        title: "Позвонить маме".to_owned(),
        description: Some("Обсудить поездку".to_owned()),
        due_at: Some(
            Utc.with_ymd_and_hms(2026, 10, 12, 15, 0, 0)
                .single()
                .expect("срок образца существует"),
        ),
        due_has_time: true,
        start_at: None,
        start_has_time: false,
        recurrence_rule: None,
        recurrence_mode: plannir::tasks::domain::RecurrenceMode::default(),
        series_id: None,
        recurrence_spawned_id: None,
        subtask_counts: None,
        remind_at: Some(
            Utc.with_ymd_and_hms(2026, 10, 12, 14, 0, 0)
                .single()
                .expect("напоминание образца существует"),
        ),
        status: TaskStatus::Todo,
        priority: 2,
        tags: vec!["семья".to_owned(), "звонок".to_owned()],
        created_at: Utc
            .with_ymd_and_hms(2026, 10, 10, 9, 30, 0)
            .single()
            .expect("создание образца существует"),
        priorities: Vec::new(),
        updated_at: Utc
            .with_ymd_and_hms(2026, 10, 11, 8, 15, 0)
            .single()
            .expect("обновление образца существует"),
    }
}

/// Один разбор: ровно одно событие.
fn parse_one(ics: &str) -> ParsedEvent {
    let mut events = parse_events(ics).expect("календарь разбирается");
    assert_eq!(events.len(), 1, "ожидалось одно событие в {ics}");
    events.remove(0)
}

#[test]
fn round_trip_keeps_task_fields() {
    let task = task();
    let ics = event_from_task(&task).expect("у задачи есть срок");

    // В ICS время только UTC: локальное — задача интерфейса.
    assert!(
        ics.contains("DTSTART:20261012T150000Z"),
        "начало должно быть в UTC с Z: {ics}"
    );
    assert!(
        ics.contains("DTEND:20261012T153000Z"),
        "конец = срок + 30 минут: {ics}"
    );

    let event = parse_one(&ics);

    assert!(event.is_ours(), "своё событие опознано по маркеру");
    assert_eq!(event.task_id, Some(task.id), "идентификатор задачи");
    assert_eq!(
        event.uid.as_deref(),
        Some(uid_for_task(task.id).as_str()),
        "UID стабилен"
    );
    assert_eq!(event.summary, task.title, "заголовок без изменений");
    assert_eq!(event.starts_at, task.due_at, "начало совпадает со сроком");
    assert_eq!(
        event.ends_at,
        task.due_at.map(|due| due + chrono::Duration::minutes(30)),
        "конец = срок + длительность по умолчанию"
    );
    assert_eq!(event.status.as_deref(), Some("CONFIRMED"), "статус события");
    assert!(!event.time_floating, "своё событие не плавающее");
    assert_eq!(event.raw_dtstart.as_deref(), Some("20261012T150000Z"));

    let description = event.description.expect("описание перенесено");
    assert!(
        description.contains("Обсудить поездку"),
        "текст задачи в описании: {description}"
    );
    assert!(
        description.contains(&task.id.to_string()),
        "ссылка на задачу в описании: {description}"
    );
    assert!(
        description.contains("Теги: семья, звонок"),
        "теги в описании: {description}"
    );
}

#[test]
fn uid_is_stable_between_calls_and_distinct_between_tasks() {
    let first = task();
    let mut second = task();
    second.id = Uuid::parse_str("0a1b2c3d-4e5f-4061-8273-849506172839").expect("второй id");

    let uid_first = uid_for_task(first.id);
    assert_eq!(uid_first, uid_for_task(first.id), "тот же id — тот же UID");
    assert_eq!(
        uid_first,
        format!("{TASK_ID}@personal-planner"),
        "UID выводится из id детерминированно"
    );
    assert_ne!(
        uid_first,
        uid_for_task(second.id),
        "разные задачи — разные UID"
    );

    // Тот же UID и в самом событии, и после повторного построения.
    let ics = event_from_task(&first).expect("срок есть");
    let again = event_from_task(&first).expect("срок есть");
    assert_eq!(ics, again, "построение события детерминировано");
    let event = parse_one(&ics);
    assert_eq!(event.uid.as_deref(), Some(uid_first.as_str()));
}

#[test]
fn canceled_task_becomes_cancelled_event() {
    let mut sample = task();
    sample.status = TaskStatus::Canceled;

    let event = parse_one(&event_from_task(&sample).expect("срок есть"));
    assert_eq!(
        event.status.as_deref(),
        Some("CANCELLED"),
        "отменённая задача — отменённое событие"
    );

    for status in [
        TaskStatus::Backlog,
        TaskStatus::Todo,
        TaskStatus::Doing,
        TaskStatus::Done,
    ] {
        let mut other = task();
        other.status = status;
        let event = parse_one(&event_from_task(&other).expect("срок есть"));
        assert_eq!(
            event.status.as_deref(),
            Some("CONFIRMED"),
            "статус {status:?} остаётся подтверждённым событием"
        );
    }
}

#[test]
fn task_without_due_at_is_refused_not_invented() {
    let mut task = task();
    task.due_at = None;

    match event_from_task(&task) {
        Err(IcsError::NoDueAt(id)) => assert_eq!(id, task.id, "ошибка называет задачу"),
        other => panic!("ожидалась NoDueAt, получено: {other:?}"),
    }
}

#[test]
fn escaped_and_long_values_survive_round_trip() {
    let mut task = task();
    task.title = format!(
        "Совещание; тема, «доклад» {}",
        "с длинным заголовком".repeat(12)
    );
    task.description = Some("Первая строка\nВторая, с запятой; и точкой с запятой".to_owned());

    let ics = event_from_task(&task).expect("срок есть");
    assert!(
        ics.contains("\r\n ") || ics.lines().count() > 8,
        "длинные строки складываются: {} строк",
        ics.lines().count()
    );

    let event = parse_one(&ics);
    assert_eq!(
        event.summary, task.title,
        "заголовок переживает складывание строк и экранирование"
    );
    let description = event.description.expect("описание есть");
    assert!(
        description.contains("Вторая, с запятой; и точкой с запятой"),
        "описание переживает экранирование: {description}"
    );
}

#[test]
fn foreign_event_without_marker_is_parsed_but_not_ours() {
    let ics = "BEGIN:VCALENDAR\r\n\
VERSION:2.0\r\n\
PRODID:-//Example Corp//Example//EN\r\n\
BEGIN:VEVENT\r\n\
UID:foreign-1@example.com\r\n\
DTSTAMP:20261011T120000Z\r\n\
DTSTART:20261013T090000Z\r\n\
DTEND:20261013T100000Z\r\n\
SUMMARY:Встреча с врачом\r\n\
END:VEVENT\r\n\
END:VCALENDAR\r\n";

    let event = parse_one(ics);
    assert!(!event.is_ours(), "чужое событие не считается задачей");
    assert_eq!(event.task_id, None);
    assert_eq!(event.uid.as_deref(), Some("foreign-1@example.com"));
    assert_eq!(event.summary, "Встреча с врачом");
    assert_eq!(
        event.starts_at,
        Utc.with_ymd_and_hms(2026, 10, 13, 9, 0, 0).single(),
        "чужое время читается"
    );
}

#[test]
fn foreign_event_with_broken_marker_is_not_mistaken_for_a_task() {
    let ics = format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//EN\r\nBEGIN:VEVENT\r\n\
UID:weird-1@example.com\r\nDTSTAMP:20261011T120000Z\r\nDTSTART:20261013T090000Z\r\n\
SUMMARY:Почти наше\r\n{TASK_MARKER}:не-uuid\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    );

    let event = parse_one(&ics);
    assert_eq!(
        event.task_id, None,
        "неразбираемый маркер не выдаётся за задачу"
    );
    assert!(!event.is_ours());
}

#[test]
fn floating_and_tzid_times_are_never_guessed() {
    // Плавающее время (без Z) принимается за UTC, но помечается флагом.
    let floating = parse_one(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//EN\r\nBEGIN:VEVENT\r\n\
UID:f@example.com\r\nDTSTAMP:20261011T120000Z\r\nDTSTART:20261013T090000\r\n\
SUMMARY:Без зоны\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
    );
    assert!(floating.time_floating, "плавающее время помечено");
    assert_eq!(
        floating.starts_at,
        Utc.with_ymd_and_hms(2026, 10, 13, 9, 0, 0).single()
    );

    // TZID=UTC — это UTC.
    let utc = parse_one(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//EN\r\nBEGIN:VEVENT\r\n\
UID:u@example.com\r\nDTSTAMP:20261011T120000Z\r\nDTSTART;TZID=UTC:20261013T090000\r\n\
SUMMARY:UTC зона\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
    );
    assert_eq!(
        utc.starts_at,
        Utc.with_ymd_and_hms(2026, 10, 13, 9, 0, 0).single(),
        "TZID=UTC переводится"
    );

    // Чужая зона: момента нет, сырое значение сохранено, паники нет.
    let other_zone = parse_one(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//EN\r\nBEGIN:VEVENT\r\n\
UID:m@example.com\r\nDTSTAMP:20261011T120000Z\r\nDTSTART;TZID=Europe/Moscow:20261013T090000\r\n\
SUMMARY:Москва\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
    );
    assert_eq!(
        other_zone.starts_at,
        Utc.with_ymd_and_hms(2026, 10, 13, 6, 0, 0).single(),
        "Europe/Moscow (UTC+3) → 09:00 MSK = 06:00 UTC"
    );
    assert_eq!(
        other_zone.raw_dtstart.as_deref(),
        Some("20261013T090000;TZID=Europe/Moscow"),
        "сырое значение сохранено для разбора выше по стеку"
    );
    assert_eq!(
        other_zone.summary, "Москва",
        "событие всё равно возвращается"
    );

    // Событие на весь день.
    let all_day = parse_one(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//EN\r\nBEGIN:VEVENT\r\n\
UID:d@example.com\r\nDTSTAMP:20261011T120000Z\r\nDTSTART;VALUE=DATE:20261013\r\n\
SUMMARY:День\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
    );
    assert_eq!(
        all_day.starts_at,
        Utc.with_ymd_and_hms(2026, 10, 13, 0, 0, 0).single(),
        "день целиком начинается в полночь UTC"
    );
    assert!(all_day.time_floating);
}

#[test]
fn broken_input_returns_errors_and_never_panics() {
    let cases: Vec<(&str, String)> = vec![
        ("пустая строка", String::new()),
        (
            "обрезанный календарь",
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:x@example.com\r\n".to_owned(),
        ),
        ("мусор", "не календарь вовсе".to_owned()),
        (
            "битая дата",
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//EN\r\nBEGIN:VEVENT\r\n\
UID:b@example.com\r\nDTSTAMP:20261011T120000Z\r\nDTSTART:2026-10-13 09:00\r\n\
SUMMARY:Битое время\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
                .to_owned(),
        ),
        (
            "переводы строк CRLF без завершения",
            "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//EN\r\nBEGIN:VEVENT\r\n\
UID:c@example.com\r\nDTSTAMP:20261011T120000Z\r\nDTSTART:20261013T090000Z\r\n\
SUMMARY:Без конца события\r\n"
                .to_owned(),
        ),
    ];

    for (name, input) in cases {
        match parse_events(&input) {
            Ok(events) => {
                for event in events {
                    let _ = event.is_ours();
                }
            }
            Err(IcsError::InvalidCalendar(message)) => {
                assert!(!message.is_empty(), "{name}: причина ошибки непуста");
            }
            Err(other) => panic!("{name}: неожиданная ошибка {other:?}"),
        }
    }
}

#[test]
fn oversize_input_is_refused_with_numbers() {
    let huge = "X".repeat(2 * 1024 * 1024);

    match parse_events(&huge) {
        Err(IcsError::TooLarge { bytes, limit }) => {
            assert_eq!(bytes, huge.len(), "в ошибке фактический размер");
            assert_eq!(limit, 1024 * 1024, "в ошибке объявленный предел");
        }
        other => panic!("ожидалась TooLarge, получено: {other:?}"),
    }
}

#[test]
fn no_unwrap_in_parsing_path() {
    // Требование карты: на путях разбора чужого ввода нет unwrap/expect.
    // Проверяется чтением файла: тест падает, если они появятся.
    let source = include_str!("../src/calendar/ics.rs");
    let body = source
        .split("impl fmt::Display for ParsedEvent")
        .next()
        .expect("код до Display-реализации");

    for (number, line) in body.lines().enumerate() {
        assert!(
            !line.contains(".unwrap()") && !line.contains(".expect("),
            "строка {}: unwrap/expect в не-тестовом коде: {line}",
            number + 1
        );
    }
}
