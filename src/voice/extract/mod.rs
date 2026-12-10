//! Извлечение полей задачи из русской фразы (P4-T4).
//!
//! Слои:
//! - [`dates`] — детерминированный разбор сроков (`chrono`, фиксированный
//!   сдвиг таймзоны, инъекция `now` — внутри парсера нет `Utc::now()`);
//! - [`llm`] — извлечение через OpenAI-совместимый `/chat/completions` по
//!   JSON-схеме (шаг 4); приоритет дат — у [`dates`], модель их не переопределяет;
//! - [`from_transcript`] — деградация без LLM: `title = текст`.
//!
//! `confidence < [CONFIDENCE_THRESHOLD]` → `needs_review = true`; подтверждение
//! пользователем (inline-кнопки) — P4-T5.
//!
//! Любая ошибка LLM (сеть, таймаут, `401`, мусор вместо JSON, поля вне доменных
//! правил) не всплывает наверх: [`llm::LlmExtractor::extract`] возвращает
//! деградацию с `source = "fallback"`.

use crate::tasks::domain;
use chrono::{DateTime, Utc};

pub mod dates;
pub mod llm;

/// Парсер с фиксированным сдвигом таймзоны.
pub use dates::DateParser;
/// Клиент LLM-извлечения и вид провайдера из `EXTRACT_PROVIDER`.
pub use llm::{ExtractProviderKind, LlmExtractor};

/// Извлечённые поля задачи. Интерфейс фиксирован — его зовёт P4-T5.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtractedTask {
    pub title: String,
    /// Дословный транскрипт без изменений (номера телефонов, числа сохраняются).
    pub description: Option<String>,
    /// Срок, UTC. `None` — дата в фразе не найдена (или неразборчива).
    pub due_at: Option<DateTime<Utc>>,
    /// Есть ли в сроке явное время. `false` — дата без времени (полночь
    /// местного дня): UI скрывает время, а в БД хранится `due_has_time = false`.
    /// У задачи без `due_at` — всегда `false`.
    pub due_has_time: bool,
    /// Минуты до напоминания («за 30 минут»). `None` — не сказано.
    pub remind_offset_min: Option<i32>,
    /// Приоритет: доменное правило 0..3.
    pub priority: i32,
    /// Теги (домен: до 20 шт. по 50 символов).
    pub tags: Vec<String>,
    /// Доверие к извлечению, `0.0..=1.0`.
    pub confidence: f32,
}

/// Результат извлечения: задача + признак «нужно подтверждение» + источник.
#[derive(Debug, Clone, PartialEq)]
pub struct Extraction {
    pub task: ExtractedTask,
    /// `true`, если `confidence < [CONFIDENCE_THRESHOLD]` или LLM не участвовал.
    pub needs_review: bool,
    /// `"fallback"` — без LLM ([`from_transcript`]), `"llm"` — через LLM.
    pub source: &'static str,
}

/// Ниже этого порога доверия результат уйдёт на подтверждение пользователем.
pub const CONFIDENCE_THRESHOLD: f32 = 0.8;

/// Максимальная длина заголовка, символов (совпадает с доменом: 3..512).
pub const MAX_TITLE_CHARS: usize = 512;

/// Нужно ли подтверждение при данном уровне доверия.
pub fn needs_review_for(confidence: f32) -> bool {
    confidence < CONFIDENCE_THRESHOLD
}

/// Обрезка до не более `max` **символов** (char, не байт).
pub fn truncate_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// Деградация без LLM (P4-T5 зовёт её при `EXTRACT_PROVIDER=none` и при любой
/// ошибке LLM): `title` = обрезанный по char текст, `confidence = 0.0`,
/// `source = "fallback"`, `needs_review = true`.
///
/// Пустой или пробельный текст — `title` пустой (невалиден доменным правилом
/// 3..512 символов), `needs_review = true`, паники нет.
pub fn from_transcript(text: &str) -> Extraction {
    let trimmed = text.trim();
    let title = truncate_chars(trimmed, MAX_TITLE_CHARS);
    Extraction {
        task: ExtractedTask {
            title,
            description: if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            },
            due_at: None,
            due_has_time: false,
            remind_offset_min: None,
            priority: domain::DEFAULT_PRIORITY,
            tags: Vec::new(),
            confidence: 0.0,
        },
        needs_review: true,
        source: "fallback",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_trims_and_truncates_by_chars() {
        let extraction = from_transcript("  позвонить маме  ");
        assert_eq!(extraction.task.title, "позвонить маме");
        assert_eq!(extraction.task.due_at, None);
        assert_eq!(extraction.task.remind_offset_min, None);
        assert_eq!(extraction.task.priority, domain::DEFAULT_PRIORITY);
        assert!(extraction.task.tags.is_empty());
        assert_eq!(extraction.task.confidence, 0.0);
        assert!(extraction.needs_review);
        assert_eq!(extraction.source, "fallback");
    }

    #[test]
    fn fallback_empty_and_whitespace_input_do_not_panic() {
        for text in ["", "   ", "\t\n\r "] {
            let extraction = from_transcript(text);
            assert_eq!(extraction.task.title, "", "title пуст — невалиден");
            assert!(extraction.needs_review);
            assert_eq!(extraction.source, "fallback");
        }
    }

    /// P11-T4: деградация без LLM заполняет описание полным (обрезанным)
    /// транскриптом, чтобы номер телефона не терялся; пустое — None.
    #[test]
    fn fallback_description_is_full_transcript_and_none_when_empty() {
        let text = "завтра срочно позвонить в суд по номеру 888";
        let extraction = from_transcript(text);
        assert_eq!(
            extraction.task.description.as_deref(),
            Some(text),
            "описание = транскрипт целиком, без перефразировки"
        );
        for text in ["", "   ", "\t\n "] {
            let extraction = from_transcript(text);
            assert_eq!(
                extraction.task.description, None,
                "пустой транскрипт → description = None"
            );
        }
    }

    #[test]
    fn fallback_truncates_to_512_chars_not_bytes() {
        // Кириллица — 2 байта на char: если бы обрезка шла по байтам,
        // получили бы нечётное число байт и панику/отсечение в середине UTF-8.
        let long = "а".repeat(MAX_TITLE_CHARS + 100);
        let extraction = from_transcript(&long);
        assert_eq!(extraction.task.title.chars().count(), MAX_TITLE_CHARS);
    }

    #[test]
    fn needs_review_boundaries() {
        assert!(needs_review_for(0.0));
        assert!(needs_review_for(0.79));
        assert!(!needs_review_for(0.8));
        assert!(!needs_review_for(1.0));
    }
}
