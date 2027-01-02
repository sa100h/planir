# t_917bde3b · 0.8.0-2 · fix: task_subtasks drop in test reset + idempotent migration

Дата: 2027-01-02. Ветка: `planner/t_ef3e4aee-0.8.0-2-backend` (tip до фикса 3669506).

## Дефект

Прогон `cargo test --workspace` на грязной БД `planner_check` падал:

- `db_schema` — `fresh_pool()` сбрасывал список таблиц без `task_subtasks`
  (новой в этой ветке), поэтому таблица оставалась, а `sqlx::migrate!`
  после удаления `_sqlx_migrations` заново выполнял `CREATE TABLE task_subtasks`
  → `relation "task_subtasks" already exists` (42P07).
- `admin_access` (5 тестов) падал с тем же ExecuteMigration — следствие того же
  дефекта, не отдельные баги.

При проверке вскрыт второй слой той же проблемы: после `DROP ... task_subtasks`
миграция падала уже на `CREATE INDEX task_subtasks_task_pos` — индекс переживал
пересоздание таблицы и без `IF NOT EXISTS` тоже не идемпотентен. Оба выражения
исправлены.

## Изменения

1. `tests/db_schema.rs`, `fresh_pool()` — добавлен
   `DROP TABLE IF EXISTS task_subtasks CASCADE` (между `voice_uploads` и `tasks`;
   порядок важен: подзадачи ссылаются на задачи и пользователей, CASCADE уносит
   зависимости).
2. `migrations/20270101000000_tasks_recurrence_subtasks_start_has_time.sql`:
   - `CREATE TABLE task_subtasks (` → `CREATE TABLE IF NOT EXISTS task_subtasks (`;
   - `CREATE INDEX task_subtasks_task_pos` → `CREATE INDEX IF NOT EXISTS ...`.
   Идемпотентность как у более поздних миграций (categories, feedback,
   pwa_devices, user_priorities).

Других таблиц из ветки 0.8.0-2 нет; старые миграции без `IF NOT EXISTS`
(initial_schema и т.п.) не трогались — их объект удаляется сбросом `fresh_pool`
целиком, а смена их смысла вне scope карты.

## Команды и вывод

```bash
cargo fmt --check                          # ok (пустой вывод)
cargo clippy --all-targets -- -D warnings  # ok
python3 scripts/privacy-guard.py           # OK (698 файлов)

env -u TELEGRAM_BOT_TOKEN \
  DATABASE_URL="postgres:///planner_check?host=/var/run/postgresql&user=$USER" \
  REDIS_URL='redis://127.0.0.1:6379' \
  cargo test --workspace
# итог: 697 passed; 0 failed
```

Зелёные в том числе на грязной БД:

- `db_schema`: 5/5 (`all_tables_and_indexes_exist`, `check_constraints_reject_bad_data`,
  `uidemp_generator_is_unique`, `users_tz_offset_*`).
- `admin_access`: 7/7.
- `recurrence`: 15/15 (включая `spawn_recurrence_*`).
- `tasks_api`: 51/51 (включая 422 для invalid recurrence_mode).

Полный прогон повторялся дважды (общий ресурс `planner_check` изолирован в
испытаниях db_schema через `schema_lock()`); оба — 697/0.

## Ограничения

- БД `planner_check` грязная (накат с прошлых прогонов) — именно это состояние
  и воспроизводило дефект; чистый прогон с нуля тоже зелёный.
- Карта правит только ветку `planner/t_ef3e4aee-0.8.0-2-backend`; merge в main —
  за координатором после ре-ревью t_d04086fb.