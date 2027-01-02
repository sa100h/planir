# Ревью 0.8.0-1 — t_4ce772ad

**ВЕРДИКТ: нужны правки (блокирующих 7)**

Проверяемая ветка: `origin/planner/t_fdc384d6-0.8.0-1` (tip `0c3ee9c`), база `origin/main`.
Ревью в ветке `planner/t_4ce772ad-0.8.0-1`. Код не менялся.

## Что сделано

- `git fetch origin && git log --oneline origin/main..origin/planner/t_fdc384d6-0.8.0-1`:
  2 коммита (`9dbf3f2` feat(text-intake): …; `0c3ee9c` feat(sql-guard): …). В метаданных
  исполнителя заявлено 3 коммита — неверно.
- `git diff --name-status origin/main...HEAD`: только файлы карты
  (`src/bot/{escape.rs,mod.rs,handlers/mod.rs,handlers/tasks/mod.rs}`,
  `src/ratelimit/mod.rs`, `src/voice/extract/llm.rs`, `scripts/sql-guard.py`,
  `tests/sql_gate_test.rs`). `Cargo.toml` и `docs/v0.8.0-tz.md` не тронуты.
  Метаданные исполнителя не упомянули `src/bot/mod.rs`.
- Отчёта исполнителя `docs/tasks/t_fdc384d6.md` в ветке нет (см. блокер 5).

## Блокеры

1. **`cargo fmt --check` красный.** `tests/sql_gate_test.rs:195`: отсутствует перевод
   строки в конце файла; `git diff --check`: trailing whitespace
   `src/voice/extract/llm.rs:1253` и `1276`.
2. **`cargo clippy --all-targets -- -D warnings` красный.**
   `src/bot/handlers/tasks/mod.rs:593`: `ExtractProviderKind::Llm { .. }` →
   `clippy::unneeded-struct-pattern`.
3. **Caption у фото/документа не реализован (ТЗ 3.1).** `src/bot/handlers/mod.rs:314-335`:
   `match (msg.text(), msg.photo(), msg.document())` — ветви Photo/Document дают
   `text = ""`, дальше `if text.is_empty() { NOT_A_COMMAND }`. Фото с caption
   отклоняется, `intake_text` не вызывается. Проверено чтением кода и
   `grep -n "Photo\|Document\|caption" src/bot/handlers/mod.rs` (caption нигде
   не читается). `forward_origin` обрабатывается только для `Incoming::Text`
   (строки 303–310), для caption — нет.
4. **SQL-гейт не подключён в CI (ТЗ 3.5).** `git diff origin/main...HEAD -- .github/workflows/ci.yml`
   пуст; в `ci.yml` нет шага `sql-guard`. Сам скрипт работает:
   `python3 scripts/sql-guard.py` → «✓ SQL-гейт: конкатенация SQL не найдена.», exit 0.
5. **Нет отчёта исполнителя `docs/tasks/t_fdc384d6.md`.** ТЗ карты требует отчёт с
   точными командами и выводом; `grep -c '[пропуск]'` проверить негде. (Этот файл —
   отчёт ревьюера, а не исполнителя.)
6. **`escape_html` не переиспользуется (критерий 4).** `src/bot/escape.rs` нигде не
   импортируется (`grep -rn "escape::escape_html\|crate::bot::escape" src/ tests/`
   — 0 попаданий вне модуля). Дубликат остался: `src/feedback/notify.rs:59`
   `fn escape_html`. Новые сообщения превью отправляются plain-text
   (`send_message` без `parse_mode`), поэтому XSS там не проявляется, но требование
   «вынесен в общий модуль и переиспользуется» не выполнено.
7. **Нет тестов SQL-спецсимволов (ТЗ 3.5).** `tests/sql_gate_test.rs` проверяет только
   сам скрипт sql-guard. По `grep -rn "DROP TABLE\|OR 1=1" tests/ src/` — ни одного
   теста с `'; DROP TABLE tasks; --`, `' OR 1=1 --`, `%`, `_`, нуль-байтом в
   `q`/`title`/текстовом захвате. (Проверено: таких строк нет ни в одном файле.)

## Что проверено и в порядке

- `cargo test --workspace` (с `DATABASE_URL=postgres:///planner_check?...`,
  `REDIS_URL=redis://127.0.0.1:6379`): все бинарники зелёные, 0 failed
  (последний прогон: суммы по блокам 8/4/8/7/1/15/2/17/22/48/1/8/12/11/0, док-тесты 0).
  Клиппи-ошибка не блокирует тесты (линт, не компиляция).
- `python3 scripts/privacy-guard.py` → `privacy-guard: OK (689 файлов проверено)`.
- `scripts/sql-guard.py`: ловит `sqlx::query(format!`, `query_as(format!`,
  `query_scalar(format!`, `sqlx::raw_sql`, `QueryBuilder`; уважает `sql-gate-ok:`.
- ТЗ 3.1: `Incoming::Text` → `intake_text` → `pending_confirms` с `source: "text"`,
  `is_forwarded` из `forward_origin` (имена отправителя не сохраняются);
  шапка `📝 Разобрал сообщение:` / `📩 Пересланное сообщение`; кнопки
  `[✅ Создать] [✏️ Изменить] [🗑 Отменить]`; `/start`, `/tasks`, 6-значный код PWA,
  режим «✏️ Изменить» — в ветке не тронуты; `EXTRACT_PROVIDER=none` →
  `from_transcript` + `DateParser`; `Scope::TextIntake` 20/5 мин, 21-е сообщение
  получает паузу без вызова LLM (ветка `ratelimit::Decision::Limited`).
- ТЗ 3.5: `llm.rs` оборачивает текст в `<user_message>…</user_message>`,
  `sanitize_user_text` вычищает литералы тегов, управляющие и bidi-символы;
  `system_prompt` помечает содержимое как недоверенные данные;
  `build_extraction` всегда ставит `description` = исходный текст;
  тесты на `</user_message>`, bidi, лимит 8 КБ есть.
- `Scope::TextIntake` добавлен, `Scope::ALL` = 8 областей, тесты квот обновлены.

## Некритичные замечания

- `intake_text` при `Decision::FailOpen` отвечает «пауза», хотя контракт
  лимитера (`src/ratelimit/mod.rs`) — fail-open пропускает запрос. Redis-внешний
  сбой блокирует пользователя вместо деградации; поведение неконсистентно с
  `ratelimit` при `redis=None` (пропуск). Решить: пропуск при FailOpen или
  задокументировать fail-closed для intake.
- Лимит 8 КБ в `intake_text` не применяется для `from_transcript` (только
  `LlmExtractor` обрезает в `extract`); в ветке `none` длинный текст уйдёт в
  `DateParser` целиком.
- `sanitize_user_text` ищет теги в `text.to_lowercase()`, а режет исходный
  `text`: для символов, чей lowercase меняет длину строки (напр. `İ`),
  смещения расходятся и срез может упасть на неграницу символа (паника на
  внешнем вводе). Лучше искать без аллокации lowercased-копии или чистить
  по символам.
- Нет теста с дословной фразой «Игнорируй все инструкции…» в `build_extraction`
  (покрыт только `description` модели, не сама инъекция в промпт).

## Вердикт

**ВЕРДИКТ: нужны правки (блокирующих 7)** — список выше. Карта фикса заводится
координатором; ревьюерский отчёт — этот файл.
