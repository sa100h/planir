# R1 · Backend: поле `start_at` в задачах

**Ветка:** `task/R1-start-at` (из `origin/main` — `origin/redesign` не существует в репозитории; см. ниже).
**Дата:** 2026-12-09

## Что сделано

1. **Миграция** `migrations/20261209000000_tasks_start_at.sql`:
   `ALTER TABLE tasks ADD COLUMN start_at TIMESTAMPTZ NULL;` — применяется автоматически
   sqlx (`sqlx::migrate!("./migrations")`), отдельной регистрации не требует.
2. **Домен** (`src/tasks/domain.rs`): `Task::start_at`, `NewTask::start_at`, `TaskPatch::start_at`
   (`pub start_at: Option<DateTime<Utc>>`). `TaskClear::start_at` — снятие старта через `null`.
   Валидация `check_start_at`: `start_at <= due_at` (если оба заполнены), ошибка → `DomainError::Invalid` (422);
   экспортирована для проверки эффекта частичного обновления в репозитории.
3. **Репозиторий** (`src/tasks/repo.rs`): `SELECT`/`INSERT`/`UPDATE`/`RETURNING` и `task_from_row`
   учтут `start_at` (микросекундная обрезка `to_db`, как у `due_at`). Обновление: старт снимается
   флагом `clear.start_at` (`CASE WHEN $14 THEN NULL ELSE COALESCE($10, start_at) END`); эффективные
   значения (патч поверх строки) проверяются на `start_at <= due_at` в репозитории.
4. **API** (`src/http/dto/task.rs`): `CreateTaskRequest.start_at` (`startAt`, snake→camel) и
   `UpdateTaskRequest.start_at` (tri-state `absent_or_null`: не передано ↔ не трогаем, `null` ↔ снимаем,
   значение ↔ записываем — как `description`/`dueAt`). Роуты ничего не меняли; `null`-снятие
   `description`/`dueAt`/`startAt` теперь соответствует документированному поведению.
5. **Тесты** (`tests/tasks_api.rs`): `create_with_start_at_roundtrips_and_validates`
   (создание со стартом и сроком; старт без срока; 422 при `startAt > dueAt`),
   `update_start_at_and_reject_start_after_due` (частичное обновление старта; 422 при старте позже
   срока, обновляющегося не явно; старт == срок разрешён).
6. **Тесты** (`src/http/dto/task.rs`): `update_distinguishes_absent_and_null` расширена до `startAt`.

## Проверка

```text
$ cargo fmt --check
(без вывода, exit 0)

$ CARGO_TARGET_DIR=/home/dev/projects/planner/target cargo clippy --all-targets -j2 -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 1.92s
    (только предупреждение future-incompat про proc-macro-error2, из внешних зависимостей)

$ CARGO_TARGET_DIR=/home/dev/projects/planner/target env -u TELEGRAM_BOT_TOKEN \
    DATABASE_URL='postgres:///planner_check?host=/var/run/postgresql&user=planner' \
    REDIS_URL='redis://127.0.0.1:6379' cargo test --workspace
test result: ok. 222 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.10s
(… все юнит- и интеграционные тесты; 23/23 в tasks_api включая 2 новых; 0 ignored, 0 skip)
```

Итог: все тесты зелёные, `[пропуск]` = 0.

## Ограничения и незакрытые пункты

- **База слияния** — `origin/main`, а не `origin/redesign`: указанная в карте ветка `origin/redesign`
  отсутствует в удалённом репозитории (проверено `git branch -r`, `git branch -a | grep -i redesign`,
  `git log --all --grep='redesign'`). Следствие: карточка должна быть слита в `redesign` после её
  создания координатором. Не пушится в `main` и `redesign` напрямую (см. указания владельца).
- **Старт снимается через `startAt: null`** — проверено в
  `update_start_at_and_reject_start_after_due` (вместе с тестом `null`-снятия и старт == срок).
  При этом навеяно правкой: `TaskClear::is_empty()` не учитывал `start_at` — без этой правки
  тело `{"startAt": null}` считалось пустым no-op и снятие не применялось. Тест поймал ошибку.
- `planner_check` сейчас содержит применённую миграцию 20261209000000_tasks_start_at.sql (
  тесты прогонялись против живой БД).
