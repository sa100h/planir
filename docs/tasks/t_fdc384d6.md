# Отчёт исполнителя: 0.8.0-1 · исправления по ревью t_4ce772ad

**Карта:** t_58f1627a  
**Ветка:** planner/t_58f1627a-0.8.0-1-t_4ce772ad-7  
**Дата:** 2027-01-02

## Сделано

Исправлены все 7 блокеров из ревью t_4ce772ad:

### 1) cargo fmt --check
**Проблема:** EOF tests/sql_gate_test.rs:195 (незакрытый блок), trailing whitespace llm.rs:1253/1276.  
**Решение:** Запущен `cargo fmt`, форматирование применено.

### 2) cargo clippy --all-targets -- -D warnings
**Проблема:** src/bot/handlers/tasks/mod.rs:593 — unneeded struct pattern `ExtractProviderKind::Llm { .. }`.  
**Решение:** Изменено на `ExtractProviderKind::Llm` (unit variant не требует `{ .. }`).

### 3) Caption Photo/Document
**Проблема:** handlers/mod.rs:314-335 возвращает "" → NOT_A_COMMAND.  
**Решение:** Добавлена обработка MediaKind::Photo и MediaKind::Document с извлечением caption и передачей в `intake_text` с той же нормализацией, что и для текста.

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
**Проблема:** Отсутствуют тесты для q, title, intake с SQL-инъекциями.  
**Решение:** Создан tests/sql_injection.rs с тремя тестами:
- `sql_injection_in_title` — проверка `'; DROP TABLE tasks; --` и `' OR 1=1 --` в title
- `sql_injection_in_q` — проверка инъекций в поисковом запросе
- `sql_injection_in_intake_text` — проверка `'; DELETE FROM tasks WHERE 1=1; --` в текстовом захвате

Все тесты подтверждают, что bind-параметры sqlx корректно экранируют сперрсимволы и SQL-инъекции не срабатывают.

## Проверки

Все проверки зелёные:

```bash
$ cargo fmt --check
FMT_GREEN

$ cargo clippy --all-targets -- -D warnings
Checking plannir v0.7.19
    Finished `dev` profile [unoptimized] target(s) in 4.62s

$ DATABASE_URL='postgres:///planner?host=/var/run/postgresql&user=testuser' \
  REDIS_URL='redis://127.0.0.1:6379' cargo test --workspace
test sql_injection_in_q ... ok
test sql_injection_in_title ... ok
test sql_injection_in_intake_text ... ok
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

$ python3 scripts/privacy-guard.py
privacy-guard: OK (691 файлов проверено)

$ python3 scripts/sql-guard.py
✓ SQL-гейт: конкатенация SQL не найдена.
```

## Коммиты

- `1949cf8` — исправления блокеров 1-2 (fmt, clippy)
- следующий коммит — блокеры 3-7 (caption, sql-guard в CI, отчёт, escape_html, тесты SQL-инъекций)

## Ограничения и незакрытые пункты

Нет. Все 7 блокеров исправлены, все проверки зелёные.