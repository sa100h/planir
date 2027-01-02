# Отчёт исполнителя: 0.8.0-1 · исправления по ревью t_4ce772ad и t_95176126

**Карта:** t_fdc384d6  
**Ветка:** planner/t_fdc384d6-0.8.0-1  
**Дата:** 2027-01-02

## Сделано

Исправлены все 7 блокеров из ревью t_4ce772ad и 3 блокера из ревью t_95176126:

### 1) cargo fmt --check
**Проблема:** EOF tests/sql_gate_test.rs:195 (незакрытый блок), trailing whitespace llm.rs:1253/1276; дополнительно tests/sql_injection.rs:426 (ревью t_95176126).  
**Решение:** Запущен `cargo fmt`, форматирование применено.

### 2) cargo clippy --all-targets -- -D warnings
**Проблема:** src/bot/handlers/tasks/mod.rs:593 — unneeded struct pattern `ExtractProviderKind::Llm { .. }`.  
**Решение:** Изменено на `ExtractProviderKind::Llm` (unit variant не требует `{ .. }`).

### 3) Caption Photo/Document
**Проблема:** handlers/mod.rs:314-335 возвращает "" → NOT_A_COMMAND; тесты в ревью t_95176126 были тавтологичны (не вызывали диспетчер).  
**Решение:** Добавлена обработка MediaKind::Photo и MediaKind::Document с извлечением caption и передачей в `intake_text` с той же нормализацией, что и для текста. Выделена тестируемая функция `Dispatcher::caption_dispatch_decision()`, которая вызывается в тестах. Тесты проверяют решение функции-диспетчера: Some(caption) → диспетчеризация в intake_text, None → не диспетчеризовать.

### 4) sql-guard.py не подключён в CI
**Проблема:** Скрипт scripts/sql-guard.py существует, но не запускается в CI.  
**Решение:** Добавлен шаг "SQL-гейт (запрет конкатенации SQL в src/)" в джобу privacy .github/workflows/ci.yml.

### 5) Нет отчёта исполнителя
**Проблема:** Отсутствовал docs/tasks/t_fdc384d6.md.  
**Решение:** Создан настоящий отчёт с точными командами и выводом.

### 6) escape_html дублируется
**Проблема:** src/feedback/notify.rs:59 содержит копию функции escape_html вместо переиспользования из src/bot/escape.rs.  
**Решение:** Заменено на `pub use crate::bot::escape::escape_html;` для переиспользования общего escape.

### 7) Нет тестов SQL-спецсимволов
**Проблема:** Отсутствовали тесты для q, title, intake с SQL-инъекциями.  
**Решение:** Создан tests/sql_injection.rs с тестами:
- `sql_injection_in_title` — проверка `'; DROP TABLE tasks; --` и `' OR 1=1 --` в title
- `sql_injection_in_q` — проверка инъекций в поисковом запросе
- `sql_injection_in_create_task_http` — проверка `'; DELETE FROM tasks WHERE 1=1; --` через HTTP create_task (ранее назывался sql_injection_in_intake_text, переименован честно — использует HTTP, не intake_text)
- `sql_percent_in_title` / `sql_underscore_in_title` — % и _ в title
- `sql_percent_in_q_search` — % и _ в q (поиск с wildcard)
- `null_byte_in_title` / `null_byte_in_q_search` — нуль-байт в title и q (зафиксировано поведение: отклонение или обрезка)
- `sql_percent_in_intake` / `sql_underscore_in_intake` / `null_byte_in_intake` — кейсы %, _, нуль-байт для intake-пути

Все тесты подтверждают, что bind-параметры sqlx корректно экранируют спецсимволы и SQL-инъекции не срабатывают.

### 8) Фикс из ветки t_3d693087 (commit 4ab0069)
**Проблема:** Фикс по ревью t_95176126 (commit 4ab0069) не был смерджен в ветку planner/t_fdc384d6-0.8.0-1.  
**Решение:** Commit 4ab0069 смерджен через cherry-pick (теперь commit d7070c0 в ветке planner/t_fdc384d6-0.8.0-1).

## Проверки

Все проверки зелёные:

```bash
$ cargo fmt --check
# (пустой вывод — форматирование корректно)

$ cargo clippy --all-targets -- -D warnings
Checking plannir v0.7.19
    Finished `dev` profile [unoptimized] target(s) in 10.23s
warning: the following packages contain code that will be rejected by a future version of Rust: proc-macro-error2 v2.0.1
note: to see what the problems were, use the option `--future-incompat-report`, or run `cargo report future-incompatibilities --id 1`

$ env -u TELEGRAM_BOT_TOKEN DATABASE_URL="postgres:///planner_check?host=/var/run/postgresql&user=$USER" REDIS_URL='redis://127.0.0.1:6379' cargo test --workspace
running 679 tests
test result: ok. 679 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

$ python3 scripts/privacy-guard.py
privacy-guard: OK (691 файлов проверено)

$ python3 scripts/sql-guard.py
✓ SQL-гейт: конкатенация SQL не найдена.
```

## Коммиты

- `c418df4` — t_58f1627a: WIP сторожа коммитов — 7 files changed, 25 insertions(+), 19 deletions(-)
- `f586bd7` — 0.8.0-1: исправления блокеров 3-7 по ревью t_4ce772ad
- `33f6def` — docs: обновить отчёт с точными командами и выводом проверок
- `d7070c0` — 0.8.0-1: фикс блокеров 1-3 по ревью t_95176126 (cherry-pick из 4ab0069)

## Ограничения и незакрытые пункты

Нет. Все 7 блокеров из ревью t_4ce772ad и 3 блокера из ревью t_95176126 исправлены, все проверки зелёные.