//! Прогон извлечения полей задачи на наборе фраз фикстур (P0-T4.0).
//!
//! Читает фикстуры `--fixtures <dir>/<id>.json` (схема — см. deploy/staging/extract-eval.py),
//! для каждой фразы:
//!  - детерминированный оракул — парсер сроков/напоминаний + деградация [`from_transcript`]
//!    (тот путь, что даёт `EXTRACT_PROVIDER=none`, только с датами и напоминанием из парсера);
//!  - LLM — production-путь [`LlmExtractor::extract`] (`EXTRACT_PROVIDER=llm`).
//!
//! Печатает один JSON-документ на stdout:
//! `{"now": ..., "tz_offset_minutes": ..., "fixtures_dir": ..., "results": [{id, phrase, expected, deterministic, llm|null}]}`.
//!
//! Секреты не печатаются: ключ берётся из env-переменной (имя по `--api-key-env`) и
//! нигде в вывод не выводится.

use std::time::Instant;

use chrono::{DateTime, Utc};
use plannir::config::Secret;
use plannir::voice::extract::{DateParser, Extraction, LlmExtractor, from_transcript};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
struct Expected {
    #[serde(default)]
    due_at: Option<String>,
    #[serde(default)]
    remind_offset_min: Option<i32>,
    #[serde(default)]
    title_keyword: String,
    #[serde(default)]
    priority: Option<i32>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    phone: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Fixture {
    id: String,
    phrase: String,
    #[serde(default)]
    expected: Expected,
}

#[derive(Debug, Clone, Serialize)]
struct ExtractedOut {
    title: String,
    description: Option<String>,
    due_at: Option<String>,
    due_has_time: bool,
    remind_offset_min: Option<i32>,
    priority: i32,
    tags: Vec<String>,
    confidence: f32,
    source: String,
    needs_review: bool,
}

#[derive(Debug, Serialize)]
struct LlmOut {
    #[serde(flatten)]
    fields: ExtractedOut,
    latency_ms: u128,
}

#[derive(Debug, Serialize)]
struct ResultOut {
    id: String,
    phrase: String,
    expected: Expected,
    deterministic: ExtractedOut,
    llm: Option<LlmOut>,
}

fn extracted_to_out(extraction: &Extraction) -> ExtractedOut {
    let task = &extraction.task;
    ExtractedOut {
        title: task.title.clone(),
        description: task.description.clone(),
        due_at: task.due_at.map(|d| d.to_rfc3339()),
        due_has_time: task.due_has_time,
        remind_offset_min: task.remind_offset_min,
        priority: task.priority,
        tags: task.tags.clone(),
        confidence: task.confidence,
        source: extraction.source.to_owned(),
        needs_review: extraction.needs_review,
    }
}

/// Детерминированный оракул: деградация + календарь/напоминание из парсера.
fn deterministic(phrase: &str, parser: &DateParser) -> ExtractedOut {
    let mut extraction = from_transcript(phrase);
    if let Some(parsed_due) = parser.parse_due_full(phrase) {
        extraction.task.due_at = Some(parsed_due.moment);
        extraction.task.due_has_time = parsed_due.has_time;
    }
    extraction.task.remind_offset_min = parser.parse_remind_offset(phrase);
    extracted_to_out(&extraction)
}

fn usage(flag: &str) -> ! {
    eprintln!(
        "Требуется: --fixtures <dir> [--now <rfc3339>] [--tz <minutes>] \
         [--llm-base-url <url>] [--llm-model <model>] [--llm-timeout-secs <n>] \
         [--api-key-env <name>]\n— неизвестный аргумент: {flag}"
    );
    std::process::exit(2);
}

struct Args {
    fixtures: String,
    now: DateTime<Utc>,
    tz: i32,
    llm_base_url: Option<String>,
    llm_model: Option<String>,
    llm_timeout_secs: u64,
    api_key_env: String,
}

fn parse_args() -> Args {
    let mut fixtures = None;
    let mut now_text = None;
    let mut tz = 180;
    let mut llm_base_url = None;
    let mut llm_model = None;
    let mut llm_timeout_secs = 60;
    let mut api_key_env = "EXTRACT_API_KEY".to_owned();

    let mut argv: Vec<String> = std::env::args().skip(1).collect();
    while !argv.is_empty() {
        let flag = argv.remove(0);
        let flag_name = flag.clone();
        let mut take = |flag_name: &str| -> String {
            match argv.first() {
                Some(v) if !v.starts_with("--") => argv.remove(0),
                _ => usage(flag_name),
            }
        };
        match flag.as_str() {
            "--fixtures" => fixtures = Some(take(&flag_name)),
            "--now" => now_text = Some(take(&flag_name)),
            "--tz" => tz = take(&flag_name).parse().expect("--tz: целое число минут"),
            "--llm-base-url" => llm_base_url = Some(take(&flag_name)),
            "--llm-model" => llm_model = Some(take(&flag_name)),
            "--llm-timeout-secs" => {
                llm_timeout_secs = take(&flag_name)
                    .parse()
                    .expect("--llm-timeout-secs: число секунд");
            }
            "--api-key-env" => api_key_env = take(&flag_name),
            _ => usage(&flag_name),
        }
    }

    let fixtures = fixtures.unwrap_or_else(|| usage("extract-eval"));
    let now_text = now_text.unwrap_or_else(|| "2026-12-13T08:00:00Z".to_owned());
    let now = DateTime::parse_from_rfc3339(&now_text)
        .unwrap_or_else(|err| panic!("--now не RFC-3339 ({now_text}): {err}"))
        .with_timezone(&Utc);

    Args {
        fixtures,
        now,
        tz,
        llm_base_url,
        llm_model,
        llm_timeout_secs,
        api_key_env,
    }
}

fn main() {
    let args = parse_args();
    let parser = DateParser::new(args.now, args.tz);

    let mut entries: Vec<(String, Fixture)> = Vec::new();
    for entry in std::fs::read_dir(&args.fixtures).expect("read fixtures dir") {
        let entry = entry.expect("fixtures dir entry");
        if entry.path().extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let text = std::fs::read_to_string(entry.path()).expect("read fixture");
        let fixture: Fixture = serde_json::from_str(&text).expect("parse fixture");
        entries.push((entry.path().to_string_lossy().into_owned(), fixture));
    }
    entries.sort_by(|a, b| a.1.id.cmp(&b.1.id));

    if args.llm_base_url.is_none() {
        // Deterministic only; build the docs and exit.
        let results = entries
            .iter()
            .map(|(_, fixture)| ResultOut {
                id: fixture.id.clone(),
                phrase: fixture.phrase.clone(),
                expected: fixture.expected.clone(),
                deterministic: deterministic(&fixture.phrase, &parser),
                llm: None,
            })
            .collect::<Vec<_>>();
        let doc = serde_json::json!({
            "now": args.now.to_rfc3339(),
            "tz_offset_minutes": args.tz,
            "fixtures_dir": args.fixtures,
            "results": results,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&doc).expect("serialize results")
        );
        return;
    }

    let api_key = std::env::var(&args.api_key_env)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(Secret::new);
    let model = args
        .llm_model
        .clone()
        .or_else(|| std::env::var("EXTRACT_MODEL").ok())
        .unwrap_or_else(|| {
            eprintln!("модель не задана ни через --llm-model, ни через EXTRACT_MODEL");
            std::process::exit(2);
        });

    let mut results = Vec::with_capacity(entries.len());
    for (_, fixture) in &entries {
        // LLM — production-путь: LlmExtractor::extract (async). Выполняем на
        // однопоточном runtime: одно извлечение за раз, без вывода в stderr.
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        let extractor = LlmExtractor::new(
            args.llm_base_url.clone().expect("checked"),
            model.clone(),
            api_key.clone(),
            std::time::Duration::from_secs(args.llm_timeout_secs),
        );
        let start = Instant::now();
        let extraction = rt.block_on(extractor.extract(&fixture.phrase, &parser));
        let latency_ms = start.elapsed().as_millis();
        results.push(ResultOut {
            id: fixture.id.clone(),
            phrase: fixture.phrase.clone(),
            expected: fixture.expected.clone(),
            deterministic: deterministic(&fixture.phrase, &parser),
            llm: Some(LlmOut {
                fields: extracted_to_out(&extraction),
                latency_ms,
            }),
        });
    }

    let doc = serde_json::json!({
        "now": args.now.to_rfc3339(),
        "tz_offset_minutes": args.tz,
        "fixtures_dir": args.fixtures,
        "results": results,
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&doc).expect("serialize results")
    );
}
