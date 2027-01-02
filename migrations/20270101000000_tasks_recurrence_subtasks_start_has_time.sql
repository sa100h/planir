-- 0.8.0-2 (§3.2 повтор, §3.3 подзадачи, §3.6 время начала).
--
-- Колонки повтора в `tasks`:
--   `recurrence_rule`       — правило строкой (allowlist проверяет домен,
--                             в БД только ограничение длины 64 символа);
--   `recurrence_mode`       — `on_due` (от срока) или `on_complete` (от закрытия);
--   `series_id`             — идентификатор серии; у первого экземпляра NULL,
--                             при порождении следующего присваивается обоим;
--   `recurrence_spawned_id` — id порождённого экземпляра; заполняется только
--                             у закрытой задачи и гарантирует идемпотентность
--                             (повторное закрытие дубль не создаёт);
--   `start_has_time`        — время в `start_at` значимо (§3.6).
-- CHECK `tasks_start_has_time_needs_start`: флаг времени без самой даты не пишется.
--
-- `task_subtasks` — подзадачи (§3.3). Заголовок — строка, до 256 символов;
-- `position` — порядок сортировки; удаление задачи каскадом уносит подзадачи.
-- Индекс `(task_id, position, created_at)` покрывает выборку списка подзадач.

ALTER TABLE tasks
  ADD COLUMN recurrence_rule TEXT NULL
    CHECK (recurrence_rule IS NULL OR char_length(recurrence_rule) <= 64),
  ADD COLUMN recurrence_mode TEXT NOT NULL DEFAULT 'on_due'
    CHECK (recurrence_mode IN ('on_due','on_complete')),
  ADD COLUMN series_id UUID NULL,
  ADD COLUMN recurrence_spawned_id UUID NULL
    REFERENCES tasks(id) ON DELETE SET NULL,
  ADD COLUMN start_has_time BOOLEAN NOT NULL DEFAULT FALSE;

ALTER TABLE tasks
  ADD CONSTRAINT tasks_start_has_time_needs_start
  CHECK (NOT start_has_time OR start_at IS NOT NULL);

CREATE TABLE IF NOT EXISTS task_subtasks (
  id         UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  task_id    UUID NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  user_id    UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  title      TEXT NOT NULL CHECK (char_length(btrim(title)) BETWEEN 1 AND 256),
  is_done    BOOLEAN NOT NULL DEFAULT FALSE,
  position   INT NOT NULL DEFAULT 0,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS task_subtasks_task_pos ON task_subtasks (task_id, position, created_at);