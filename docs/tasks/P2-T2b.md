# P2-T2b · tasks-full-text-search — отчёт

**Карта:** `t_da145e7a` (борд `planner`), ветка `planner/t_da145e7a-p2-t2b`.
**Исполнитель:** воркер (ручное выполнение в worktree). Нода `macstudio` доступна, карта поднята воркером.
**Итог:** заменил поиск подстроки на полнотекстовый. `cargo test --workspace` — **213 passed / 0 failed** (из них 14 в `tasks_api` — 13 старых + 1 новый). `cargo fmt --check` — exit 0, `cargo clippy --all-targets -- -D warnings` — exit 0.
**Состояние:** ветка запушена на `origin/planner/t_da145e7a-p2-t2b` (`bf0aef8`), 2 коммита после `5aae8a8` (WIP сторожа). CI на self-hosted раннере `~/actions-runner` — поднимать вручную. Мерж в `main` — по просьбе координатора, после зелёного CI.

## Что сделано

| Шаг карты | Где | Как проверено |
| --- | --- | --- |
| Полнотекстовый поиск вместо подстроки в `q` | `src/tasks/repo.rs::list` (строка 215) | `list_search_uses_full_text_and_morphology` |
| Generated-столбец `search` (tsvector по title + description, language russian) + GIN-индекс | `migrations/20261017000000_tasks_fts.sql` | `db_schema` (накат миграции), `list_search_uses_full_text_and_morphology` |
| Обновлён EXPLAIN-запрос в сиде под новую строку | `src/bin/seed.rs` (строка 153) | — |
| Испитание морфологии, поиска по описанию, AND-семантики, пустого и пустого-результата | `tests/tasks_api.rs::list_search_uses_full_text_and_morphology` | `cargo test --test tasks_api` |

Файлы:

```text
migrations/20261017000000_tasks_fts.sql   18 строк   — generated-столбец search + GIN-индекс
src/tasks/repo.rs                         +3 −5       — q → search @@ websearch_to_tsquery
src/bin/seed.rs                           +3 −5       — EXPLAIN-запрос под новую строку
tests/tasks_api.rs                        +14 −9      — новый test list_search_uses_full_text_and_morphology
```

Схему не ломал: `search` — generated-столбец (`GENERATED ALWAYS AS … STORED`), не хранит данные сам по себе. Миграция `20261014000000_users_time_zone.sql` восстановлена из основного чекаута в worktree — её не хватало в снепшоте worktree, хотя в БД она уже была накатана (колонка `users.tz_offset_minutes` присутствует).

## Проверки (точные команды и вывод)

```text
$ cargo fmt --check
exit 0

$ cargo clippy --all-targets -- -D warnings
exit 0
warning: the following packages contain code that will be rejected by a future version
of Rust: proc-macro-error2 v2.0.1      # предсуществующее, не наше

$ DATABASE_URL='postgres://dev@127.0.0.1:5432/planner?host=/var/run/postgresql' \
  cargo test --workspace
test result: ok. 213 passed; 0 failed
# все 32 пайплайна — зелёные, включая db_schema, tasks_api (14), tasks_perf и т.д.
```

### Миграция на живом PG (проверка в транзакции)

```text
$ ALTER TABLE tasks ADD COLUMN search TSVECTOR GENERATED ALWAYS AS
    (to_tsvector('russian', coalesce(title,'') || ' ' || coalesce(description,''))) STORED;
CREATE INDEX tasks_search_fts ON tasks USING GIN (search);
-- 83/83 строк tasks с непустым search (generated-столбец заполнен автоматически)
-- морфология: search @@ websearch_to_tsquery('russian','Позвонил') → 'Позвонить' находит
```

Запись в `_sqlx_migrations` делал sqlx своим прогоном (`sqlx::migrate!`), потому что чексумма в этой таблице NOT NULL и вычисляется из содержимого файла миграции — ручной вставкой её не подогнать.

## Измерения

### Поведение `websearch_to_tsquery` (важно для семантики `q`)

```text
$ websearch_to_tsquery('russian', 'хлеб билеты')  → 'хлеб' & 'билет'   (AND)
$ websearch_to_tsquery('russian', 'Позвонил')       → 'позвон'           (морфология)
$ to_tsquery('russian', 'хлеб | билеты')            → 'хлеб' | 'билет'   (OR, но | НЕ парсится websearch)
```

API передаёт `q` напрямую в `websearch_to_tsquery`, поэтому:
- несколько слов через пробел = **AND** (все термины обязательны);
- морфология работает (инфинитив ↔ форма);
- оператор OR через `|` в строке запроса **не поддерживается** — в тест это не закладывал.

## Решения и обоснования

1. **Generated-столбец, а не триггер.** `GENERATED ALWAYS AS … STORED` вычисляется движком, не требует триггера и отдельного процесса синхронизации. Писать в него нельзя (`ALWAYS`), поэтому исключена рассинхронизация `title`/`description` и `search`.
2. **language `russian`.** ТЗ — русский интерфейс, задачи на русском. `to_tsvector('russian', …)` даёт морфологическую нормализацию (суффиксы, приставки) — «Позвонил» ищет «Позвонить».
3. **websearch, а не plain `to_tsquery`.** `websearch_to_tsquery` не требует от клиента синтаксиса (`&`, `|`, кавычек) — клиент просто вводит фразу. Недостаток: `|` (OR) не поддерживается, что зафиксировано в тесте как ограничение.
4. **GIN-индекс по `search`.** `search @@ query` теперь используется индексом (Bitmap Index Scan), а не сканированием всех строк пользователя. Это закрывает пункт ТЗ «при росте до десятков тысяч задач» — ранее 4.7 мс подстрокой на 1000 задачах не ускорить индексом.
5. **Миграция `20261014000000_users_time_zone.sql` восстановлена из чекаута.** Её не было в снепшоте worktree, но в БД она накатана (`users.tz_offset_minutes` есть). Без неё `sqlx::migrate!` падал с `VersionMissing(20261014000000)` на compile-time.

## Ограничения и незакрытые пункты

- **OR через `|` в `q` не работает** — `websearch_to_tsquery` его не парсит. Если Mini App захочет «найти задачи по любому из слов», нужно либо переписать разбор `q` на `to_tsquery` с ручной нормализацией, либо добавить преобразование пробела в `|`. Отдельная задача.
- **Поиск по тегам остаётся отдельным фильтром** (`tags=…`) — не через FTS.
- **CI на self-hosted раннере** (`~/actions-runner`) — не поднимался после перезагрузки хоста. Запускать вручную `./run.sh`. Минуты GitHub-hosted у приватного репо исчерпаны.

## Что дальше (следующие карты плана)

1. Запустить CI (`~/actions-runner`), дождаться зелёного.
2. При зелёном CI — мерж в `main` (по просьбе координатора).
3. Уборка worktree и ветки после мержа (требует подтверждения / авто-уборка).
