-- 0.6.0-1 · PWA-вход по коду из бота (ТЗ docs/ops/pwa-tz.md §3.1).
--
-- `pwa_login_requests` — заявка на вход: код 6 цифр, статус жизненного цикла,
-- время выдачи (request_id — ключ в deep link `/start` бота).
-- `pwa_devices` — выданный токен: `token_hash` хранится ТОЛЬКО как sha256 (сырые
-- токены не хранятся, §3.1). Индексы — под пути глубокого поиска: «pending → код»
-- и «user → не отозванный девайс».

CREATE TABLE IF NOT EXISTS pwa_login_requests (
    id UUID PRIMARY KEY,
    code TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'approved', 'rejected', 'expired', 'consumed')),
    tg_user_id BIGINT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL,
    created_ip TEXT,
    approved_at TIMESTAMPTZ,
    consumed_at TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS pwa_login_requests_pending_idx
    ON pwa_login_requests (code) WHERE status = 'pending';

CREATE TABLE IF NOT EXISTS pwa_devices (
    id UUID PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    token_hash TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen_at TIMESTAMPTZ,
    expires_at TIMESTAMPTZ NOT NULL,
    revoked_at TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS pwa_devices_user_idx
    ON pwa_devices (user_id) WHERE revoked_at IS NULL;
