//! P4-T4: golden-корпус извлечения — ≥30 русских фраз, фиксированные `now`
//! и `tz_offset_minutes = 180` (MSK). Детерминировано: в парсере нет
//! `Utc::now()`, время даём мы.
//!
//! Повторное прогоняние: испытания не имеют общего состояния — любое число
//! запусков даёт один и тот же результат.

use plannir::voice::extract::{
    DateParser, ExtractedTask, from_transcript, needs_review_for, truncate_chars,
};

/// Фиксированная «сейчас»: 2026-10-11 (вс) 09:00 UTC = 12:00 MSK.
fn fixed_now() -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::parse_from_rfc3339("2026-10-11T09:00:00Z")
        .expect("константа зашита в исходнике")
        .with_timezone(&chrono::Utc)
}

/// Парсер с фиксированным временем (внутри парсера `Utc::now()` нет).
fn parser() -> DateParser {
    DateParser {
        now: fixed_now(),
        tz_offset_minutes: 180,
    }
}

fn at(s: &str) -> chrono::DateTime<chrono::Utc> {
    chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%MZ")
        .expect("константа зашита в исходнике")
        .and_utc()
}

/// Строка таблицы: фраза → ожидаемые поля.
/// `due` — ISO-UTC (`Z`) либо `None`; `remind` — минуты до напоминания.
struct Case {
    phrase: &'static str,
    due: Option<&'static str>,
    remind: Option<i32>,
    /// Маркер, обязанный встретиться в `title` (для fallback `title` — сама фраза).
    keyword: &'static str,
}

const CASES: [Case; 33] = [
    // — «завтра», «послезавтра», явные даты —
    Case {
        phrase: "Позвонить маме завтра в 18:00",
        due: Some("2026-10-12T15:00Z"),
        remind: None,
        keyword: "маме",
    },
    Case {
        phrase: "Сдать отчёт 12.10.2026 18:00",
        due: Some("2026-10-12T15:00Z"),
        remind: None,
        keyword: "отчёт",
    },
    Case {
        phrase: "Купить билеты 2026-10-25",
        due: Some("2026-10-25T06:00Z"),
        remind: None,
        keyword: "билеты",
    },
    Case {
        phrase: "Напомнить завтра утром про почту",
        due: Some("2026-10-12T06:00Z"),
        remind: None,
        keyword: "почту",
    },
    Case {
        phrase: "Передать документы послезавтра",
        due: Some("2026-10-13T06:00Z"),
        remind: None,
        keyword: "документы",
    },
    Case {
        phrase: "Погасить кредит 20.10.2026",
        due: Some("2026-10-20T06:00Z"),
        remind: None,
        keyword: "кредит",
    },
    Case {
        phrase: "Собрать вещи завтра в 12:00",
        due: Some("2026-10-12T09:00Z"),
        remind: None,
        keyword: "вещи",
    },
    Case {
        phrase: "Оплатить страховку 28.10.2026 10:00",
        due: Some("2026-10-28T07:00Z"),
        remind: None,
        keyword: "страховку",
    },
    Case {
        phrase: "Заказать торт 15.10.2026 13:00",
        due: Some("2026-10-15T10:00Z"),
        remind: None,
        keyword: "торт",
    },
    Case {
        phrase: "Оплатить абонемент 30.10.2026",
        due: Some("2026-10-30T06:00Z"),
        remind: None,
        keyword: "абонемент",
    },
    Case {
        phrase: "Оплатить ЖКХ 03.11.2026",
        due: Some("2026-11-03T06:00Z"),
        remind: None,
        keyword: "ЖКХ",
    },
    // — дни недели —
    Case {
        phrase: "Встретиться с Анной в пятницу",
        due: Some("2026-10-16T06:00Z"),
        remind: None,
        keyword: "Анной",
    },
    Case {
        phrase: "Сдать справку в пятницу вечером",
        due: Some("2026-10-16T15:00Z"),
        remind: None,
        keyword: "справку",
    },
    Case {
        phrase: "Вымыть окна в субботу утром",
        due: Some("2026-10-17T06:00Z"),
        remind: None,
        keyword: "окна",
    },
    // — время дня —
    Case {
        phrase: "Принести воду вечером",
        due: Some("2026-10-11T15:00Z"),
        remind: None,
        keyword: "воду",
    },
    Case {
        phrase: "Приготовить ужин вечером",
        due: Some("2026-10-11T15:00Z"),
        remind: None,
        keyword: "ужин",
    },
    Case {
        phrase: "Заехать за подарком завтра вечером",
        due: Some("2026-10-12T15:00Z"),
        remind: None,
        keyword: "подарком",
    },
    // — «через N» —
    Case {
        phrase: "Созвон с командой через 2 дня",
        due: Some("2026-10-13T06:00Z"),
        remind: None,
        keyword: "командой",
    },
    Case {
        phrase: "Сдать проект через неделю",
        due: Some("2026-10-18T06:00Z"),
        remind: None,
        keyword: "проект",
    },
    Case {
        phrase: "Выезд на дачу через 3 дня в 10:00",
        due: Some("2026-10-14T07:00Z"),
        remind: None,
        keyword: "дачу",
    },
    Case {
        phrase: "Собрать рюкзак через 5 дней",
        due: Some("2026-10-16T06:00Z"),
        remind: None,
        keyword: "рюкзак",
    },
    // — «в ЧЧ:ММ» (время без даты) —
    Case {
        phrase: "Встреча в 15:00",
        due: Some("2026-10-11T12:00Z"),
        remind: None,
        keyword: "Встреча",
    },
    Case {
        phrase: "Позвонить заказчику в 20:30",
        due: Some("2026-10-11T17:30Z"),
        remind: None,
        keyword: "заказчику",
    },
    Case {
        phrase: "Принести цветы в 17:00",
        due: Some("2026-10-11T14:00Z"),
        remind: None,
        keyword: "цветы",
    },
    Case {
        phrase: "Передать ключи в 08:00",
        due: Some("2026-10-12T05:00Z"),
        remind: None,
        keyword: "ключи",
    }, // 08:00 уже прошло → завтра
    Case {
        phrase: "Передать отчёт в 13:00",
        due: Some("2026-10-11T10:00Z"),
        remind: None,
        keyword: "отчёт",
    },
    Case {
        phrase: "Запись к врачу 2026-10-30 14:30",
        due: Some("2026-10-30T11:30Z"),
        remind: None,
        keyword: "врачу",
    },
    // — дата + «за N» (напоминание) —
    Case {
        phrase: "Созвон завтра в 19:00, напомни за час",
        due: Some("2026-10-12T16:00Z"),
        remind: Some(60),
        keyword: "напомни",
    },
    Case {
        phrase: "Передать документы завтра за 15 минут",
        due: Some("2026-10-12T06:00Z"),
        remind: Some(15),
        keyword: "документы",
    },
    Case {
        phrase: "Пополнить карту 25.10.2026 за 2 часа",
        due: Some("2026-10-25T06:00Z"),
        remind: Some(120),
        keyword: "карту",
    },
    // — без даты → None —
    Case {
        phrase: "Написать письмо",
        due: None,
        remind: None,
        keyword: "письмо",
    },
    Case {
        phrase: "Поправить код и прогнать тесты",
        due: None,
        remind: None,
        keyword: "код",
    },
    // — не поддерживаем в v1 (фиксация решения): «на следующей неделе» —
    Case {
        phrase: "Позвонить в поддержку на следующей неделе",
        due: None,
        remind: None,
        keyword: "поддержку",
    },
];

/// Тест точности: доля совпавших полей ≥ 0.9. Поля на строку: due, remind,
/// title, priority. Дробь печатается в отчёт (docs/tasks/P4-T4.md).
#[test]
fn golden_corpus_accuracy_ge_90_percent() {
    let p = parser();
    let mut matched = 0usize;
    let mut total = 0usize;
    let mut failed: Vec<String> = Vec::new();

    for case in CASES {
        let extraction = from_transcript(case.phrase);
        let due = p.parse_due(case.phrase);
        let remind = p.parse_remind_offset(case.phrase);
        let expected_due = case.due.map(at);

        total += 1;
        if due == expected_due {
            matched += 1;
        } else {
            failed.push(format!(
                "due: «{}» (ож. {:?}, вышло {:?})",
                case.phrase, expected_due, due
            ));
        }

        total += 1;
        if remind == case.remind {
            matched += 1;
        } else {
            failed.push(format!("remind: {}", case.phrase));
        }

        total += 1;
        let title_ok = extraction.task.title == case.phrase.trim()
            && extraction.task.title.contains(case.keyword);
        if title_ok {
            matched += 1;
        } else {
            failed.push(format!("title: {}", case.phrase));
        }

        total += 1;
        if extraction.task.priority == plannir::tasks::domain::DEFAULT_PRIORITY {
            matched += 1;
        } else {
            failed.push(format!("priority: {}", case.phrase));
        }
    }

    let ratio = matched as f32 / total as f32;
    eprintln!("golden: точность {matched}/{total} = {ratio:.4} (порог 0.90); неудачи: {failed:?}");
    assert!(
        ratio >= 0.9,
        "точность {ratio:.4} ниже порога 0.9: {failed:?}"
    );
    assert!(
        CASES.len() >= 30,
        "корпус должен содержать не менее 30 фраз"
    );
}

/// Детерминированность: два независимых прогона дают идентичный результат.
#[test]
fn golden_corpus_is_deterministic() {
    let run = |phrase: &str| {
        let p = parser();
        (p.parse_due(phrase), p.parse_remind_offset(phrase))
    };
    for case in CASES {
        assert_eq!(
            run(case.phrase),
            run(case.phrase),
            "нет детерминированности: {}",
            case.phrase
        );
    }
}

/// Мусор: пустая строка, 200 пробелов, эмодзи — обрезка/`needs_review`, без паники.
#[test]
fn garbage_input_needs_review_without_panic() {
    let phrases: Vec<String> = vec![
        String::new(),
        " ".repeat(200),
        "\t\n ".to_owned(),
        "🎉🔊✂️".to_owned(),
    ];
    for phrase in &phrases {
        let direct = from_transcript(phrase);
        assert!(direct.needs_review);
        assert_eq!(direct.source, "fallback");
        assert_eq!(direct.task.due_at, None);
    }
    // пробельный текст — title пуст (невалиден правилом 3..512), без паники
    assert_eq!(from_transcript("   ").task.title, "");
    assert!(!"   ".trim().chars().next().is_some());
}

/// Текст ≥20 000 символов → обрезка до 512 char, без паники.
#[test]
fn very_long_text_is_truncated_not_panicked() {
    let long = "н".repeat(20_000);
    let extraction = from_transcript(&long);
    assert_eq!(extraction.task.title.chars().count(), 512);
    assert!(extraction.needs_review);
    assert_eq!(extraction.source, "fallback");
    assert!(long.chars().count() >= 20_000);
}

/// Деградация без LLM: `title = текст`, `source = "fallback"`, `confidence = 0.0`.
#[test]
fn fallback_without_llm_fields() {
    let phrase = "Позвонить маме завтра в 18:00";
    let extraction = from_transcript(phrase);
    let task: &ExtractedTask = &extraction.task;
    assert_eq!(task.title, phrase);
    assert_eq!(task.due_at, None);
    assert_eq!(task.remind_offset_min, None);
    assert_eq!(task.tags.len(), 0);
    assert_eq!(task.confidence, 0.0);
    assert!(extraction.needs_review, "fallback всегда на подтверждение");
    assert_eq!(extraction.source, "fallback");
}

/// `confidence < 0.8` → `needs_review = true` (граница 0.8 — без «<»).
#[test]
fn confidence_threshold_boundary() {
    assert!(needs_review_for(0.0));
    assert!(needs_review_for(0.79));
    assert!(!needs_review_for(0.8));
    assert!(!needs_review_for(1.0));
}

/// Обрезка идёт по char, а не по байт (кириллица — 2 байта).
#[test]
fn truncation_counts_chars_not_bytes() {
    assert_eq!(truncate_chars("абв", 2).chars().count(), 2);
    assert_eq!(truncate_chars("абв", 2), "аб");
    assert_eq!(truncate_chars("", 5), "");
}

// ── Шаг 4: LLM-извлечение (мок-сервер, живых сервисов не требуется) ─────────

use clap::Parser as _;
use httpmock::Method::POST;
use httpmock::MockServer;
use plannir::config::{Config, Secret};
use plannir::voice::extract::{ExtractProviderKind, LlmExtractor};
use std::time::Duration;

/// Ответ `/chat/completions` с указанным содержимым.
fn chat_body(content: &str) -> String {
    serde_json::json!({"choices": [{"message": {"role": "assistant", "content": content}}]})
        .to_string()
}

fn extractor(server: &MockServer, api_key: Option<Secret>, timeout: Duration) -> LlmExtractor {
    LlmExtractor::new(server.base_url(), "test-model".to_owned(), api_key, timeout)
}

/// Валидный JSON: `title` берётся у модели, дата и напоминание — у парсера фразы.
#[tokio::test]
async fn llm_extracts_fields_and_phrase_date_wins() {
    let server = MockServer::start();
    let mock = server.mock(|when, then| {
        when.method(POST).path("/chat/completions");
        then.status(200).body(chat_body(
            r#"{"title":"Позвонить маме","due_at":"2026-12-31T10:00:00Z","remind_offset_min":15,
                "priority":2,"tags":["семья"],"confidence":0.91}"#,
        ));
    });

    let phrase = "Позвонить маме 12.10.2026 18:00 за 30 минут";
    let extraction = extractor(
        &server,
        Some(Secret::new("test-fixture-key")),
        Duration::from_secs(5),
    )
    .extract(phrase, &parser())
    .await;

    assert_eq!(extraction.source, "llm");
    assert!(!extraction.needs_review, "0.91 выше порога 0.8");
    assert_eq!(extraction.task.title, "Позвонить маме");
    assert_eq!(
        extraction.task.due_at,
        parser().parse_due(phrase),
        "дата фразы приоритетнее даты модели"
    );
    assert_eq!(extraction.task.remind_offset_min, Some(30));
    assert_eq!(extraction.task.priority, 2);
    assert_eq!(extraction.task.tags, vec!["семья".to_owned()]);
    mock.assert_calls(1);
}

/// Мусор вместо JSON, `401`, таймаут и отсутствие ключа — деградация, не паника.
#[tokio::test]
async fn llm_failures_fall_back_without_panic() {
    let phrase = "Позвонить маме завтра";

    // мусор вместо JSON
    let garbage = MockServer::start();
    let mock = garbage.mock(|when, then| {
        when.method(POST).path("/chat/completions");
        then.status(200).body("это не JSON вовсе");
    });
    let extraction = extractor(
        &garbage,
        Some(Secret::new("test-fixture-key")),
        Duration::from_secs(5),
    )
    .extract(phrase, &parser())
    .await;
    assert_eq!(extraction.source, "fallback");
    assert_eq!(extraction.task.title, phrase);
    assert!(extraction.needs_review);
    mock.assert_calls(1);

    // 401
    let unauthorized = MockServer::start();
    let mock = unauthorized.mock(|when, then| {
        when.method(POST).path("/chat/completions");
        then.status(401).body(r#"{"error":"invalid api key"}"#);
    });
    let extraction = extractor(
        &unauthorized,
        Some(Secret::new("test-fixture-key")),
        Duration::from_secs(5),
    )
    .extract(phrase, &parser())
    .await;
    assert_eq!(extraction.source, "fallback");
    mock.assert_calls(1);

    // таймаут: мок отвечает позже, чем таймаут клиента
    let slow = MockServer::start();
    let mock = slow.mock(|when, then| {
        when.method(POST).path("/chat/completions");
        then.status(200)
            .delay(Duration::from_millis(700))
            .body(chat_body(r#"{"title":"Позвонить маме","confidence":0.95}"#));
    });
    let extraction = extractor(
        &slow,
        Some(Secret::new("test-fixture-key")),
        Duration::from_millis(200),
    )
    .extract(phrase, &parser())
    .await;
    assert_eq!(extraction.source, "fallback", "таймаут не должен всплывать");
    mock.assert_calls(1);

    // нет ключа: запрос не уходит вовсе
    let untouched = MockServer::start();
    let mock = untouched.mock(|when, then| {
        when.method(POST).path("/chat/completions");
        then.status(200)
            .body(chat_body(r#"{"title":"Позвонить маме","confidence":0.95}"#));
    });
    let extraction = extractor(&untouched, None, Duration::from_secs(5))
        .extract(phrase, &parser())
        .await;
    assert_eq!(extraction.source, "fallback");
    assert_eq!(mock.calls(), 0, "без EXTRACT_API_KEY запрос не уходит");
}

/// Поля вне доменных правил (`title` короче 3 символов) — деградация.
#[tokio::test]
async fn llm_invalid_title_falls_back() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(POST).path("/chat/completions");
        then.status(200)
            .body(chat_body(r#"{"title":"ab","confidence":0.99}"#));
    });

    let phrase = "Позвонить маме завтра";
    let extraction = extractor(
        &server,
        Some(Secret::new("test-fixture-key")),
        Duration::from_secs(5),
    )
    .extract(phrase, &parser())
    .await;
    assert_eq!(extraction.source, "fallback");
    assert_eq!(extraction.task.title, phrase);
}

/// Очень длинный текст (≥20 000 символов) не роняет извлечение: текст уходит
/// обрезанным до 8 КБ (границу проверяет модульный тест `truncate_bytes`).
#[tokio::test]
async fn llm_very_long_text_does_not_panic() {
    let server = MockServer::start();
    let mock = server.mock(|when, then| {
        when.method(POST).path("/chat/completions");
        then.status(200).body(chat_body(
            r#"{"title":"Разобрать длинное сообщение","priority":1,"confidence":0.9}"#,
        ));
    });

    let long = format!("{} и ещё немного текста", "слово ".repeat(4_000));
    assert!(
        long.chars().count() >= 20_000,
        "текст действительно длинный"
    );
    let extraction = extractor(
        &server,
        Some(Secret::new("test-fixture-key")),
        Duration::from_secs(5),
    )
    .extract(&long, &parser())
    .await;

    assert_eq!(extraction.source, "llm");
    assert_eq!(extraction.task.title, "Разобрать длинное сообщение");
    mock.assert_calls(1);
}

/// `EXTRACT_PROVIDER` из конфига: `llm` даёт ветку LLM, дефолт — `none`.
/// Проверка дефолта гейтится окружением (`env =` перекрывает `default_value`).
#[test]
fn extract_provider_switches_by_config() {
    let config = Config::parse_from([
        "plannir",
        "--database-url",
        "postgres://127.0.0.1:1/planner",
        "--extract-provider",
        "llm",
        "--extract-base-url",
        "http://127.0.0.1:9/v1",
    ]);
    assert_eq!(config.extract_provider, ExtractProviderKind::Llm);
    assert_eq!(config.extract_base_url, "http://127.0.0.1:9/v1");
    assert!(
        config.extract_api_key.is_none(),
        "ключ не задан — значение по умолчанию пустое"
    );

    if std::env::var_os("EXTRACT_PROVIDER").is_none() {
        let default_config = Config::parse_from([
            "plannir",
            "--database-url",
            "postgres://127.0.0.1:1/planner",
        ]);
        assert_eq!(
            default_config.extract_provider,
            ExtractProviderKind::Disabled,
            "без EXTRACT_PROVIDER извлечение без LLM"
        );
    }
}
