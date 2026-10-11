//! LLM-извлечение полей задачи из текста (P4-T4, шаг 4).
//!
//! Контракт наружу — один: [`LlmExtractor::extract`] всегда возвращает
//! [`Extraction`]. Ошибка сети, таймаут, `401`, мусор вместо JSON, невалидные по
//! доменным правилам поля — всё это даёт деградацию [`from_transcript`]
//! (`source = "fallback"`, `needs_review = true`) и никогда паники: текст пришёл
//! извне (транскрипт голосового или сообщение бота).
//!
//! **Приоритет детерминированного парсера.** Даты и напоминания считает
//! [`DateParser`] по самой фразе; LLM их не переопределяет — модель лишь
//! заполняет то, чего в фразе нет (чистый `title`, приоритет, теги).
//!
//! Секреты и текст фразы не логируются: в журнал уходит только причина
//! деградации (`HTTP 401`, `таймаут`, ...), без тела запроса и ответа.

use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::Deserialize;

use super::dates::DateParser;
use super::{CONFIDENCE_THRESHOLD, ExtractedTask, Extraction, from_transcript, truncate_chars};
use crate::config::{Config, Secret};
use crate::tasks::domain;

/// Лимит текста фразы, уходящего в модель, **байт** (спецификация: не более 8 КБ).
pub const MAX_PROMPT_BYTES: usize = 8 * 1024;

/// Верхняя граница напоминания от модели, минут (30 суток). Модель может
/// вернуть абсурдный offset («за 10 лет») — такое значение не принимаем.
pub const MAX_REMIND_OFFSET_MIN: i32 = 30 * 24 * 60;

/// Системный промпт: строгая JSON-схема, ответ без пояснений.
pub const SYSTEM_PROMPT: &str = "Ты извлекаешь поля задачи из русской фразы. \
Ответь ТОЛЬКО объектом JSON без пояснений и без markdown:\n\
{\"title\": string, \"due_at\": string|null, \"remind_offset_min\": number|null, \
\"priority\": number, \"tags\": string[], \"confidence\": number}\n\
title — короткая формулировка дела без слов о дате и времени; \
due_at — ISO-8601 UTC или null; remind_offset_min — минут до срока или null; \
priority — 0..3 (1 — обычная); tags — до 20 меток; confidence — 0.0..1.0.";

/// Провайдер извлечения (`EXTRACT_PROVIDER`).
///
/// Имена значений (`none`, `llm`) фиксированы явно: `clap::ValueEnum` иначе
/// вывел бы `disabled` из имени варианта, и значение из `.env.example`
/// и `deploy/compose.yaml` не принималось бы.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum ExtractProviderKind {
    /// LLM не используется: деградация до `title = текст` (дефолт v1).
    #[value(name = "none")]
    Disabled,
    /// Извлечение через OpenAI-совместимый `/chat/completions`.
    Llm,
}

/// Обрезка текста до `max` **байт** без разрыва UTF-8 (кириллица — 2 байта/char).
pub fn truncate_bytes(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Поля, которые отдаёт модель. Все необязательные: неизвестные поля
/// игнорируются, отсутствующие не роняют разбор.
#[derive(Debug, Default, Deserialize)]
struct LlmFields {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    due_at: Option<String>,
    #[serde(default)]
    remind_offset_min: Option<i32>,
    #[serde(default)]
    priority: Option<i32>,
    #[serde(default)]
    tags: Option<Vec<String>>,
    #[serde(default)]
    confidence: Option<f32>,
}

#[derive(Debug, Deserialize)]
struct ChatResponse {
    #[serde(default)]
    choices: Vec<ChatChoice>,
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    message: ChatMessage,
}

#[derive(Debug, Deserialize)]
struct ChatMessage {
    #[serde(default)]
    content: Option<String>,
}

/// Клиент LLM-извлечения (OpenAI-совместимый `/chat/completions`).
#[derive(Debug, Clone)]
pub struct LlmExtractor {
    pub http: reqwest::Client,
    pub base_url: String,
    pub model: String,
    pub api_key: Option<Secret>,
    pub timeout: Duration,
}

impl LlmExtractor {
    /// Конструктор из конфига (`EXTRACT_*`).
    pub fn from_config(config: &Config) -> Self {
        Self::new(
            config.extract_base_url.clone(),
            config.extract_model.clone(),
            config.extract_api_key.clone(),
            Duration::from_secs(config.extract_timeout_secs),
        )
    }

    /// Прямой конструктор (испытания подставляют адрес мок-сервера).
    pub fn new(
        base_url: String,
        model: String,
        api_key: Option<Secret>,
        timeout: Duration,
    ) -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(timeout)
                .build()
                .expect("reqwest-клиент собирается из фиксированных настроек"),
            base_url: base_url.trim_end_matches('/').to_owned(),
            model,
            api_key,
            timeout,
        }
    }

    /// Извлечь поля задачи из фразы. Ошибка любой природы → деградация
    /// [`from_transcript`] (документация модуля).
    pub async fn extract(&self, phrase: &str, parser: &DateParser) -> Extraction {
        match self.request(phrase).await {
            Ok(body) => match parse_llm_response(&body, phrase, parser) {
                Some(extraction) => extraction,
                None => {
                    tracing::debug!("LLM-извлечение: ответ непригоден — деградация");
                    from_transcript(phrase)
                }
            },
            Err(reason) => {
                tracing::debug!(reason = %reason, "LLM-извлечение: деградация");
                from_transcript(phrase)
            }
        }
    }

    /// Один запрос к модели. `Err` — короткая причина без текста фразы
    /// (её пишет `tracing`).
    async fn request(&self, phrase: &str) -> Result<String, String> {
        let Some(key) = self.api_key.as_ref() else {
            return Err("не задан EXTRACT_API_KEY".to_owned());
        };

        let payload = serde_json::json!({
            "model": self.model,
            "messages": [
                {"role": "system", "content": SYSTEM_PROMPT},
                {"role": "user", "content": truncate_bytes(phrase.trim(), MAX_PROMPT_BYTES)},
            ],
            "response_format": {"type": "json_object"},
            "temperature": 0,
        });

        let response = self
            .http
            .post(format!("{}/chat/completions", self.base_url))
            .header("Content-Type", "application/json")
            .header("Authorization", format!("Bearer {}", key.expose()))
            .body(payload.to_string())
            .send()
            .await
            .map_err(|err| {
                if err.is_timeout() {
                    format!("таймаут > {} с", self.timeout.as_secs())
                } else {
                    "ошибка сети".to_owned()
                }
            })?;

        let status = response.status();
        if !status.is_success() {
            return Err(format!("HTTP {status}"));
        }

        response
            .text()
            .await
            .map_err(|_| "тело ответа не прочитано".to_owned())
    }
}

/// Разобрать ответ `/chat/completions` → [`Extraction`]. `None` — ответ или
/// извлечённые поля непригодны (вызывающий уходит в деградацию).
pub fn parse_llm_response(body: &str, phrase: &str, parser: &DateParser) -> Option<Extraction> {
    let envelope: ChatResponse = serde_json::from_str(body.trim()).ok()?;
    let content = envelope.choices.first()?.message.content.as_deref()?;
    let fields: LlmFields = serde_json::from_str(json_slice(content)?).ok()?;
    build_extraction(fields, phrase, parser)
}

/// Вырезать JSON-объект из ответа: локальные модели часто оборачивают его в
/// markdown-забор или добавляют пояснения вокруг.
fn json_slice(content: &str) -> Option<&str> {
    let trimmed = content.trim();
    if trimmed.starts_with('{') && trimmed.ends_with('}') {
        return Some(trimmed);
    }
    let start = trimmed.find('{')?;
    let end = trimmed.rfind('}')?;
    if end <= start {
        return None;
    }
    Some(&trimmed[start..=end])
}

/// Собрать результат: поля модели + доменная валидация + приоритет
/// детерминированного парсера по датам и напоминанию.
fn build_extraction(fields: LlmFields, phrase: &str, parser: &DateParser) -> Option<Extraction> {
    let title = truncate_chars(
        fields.title.unwrap_or_default().trim(),
        domain::TITLE_MAX_LEN,
    );
    let title_len = title.chars().count();
    if !(domain::TITLE_MIN_LEN..=domain::TITLE_MAX_LEN).contains(&title_len) {
        return None;
    }

    let priority = match fields.priority {
        Some(value) if (domain::PRIORITY_MIN..=domain::PRIORITY_MAX).contains(&value) => value,
        _ => domain::DEFAULT_PRIORITY,
    };

    let mut tags: Vec<String> = fields
        .tags
        .unwrap_or_default()
        .into_iter()
        .map(|tag| tag.trim().to_owned())
        .filter(|tag| !tag.is_empty() && tag.chars().count() <= domain::TAG_MAX_LEN)
        .take(domain::TAGS_MAX_COUNT)
        .collect();
    tags.dedup();

    let confidence = fields.confidence.unwrap_or(0.0).clamp(0.0, 1.0);

    // Даты и напоминание: парсер фразы приоритетнее модели; дата модели
    // принимается только в RFC-3339 и только в разумном окне будущего.
    let due_at = parser.parse_due(phrase).or_else(|| {
        fields
            .due_at
            .as_deref()
            .and_then(|raw| rfc3339_in_window(raw, parser))
    });
    let remind_offset_min = parser.parse_remind_offset(phrase).or(fields
        .remind_offset_min
        .filter(|minutes| *minutes > 0)
        .map(|minutes| minutes.min(MAX_REMIND_OFFSET_MIN)));

    Some(Extraction {
        task: ExtractedTask {
            title,
            due_at,
            remind_offset_min,
            priority,
            tags,
            confidence,
        },
        needs_review: confidence < CONFIDENCE_THRESHOLD,
        source: "llm",
    })
}

/// `due_at` из ответа модели: RFC-3339 в пределах доменного окна
/// (`now - 1 день .. now + 3650 дней`). Иначе — дата не принимается.
fn rfc3339_in_window(raw: &str, parser: &DateParser) -> Option<DateTime<Utc>> {
    let moment = DateTime::parse_from_rfc3339(raw.trim())
        .ok()?
        .with_timezone(&Utc);
    if moment < parser.now - domain::DUE_AT_PAST_WINDOW
        || moment > parser.now + domain::DUE_AT_FUTURE_WINDOW
    {
        return None;
    }
    Some(moment)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone as _;

    fn parser() -> DateParser {
        DateParser {
            now: Utc.with_ymd_and_hms(2026, 10, 11, 9, 0, 0).unwrap(),
            tz_offset_minutes: 180,
        }
    }

    fn response_with(content: &str) -> String {
        serde_json::json!({
            "choices": [{"message": {"role": "assistant", "content": content}}]
        })
        .to_string()
    }

    #[test]
    fn truncate_bytes_keeps_utf8_boundary() {
        let text = "а".repeat(100); // 200 байт
        let cut = truncate_bytes(&text, 101); // нечётный лимит — середина char
        assert_eq!(cut.len(), 100, "обрезали до границы символа");
        assert!(text.starts_with(cut));
        assert_eq!(
            truncate_bytes(&text, 1000).len(),
            200,
            "короткий текст не трогаем"
        );
    }

    #[test]
    fn valid_response_is_parsed_and_deterministic_date_wins() {
        let body = response_with(
            r#"{"title":"Позвонить маме","due_at":"2026-12-31T10:00:00Z",
                "remind_offset_min":15,"priority":2,"tags":["семья"],"confidence":0.91}"#,
        );
        let extraction = parse_llm_response(
            &body,
            "Позвонить маме 12.10.2026 18:00 за 30 минут",
            &parser(),
        )
        .expect("валидный ответ разбирается");
        assert_eq!(extraction.source, "llm");
        assert!(!extraction.needs_review, "0.91 выше порога 0.8");
        assert_eq!(extraction.task.title, "Позвонить маме");
        assert_eq!(
            extraction.task.due_at,
            parser().parse_due("12.10.2026 18:00"),
            "дата фразы приоритетнее даты модели"
        );
        assert_eq!(extraction.task.remind_offset_min, Some(30));
        assert_eq!(extraction.task.priority, 2);
        assert_eq!(extraction.task.tags, vec!["семья".to_owned()]);
    }

    #[test]
    fn markdown_fence_around_json_is_tolerated() {
        let body = response_with(
            "```json\n{\"title\":\"Купить хлеб\",\"confidence\":0.9,\"priority\":1}\n```",
        );
        let extraction =
            parse_llm_response(&body, "купить хлеб", &parser()).expect("JSON в заборе разбирается");
        assert_eq!(extraction.task.title, "Купить хлеб");
        assert_eq!(extraction.task.due_at, None);
    }

    #[test]
    fn short_title_is_rejected_by_domain_rules() {
        let body = response_with(r#"{"title":"ab","confidence":0.99}"#);
        assert!(
            parse_llm_response(&body, "позвонить маме", &parser()).is_none(),
            "title короче 3 символов — доменное правило, деградация"
        );
    }

    #[test]
    fn garbage_and_empty_choices_are_rejected() {
        for body in [
            response_with("это не JSON"),
            response_with(""),
            r#"{"choices":[]}"#.to_owned(),
            r#"{"choices":[{"message":{"content":null}}]}"#.to_owned(),
        ] {
            assert!(parse_llm_response(&body, "фраза", &parser()).is_none());
        }
    }

    #[test]
    fn priority_out_of_range_and_tags_are_normalized() {
        let body = response_with(
            r#"{"title":"Задача","priority":9,"tags":["ок","","  ","x"],"confidence":0.8}"#,
        );
        let extraction = parse_llm_response(&body, "задача", &parser()).expect("разбирается");
        assert_eq!(extraction.task.priority, domain::DEFAULT_PRIORITY);
        assert_eq!(extraction.task.tags, vec!["ок".to_owned(), "x".to_owned()]);
        assert!(!extraction.needs_review, "0.8 — не ниже порога");
    }

    #[test]
    fn due_at_outside_window_is_ignored() {
        let far =
            response_with(r#"{"title":"Задача","due_at":"2226-01-01T00:00:00Z","confidence":0.9}"#);
        let extraction = parse_llm_response(&far, "задача", &parser()).expect("разбирается");
        assert_eq!(
            extraction.task.due_at, None,
            "вне окна 3650 дней — не принимаем"
        );

        let no_date_in_phrase = "сделать отчёт";
        let near = response_with(
            r#"{"title":"Сделать отчёт","due_at":"2026-10-12T15:00:00Z","confidence":0.9}"#,
        );
        let extraction =
            parse_llm_response(&near, no_date_in_phrase, &parser()).expect("разбирается");
        assert_eq!(
            extraction.task.due_at,
            Utc.with_ymd_and_hms(2026, 10, 12, 15, 0, 0).single(),
            "даты в фразе нет — принимается дата модели"
        );
    }

    #[test]
    fn low_confidence_needs_review() {
        let body = response_with(r#"{"title":"Задача","confidence":0.5}"#);
        let extraction = parse_llm_response(&body, "задача", &parser()).expect("разбирается");
        assert_eq!(extraction.source, "llm");
        assert!(extraction.needs_review);
    }
}
