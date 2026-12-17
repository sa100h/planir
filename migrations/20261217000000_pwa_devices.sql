-- 0.6.0-1 · PWA-вход по коду из бота (ТЗ docs/ops/pwa-tz.md §3.1).
--
-- `pwa_login_requests` — заявка на вход: код 6 цифр, статус жизненного цикла
-- (pending → approved → consumed / rejected / expired). `request_id` — ключ в
-- deep link `/start` бота; сырые токены не хранятся в БД.
-- `pwa_devices` — выданный токен: хранится ТОЛЬКО как sha256 (§3.1). TTL —
-- 180 дней простоя (проверяется в экстракторе), колонки срока нет: отзыв и время
-- простоя кодируются статусами строк. Индексы — под пути глубокого поиска:
-- «pending → код» и «user → не отозванный девайс».

CREATE TABLE IF NOT EXISTS pwa_login_requests (
    id           UUID PRIMARY KEY,
    code         TEXT NOT NULL,
    status       TEXT NOT NULL DEFAULT 'pending'
                CHECK (status IN ('pending', 'approved', 'rejected', 'consumed', 'expired')),
    tg_user_id   BIGINT,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at   TIMESTAMPTZ NOT NULL,
    created_ip   TEXT,
    device_name  TEXT NOT NULL DEFAULT '',
    approved_at  TIMESTAMPTZ,
    consumed_at  TIMESTAMPTZ
);
-- Уникальность кода среди pending-заявок — на уровне БД, а не только в коде:
-- конкурентные POST /start не могут выдать один и тот же код дважды.
CREATE UNIQUE INDEX IF NOT EXISTS pwa_login_requests_pending_code_idx
    ON pwa_login_requests (code) WHERE status = 'pending';

CREATE TABLE IF NOT EXISTS pwa_devices (
    id            UUID PRIMARY KEY,
    user_id       UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    token_hash    TEXT NOT NULL UNIQUE,
    device_name   TEXT NOT NULL DEFAULT '',
    user_agent    TEXT,
    last_ip       TEXT,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    revoked_at    TIMESTAMPTZ
);
CREATE INDEX IF NOT EXISTS pwa_devices_user_idx
    ON pwa_devices (user_id) WHERE revoked_at IS NULL;
