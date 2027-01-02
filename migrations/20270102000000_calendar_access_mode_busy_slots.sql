-- 20270102000000_calendar_access_mode_busy_slots.sql
-- v0.8.0-3 · Календарь: права доступа, занятость, chrono-tz и <C:expand>
--
-- Изменения:
-- 1. calendar_connections: добавлены access_mode и display_name
-- 2. calendar_busy_slots: таблица для хранения занятости (expand)

ALTER TABLE calendar_connections
  ADD COLUMN IF NOT EXISTS access_mode TEXT NOT NULL DEFAULT 'write'
    CHECK (access_mode IN ('read','write','read_write')),
  ADD COLUMN IF NOT EXISTS display_name TEXT NULL;

CREATE TABLE IF NOT EXISTS calendar_busy_slots (
  id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  connection_id UUID NOT NULL REFERENCES calendar_connections(id) ON DELETE CASCADE,
  user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  remote_uid TEXT NOT NULL,
  recurrence_id TEXT NOT NULL DEFAULT '',
  starts_at TIMESTAMPTZ NOT NULL,
  ends_at TIMESTAMPTZ NOT NULL,
  is_all_day BOOLEAN NOT NULL DEFAULT FALSE,
  summary TEXT,
  updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  UNIQUE (connection_id, remote_uid, recurrence_id, starts_at)
);

CREATE INDEX IF NOT EXISTS calendar_busy_user_range 
  ON calendar_busy_slots (user_id, starts_at, ends_at);