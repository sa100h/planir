-- 0.5.0 · Таблица обратной связи (ТЗ docs/ops/feedback-tz.md §5).
--
-- Заявка из Mini App: тип (bug/ux/feature), экран, заголовок, описание, важность,
-- контекст (JSON), скриншот (опционально), статус заявки и отметки.
-- ON DELETE CASCADE от users: заявки уходят при удалении аккаунта
-- (DELETE /api/v1/me) вместе со скриншотами через механизм src/privacy.

CREATE TABLE IF NOT EXISTS feedback (
    id               uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id          uuid NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    kind             text NOT NULL CHECK (kind IN ('bug','ux','feature')),
    screen           text NOT NULL CHECK (length(screen) BETWEEN 1 AND 40),
    title            text NOT NULL CHECK (length(title) BETWEEN 3 AND 120),
    body             text NOT NULL CHECK (length(body) BETWEEN 20 AND 2000),
    importance       text NOT NULL DEFAULT 'sometimes'
                     CHECK (importance IN ('daily','sometimes','minor')),
    context          jsonb NOT NULL DEFAULT '{}'::jsonb,
    screenshot_key    text,
    screenshot_mime   text CHECK (screenshot_mime IN ('image/jpeg','image/png','image/webp')),
    status           text NOT NULL DEFAULT 'new'
                     CHECK (status IN ('new','triaged','planned','done','rejected')),
    admin_note       text,
    voice_transcript text,                  -- задел на этап 3, не заполняется в MVP
    duplicate_of     uuid REFERENCES feedback(id) ON DELETE SET NULL,  -- задел на этап 2
    tg_message_id    bigint,                -- id сообщения-уведомления владельцу
    created_at       timestamptz NOT NULL DEFAULT now(),
    updated_at       timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS feedback_user_created_idx ON feedback (user_id, created_at DESC);
CREATE INDEX IF NOT EXISTS feedback_status_created_idx ON feedback (status, created_at DESC);
