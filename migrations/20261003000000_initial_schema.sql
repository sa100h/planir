-- P0-T3 · initial schema.
-- Источник требований: docs/telegram-planner-tz.md §5 (модель данных).
-- Все идентификаторы в DDL зафиксированы в ТЗ; никакой сборки запросов строкой.

CREATE EXTENSION IF NOT EXISTS "pgcrypto";

-- users: один пользователь (единый tg_user_id), согласие на обработку ПДн.
CREATE TABLE users (
  id                  UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  tg_user_id          BIGINT UNIQUE NOT NULL,
  first_name          TEXT,            -- PII, только с согласия
  consent_at          TIMESTAMPTZ NOT NULL,
  reminder_offset_min INT NOT NULL DEFAULT 60,
  notify_enabled      BOOLEAN NOT NULL DEFAULT TRUE,
  created_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at          TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- tasks: backlog задач одного пользователя.
CREATE TABLE tasks (
  id              UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  user_id         UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  title           TEXT NOT NULL CHECK (char_length(title) BETWEEN 3 AND 512),
  description     TEXT,                -- ≤10000 checked на приложении
  due_at          TIMESTAMPTZ,
  remind_at       TIMESTAMPTZ,
  status          TEXT NOT NULL DEFAULT 'backlog'
                  CHECK (status IN ('backlog','todo','doing','done','canceled')),
  priority        INT NOT NULL DEFAULT 1 CHECK (priority IN (0,1,2,3)),
  tags            TEXT[] NOT NULL DEFAULT '{}',
  created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX tasks_user_status_due ON tasks (user_id, status, due_at);
CREATE INDEX tasks_user_status_prior ON tasks (user_id, status, priority);

-- calendar_connections: однонаправленная синхронизация task → event.
CREATE TABLE calendar_connections (
  id            UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  user_id       UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  provider      TEXT NOT NULL CHECK (provider IN ('google','caldav')),
  config        JSONB NOT NULL,        -- зашифрованные секреты: envelope AES-256-GCM
  folder        TEXT NOT NULL,         -- google: email; caldav: path
  active        BOOLEAN NOT NULL DEFAULT TRUE,
  last_sync_at  TIMESTAMPTZ,
  created_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- calendar_events: привязка календарного события к задаче по UID провайдера.
CREATE TABLE calendar_events (
  id                 UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  connection_id      UUID NOT NULL REFERENCES calendar_connections(id) ON DELETE CASCADE,
  remote_uid         TEXT NOT NULL,     -- UID/organizer-id провайдера
  e_tag              TEXT,
  task_id            UUID REFERENCES tasks(id) ON DELETE CASCADE,
  ical_utcstart      TIMESTAMPTZ,
  ical_utcend        TIMESTAMPTZ,
  UNIQUE (connection_id, remote_uid)
);
CREATE INDEX ce_task ON calendar_events (task_id);

-- jobs: фоновая очередь (voice, calendar, reminder, data).
CREATE TABLE jobs (
  id             BIGSERIAL PRIMARY KEY,
  kind           TEXT NOT NULL,        -- voice.process, calendar.connect, calendar.sync, reminder.send
  payload        JSONB NOT NULL,
  uidemp         TEXT GENERATED ALWAYS AS (payload->>'job_id') STORED,
  scheduled_at   TIMESTAMPTZ NOT NULL,
  CONSTRAINT jobs_unique_uid UNIQUE (kind, uidemp),
  status         TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending','running','done','failed')),
  attempts       INT NOT NULL DEFAULT 0,
  max_attempts   INT NOT NULL DEFAULT 3,
  lease_until    TIMESTAMPTZ,
  last_error     TEXT,
  created_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX jobs_poll ON jobs (status, scheduled_at);

-- pending_confirms: голосовые задачи на подтверждение (срок 30 мин).
CREATE TABLE pending_confirms (
  id             UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  user_id        UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  tg_user_id     BIGINT NOT NULL,
  chat_type      TEXT NOT NULL CHECK (chat_type IN ('private','miniapp')),
  payload        JSONB NOT NULL,        -- {transcript, title, due_at, remind_at, priority, tags, confidence}
  expires_at     TIMESTAMPTZ NOT NULL   -- +30 мин
);

-- audit_log: аудит административных действий (152-ФЗ).
CREATE TABLE audit_log (
  id           BIGSERIAL PRIMARY KEY,
  user_id      BIGINT,
  action       TEXT NOT NULL,
  entity       TEXT NOT NULL,
  entity_id    UUID,
  source_ip    INET,
  created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
