# Отчёт: 0.8.0-2 · Повторяющиеся задачи, подзадачи и время начала (backend)

**Карта:** t_ef3e4aee
**Ветка:** planner/t_ef3e4aee-0.8.0-2-backend
**Исполнитель:** ornith-agent
**Дата:** 2027-01-02

## Что сделано

### 1. Миграция
- `migrations/20270101000000_tasks_recurrence_subtasks_start_has_time.sql` — 5 новых колонок в `tasks` (`recurrence_rule`, `recurrence_mode`, `series_id`, `recurrence_spawned_id`, `start_has_time`), CHECK-ограничения, таблица `task_subtasks` с индексом.

### 2. Домен (`src/tasks/domain.rs`)
- `RecurrenceRule` — allowlist-парсер: `daily`, `weekdays`, `weekly`, `weekly:MO,WE,FR`, `monthly:<1..=31>`, `monthly:last`, `yearly`, `every:<N>:days`, `every:<N>:weeks` (N 1..=365).
- `RecurrenceMode` — enum `on_due`|`on_complete` с `Default`, `Display`, `FromStr`.
- `Weekday` — ISO-дни недели (MO..SU).
- `next_occurrence(rule, base, now, tz_offset_minutes, due_has_time)` — следующая дата с учётом TZ, прижим к последнему дню месяца, `on_complete` от `now()` с сохранением времени суток.
- `advance_once` — продвижение на один шаг.
- Поля в `Task`, `NewTask`, `TaskPatch`, `TaskClear`: `recurrence_rule`, `recurrence_mode`, `series_id`, `recurrence_spawned_id`, `start_has_time`, `subtask_counts`.
- Валидация: `start_has_time=true` без `start_at` → 422; снятие `start_at` сбрасывает флаг.
- `Subtask`, `NewSubtask` — структуры подзадач.
- Константы: `RECURRENCE_RULE_MAX_LEN=64`, `SUBTASKS_MAX_COUNT=30`, `SUBTASK_TITLE_MAX_LEN=256`.

### 3. Репозиторий (`src/tasks/repo.rs`)
- Все SELECT/INSERT/UPDATE/RETURNING расширены новыми колонками.
- `spawn_recurrence` — порождение следующего экземпляра серии при переводе в Done: копия title/desc/priority/priorities/tags/recurrence_rule/recurrence_mode/series_id, сдвиг start_at на ту же разницу, remind_at пересчитан, подзадачи скопированы с `is_done=false`, запись `recurrence_spawned_id`.
- Идемпотентность: повторный `done→todo→done` дубль не создаёт (`recurrence_spawned_id IS NOT NULL`).
- Порождённому экземпляру ставится синхронизация календаря (`enqueue_sync`).
- CRUD подзадач: `list_subtasks`, `create_subtask`, `get_subtask`, `update_subtask`, `delete_subtask`, `reorder_subtasks` — все с изоляцией по `user_id`, лимит 30 → 422.
- `subtask_counts(pool, user_id, task_ids)` — один запрос `GROUP BY`, без N+1.

### 4. HTTP API
- `CreateTaskRequest`: `recurrenceRule`, `recurrenceMode`, `startHasTime`.
- `UpdateTaskRequest`: tri-state `recurrenceRule` (null снимает повтор), `recurrenceMode`, `startHasTime`.
- Ответы задач: `subtaskCounts: {done, total}` всегда (через `task_json` helper).
- Маршруты подзадач:
  - `GET /api/v1/tasks/{id}/subtasks` — список (сортировка position, created_at);
  - `POST /api/v1/tasks/{id}/subtasks` — создание (201);
  - `PATCH /api/v1/tasks/{id}/subtasks/{sub_id}` — обновление (200);
  - `DELETE /api/v1/tasks/{id}/subtasks/{sub_id}` — удаление (204).
- Все маршруты под `AuthUser`, изоляция по `user_id`, чужой ресурс → 404.

### 5. Голосовой захват (`src/voice/confirm/apply.rs`)
- `NewTask` инициализатор расширен новыми полями с дефолтами.

## Проверки

```
cargo fmt --check          → OK
cargo clippy --all-targets -- -D warnings → OK (0 errors)
cargo test --workspace --lib → 305 passed; 0 failed
cargo test --workspace (integration) → 12 passed, 1 FAILED (pre-existing: status_button_changes_the_task)
python3 scripts/privacy-guard.py → OK (694 файлов)
python3 scripts/sql-guard.py → OK (конкатенация SQL не найдена)
```

### Примечание к падающему тесту
`status_button_changes_the_task` (tests/bot_commands.rs) — падает до и после изменений карты (проверено на base-коммите 15c6c94). Тест зависит от состояния БД `planner_check` и, вероятно, требует чистого стенда. Все остальные интеграционные тесты зелёные.

## Коммиты
- `37fbee3` — migration
- `c478292` — recurrence domain + repo spawn on Done
- `3163c99` — subtask CRUD routes + subtaskCounts
- `3717a2c` — clippy + test literals
- `e80506c` — enqueue calendar sync for spawned recurrence tasks

## Ограничения и незакрытые пункты
- Бот-слой: инлайн-кнопка смены статуса использует `repo::set_status` → `update()` → `update_with_clear()`, где уже встроено порождение повтора. Отдельной доработки не требуется.
- Карту 0.8.0-3 (календарная подсистема) не трогал.
- Версию и теги не трогал.
