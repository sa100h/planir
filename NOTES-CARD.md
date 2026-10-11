# NOTES-CARD — P4-T4 · nlp-extraction (t_90351846)

Журнал прогресса. После ужатия контекста читаю ЭТОТ файл, не исходники.

## Роль и цель
Модуль src/voice/extract/ — из русского текста даёт ExtractedTask {title, due_at(UTC),
remind_offset_min, priority, tags, confidence}. Даты — детерминированный парсер
(chrono, tz_offset_minutes=180, инъекция now). Остальное — LLM JSON-схема.
confidence < 0.8 → needs_review. Без LLM — fallback title=текст.
Доказательство: golden-корпус ≥30 русских фраз, точность ≥90%.

## Файлы карты (только они)
- src/voice/extract/mod.rs, dates.rs, llm.rs
- src/voice/mod.rs — только строка pub mod extract;
- src/config.rs, .env.example, deploy/compose.yaml — только ключи EXTRACT_*
- tests/extraction_golden.rs
- docs/tasks/P4-T4.md

## Фиксированный интерфейс (зовёт P4-T5)
pub struct ExtractedTask { pub title: String, pub due_at: Option<DateTime<Utc>>,
    pub remind_offset_min: Option<i32>, pub priority: i32,
    pub tags: Vec<String>, pub confidence: f32 }
pub struct Extraction { pub task: ExtractedTask, pub needs_review: bool, pub source: &'static str }
pub const CONFIDENCE_THRESHOLD: f32 = 0.8;
pub const MAX_TITLE_CHARS: usize = 512;
pub fn from_transcript(text: &str) -> Extraction   // fallback: обрезка по char до 512,
    // needs_review=true, confidence=0.0, source="fallback"; пустой текст — без паники

DateParser { now: DateTime<Utc>, tz_offset_minutes: i32 }
  parse_due(&self, phrase) -> Option<DateTime<Utc>>
  parse_remind_offset(&self, phrase) -> Option<i32>

## Шаги (коммит + push -u origin HEAD после каждого)
[ ] 1. Типы и деградация — commit "P4-T4: типы извлечения и деградация"
[ ] 2. Golden-корпус tests/extraction_golden.rs (красные) — commit "P4-T4: golden-корпус и испытания дат"
[ ] 3. Парсер дат dates.rs (зелёные) — commit "P4-T4: парсер дат"
[ ] 4. LLM llm.rs + конфиг EXTRACT_* + httpmock-тесты — commit "P4-T4: LLM-извлечение и конфиг"
[ ] 5. Гейты + отчёт — commit + push

## Правила прогона
- CARGO_TARGET_DIR=/home/dev/projects/planner/target
- Бюджет 90 минут. 2/3 прошло, гейты красные — честный отчёт.
- Ошибка не поддалась 2 правкам — стоп, блок needs_input с ошибкой дословно.
- now=2026-10-11T09:00:00Z, tz=+180 (MSK). Утро=09:00, день=13:00, вечер=18:00 (местное).
- «в ЧЧ:ММ» без даты → сегодня; если момент прошёл — завтра.
- «на следующей неделе» — решение: НЕ поддерживаю → due_at=None (зафиксировать в отчёте).
  (либо ближайший понедельник — фиксация решения здесь: НЕ поддерживаю.)
- LLM не переопределяет явную дату из парсера. Лимит 8 КБ на текст запроса.
- Валидация LLM-результата — правилами domain.rs (title 3..512, priority 0..3).

## Границы
НЕ трогать: src/tasks/* (читать только), src/jobs/*, src/bot/*, src/storage/*,
src/http/*, миграции, tests/* других карт. Новых крейтов нет (httpmock уже есть).
Таймзоны в БД нет — отметить в отчёте как незакрытое.

## Лог
- старт: прочитал спецификацию docs/plans/P4-T4.md.
