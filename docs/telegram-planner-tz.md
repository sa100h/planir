# Техническое задание: «Планир» — персональный планировщик в Telegram (Rust)

- Дата: 30.09.2026
- Автор: (декомпозиция под сабагентов после согласования ТЗ)
- Источник базовых фактов: internal guide «Запуск веб-приложения на Rust в Telegram» (/home/dev/reports/telegram-rust-webapp-guide.md), документация Bot API 10.3 / Mini Apps
- Статус: к декомпозиции

---

## 1. Идея и цели

Персональный планировщик в Telegram: один пользователь (своя Telegram-аккаунт = одно «персональное пространство») ведёт **backlog задач** и при необходимости **голосом** — и эти задачи **автоматически синхронизируются с личным календарём** (iCloud/Google/CalDAV-провайдер).

**Цели (v1.0):**
1. Создать задачу за 2 секунды: голос → бот → подтверждение кнопкой (или Mini App).
2. Видеть весь backlog (состояния, даты, приоритеты, теги) в Mini App и в чате бота.
3. Автоматически создавать/обновлять/удалять события в подсоединённом календаре из задач.
4. Напоминание в чат бота по задаче.
5. Многопользовательский сервис с нуля: один сервис на тысячи клиентов.
6. Уровень безопасности: токен бота, webhook, ПДн, секреты, supply chain — чек-лист §12 полностью закрыт.

**Ограничения:** v1 = один бот, один backend-сервис, Postgres + Redis, очередь задач в Postgres.

---

## 2. Non-Goals (v1.0)

- Субзадачи, задачи-наследники, дедупликация повторяющихся задач.
- Двусторонняя синхронизация календаря (из календаря → в задачи); «task-wins» (задача выигрывает).
- Мультимасштаб, распределённые боты, платёжные модели (Stars).
- Команды/групповое планирование, шёпоты/комментарии.
- Отчёты, аналитика, dashboard.
- Web-вход (вне Telegram): OIDC-сайт — v2.

---

## 3. Архитектура

```
                    Telegram (Bot API 10.3, mini-apps)
                              |
              HTTPS POST (IPv4 only) + X-Telegram-Bot-Api-Secret-Token
              IP allowlist 149.154.160.0/20, 91.108.4.0/22
                              |
     ┌──────────────────────────────────────────────────────────┐
     │  plansrv — один репозиторий, Rust, два бинарных артефакта │
     │  [server] teloxide(webhooks-axum + rustls) + axum 0.8    │
     │    • auth: initData (HMAC-SHA256, auth_date)              │
     │    • /api/v1 — REST для Mini App                          │
     │    • webhook handler + dedup (update_id)                  │
     │    • scheduler: jobs → scheduler (reminders)              │
     │  [jobs]   • voice.worker (STT + LLM extraction)           │
     │            • calendar.worker (провайдеры: google, caldav) │
     │            • reminder.dispatch (rate-limited sends)       │
     │  Очередь: Postgres (jobs table, SKIP LOCKED, lease)       │
     └──────────────────────────────────────────────────────────┘
              |                 |                 |
        Postgres 15          Redis 7          S3-compatible
     (tasks, users,      (dedup,          (audio, lifecycle 7d,
      calendars, jobs,      rate limit,     не публичные доступы)
      audit)              cache)
              |                 |                 |
   Mini App (JS + tma.js, Vite build)     Google Calendar (REST+OAuth2)
   • backlog UI, форма, date picker       iCloud/CalDAV (PROPFIND/FETCH)
   • Voice: Web Audio API (опция,          CalDAV: https://icloud.com/...
     fallback → бот)                        (app-specific password)
              |                 |
        POST /api/v1        STT provider (отдельный HTTP API):
        auth: init          • OpenAI Whisper API (основной)
        Authorization: Bearer tma <raw_i...>
        LLM extraction provider: JSON schema (OpenAI/DeepSeek)
```

**Архитектурные решения (ADR):**
1. Гибрид B+A: Mini App (интерфейс) + бот (голос, напоминания,.confirmations) — один сервис.
2. Один общий бот для всех пользователей, **webhook** (не long polling) — обязательный secret_token + allowlist IP.
3. Очередь — `jobs` в Postgres (`FOR UPDATE SKIP LOCKED`), Redis — только dedup/cache/limit.
4. Голос — основной путь: **чаты бота** (гарантированный на мобильных/десктоп); Mini App — опция (MediaDevices), fallback на бота.
5. Фронтенд — JS (tma.js), не WASM (YAGNI: «форма + список» в ТЗ гайда).
6. Многопользовательство с первого дня: `user_id` во всех таблицах, stateless-сервис.
7. Календарь — однонаправленная синхронизация (task → event), маркер `X-PERSONAL-PLANNER-TASK-ID`.

---

## 4. Стек (не изобретать, проверить на день старта)

| Зона | Crate/версия | Назначение |
|---|---|---|
| Асинхронность | tokio 1.x | общий |
| Bot API | **teloxide 0.17** (фичи `webhooks-axum`, `rustls`) | бот + axum webhook |
| Web | **axum 0.8** + tower-http (timeout, trace, limit, CORS) | Mini App API |
| DB | **sqlx** (Postgres, `runtime` + `compile-time`, миграции) | все данные |
| Cache/limit | redis (tokio-rs) | dedup update_id, rate limit |
| ICS (RFC 5545) | **icalendar** (активен, 28.07.2026) | parse/generate ICS |
| CalDAV-клиент | **minicaldav** (client + basic parser) | iCloud/CalDAV |
| Google Calendar | reqwest + oauth2 crate | REST + refresh token |
| Даты | chrono 0.4 | ISO-8601, tz |
| Валидация | validator crate | схемы API |
| Ошибки | thiserror | |
| Секреты | secrecy crate | SecretString в config |
| Конфиг | clap + dotenv (.env только dev) | |
| Логирование | tracing + tracing-subscriber (JSON stdout) | |
| Логирование в файл | tracing-appender 0.2 (RollingFileAppender, суточная ротация) | LOG_DIR |
| Метрики Prometheus | `metrics` (фасад: counter/gauge/histogram) + `metrics-exporter-prometheus` (рендер в формат Prometheus для `/metrics`) | экспозиция `/metrics` (P9-T2) |
| Объектное хранилище | aws-sdk-s3 (MinIO dev, S3/R2 prod) | аудио |
| Тесты | tokio test, httpmock, wiremock, testcontainers/ docker PG | |
| Линкованный LLM | OpenAI/DeepSeek (через HTTP API, JSON schema) | extraction |

**Сборка:** `rust-toolchain.toml` (Rust 1.85+, edition 2024), `cargo-...` с `mold`/`lld` линкером, `--release`, `strip`, `lto = true`, `panic = "abort"`. Docker multi-stage (`cargo-chef`, musl-раスタイм, rustls).

---

## 5. Модель данных (DDL, Postgres 15+)

```sql
CREATE EXTENSION IF NOT EXISTS "pgcrypto";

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

CREATE TABLE jobs (
  id             BIGSERIAL PRIMARY KEY,
  kind           TEXT NOT NULL,        -- voice.process, calendar.connect, calendar.sync, reminder.send
  payload        JSONB NOT NULL,
  uidemp         TEXT GENERATED ALWAYS AS (payload->>'job_id') STORED,
  unique_uid     CONSTRAINT jobs_uidemp UNIQUE (kind, uidemp),
  scheduled_at   TIMESTAMPTZ NOT NULL,
  status         TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending','running','done','failed')),
  attempts       INT NOT NULL DEFAULT 0,
  max_attempts   INT NOT NULL DEFAULT 3,
  lease_until    TIMESTAMPTZ,
  last_error     TEXT,
  created_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX jobs_poll ON jobs (status, scheduled_at);

CREATE TABLE pending_confirms (
  id             UUID PRIMARY KEY DEFAULT gen_random_uuid(),
  user_id        UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  tg_user_id     BIGINT NOT NULL,
  chat_type      TEXT NOT NULL CHECK (chat_type IN ('private','miniapp')),
  payload        JSONB NOT NULL,        -- {transcript, title, due_at, remind_at, priority, tags, confidence}
  expires_at     TIMESTAMPTZ NOT NULL   -- +30 мин
);

CREATE TABLE audit_log (
  id           BIGSERIAL PRIMARY KEY,
  user_id      BIGINT,
  action       TEXT NOT NULL,
  entity       TEXT NOT NULL,
  entity_id    UUID,
  source_ip    INET,
  created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
```

**Идентификация:** `tg_user_id` (BigInteger, глобально стабилен) — ключевая колонка везде. Auth для Mini App — валидация initData на каждом запросе (stateless, HMAC = десятки микс).

---

## 6. REST API (/api/v1, Mini App)

**Доставка токена в запрос:** `Authorization: Bearer tma <raw init...>` — валидация HMAC-SHA256 + `auth_date` (TTL 1 h) на сервере; **`initDataUnsafe` не используется для решений**. Все ошибки — JSON, no traceback.

| Метод | Путь | Ответ / параметры | Примечание |
|---|---|---|---|
| POST | /auth/whoami | `{user_id, first_name, consent, reminder_offset_min, notify_enabled}` | валидация initData + bootstrap user |
| GET | /me | settings + last_sync calendars | |
| PUT | /me | settings (offset, notify, first_name?, delete) | `{"action":"delete"}` → job data_delete, 410 после |
| GET | /tasks | `{tasks[...], cursor, has_more}` | фильтры: `status`, `due_from`, `due_to`, `priority`, `tags`, `q`; пагинация cursor (ID), `limit≤100`, по `user_id, status, due_at` |
| POST | /tasks | 201 + task | schema в §6.1 |
| GET | /tasks/{id} | task | 404 если чужая |
| PUT | /tasks/{id} | task | частичные поля |
| PATCH | /tasks/{id}/status | task | |
| DELETE | /tasks/{id} | 204 | + calendar sync job |
| POST | /voice | multipart/audio | audio → job `voice.process` → confirmation |
| GET | /voice/jobs/{id} | job status + payload extraction | |
| POST | /confirmations/{id}/confirm | 201 + task | создаёт task + sync |
| POST | /confirmations/{id}/fields | task | edit fields (title, due_at, priority) |
| POST | /calendars | `{"provider":"google"|"caldav", "caldav_email"?, ...}` | job `calendar.connect` |
| GET | /calendars | `{active, last_sync_at}` | |
| DELETE | /calendars/{id} | | + sync job (remove events with marker) |
| POST | /calendars/{id}/sync | 202 + job_id | manual sync |
| GET | /healthz | 200 | internal only |
| GET | /metrics | prom | internal only |

**§6.1. Schema task (POST /tasks, PUT /tasks/{id}):**

```json
{
  "title":     "string, required, 3..512",
  "description": "string|null, ≤10000",
  "due_at":    "string ISO-8601 with offset | null, not before now-1d, not after now+10y",
  "remind_at": "string ISO-8601 | null  (if null → due_at-60min; if due_at null → no reminder)",
  "priority":  "int 0..3, default 1",
  "status":    "'backlog'|'todo'|'doing'|'done'|'canceled', default 'backlog'",
  "tags":      ["string 1..50, ≤20 items, each ≤50"]
}
```

**Errors:** `401` (bad initData), `403` (no consent), `404` (not found / чужая), `409` (conflict), `422` (validation + details), `429` (rate limit).

---

## 7. Bot API (teloxide)

**Апдейты:** webhook, `max_connections=40`, `secret_token` (256 random, A-Z0-9_-), IP allowlist в firewall (только `149.154.160.0/20` + `91.108.4.0/22`), скрытый путь `/webhook/<hex12>`, body limit 128 KB, response 200 < 100 мс.

**Дедупlication:** update_id → Redis SETEX 120s; повторный update_id → 200, не перерабатывать.

**Команды (v1):**
- `/start` — bootstrap user (initData → users, consent), if `notify_enabled=false` → no reminders; if no consent → link to policy + «Согласовываю» (button inline).
- `/tasks` — список задач (5 ближайших, кнопки: status change, details, delete).
- `/voice` — hint: send a voice message (voice message → pipeline).
- `/help`, `/settings` (reminder offset, notify, privacy link, delete data).
- Inline confirmations — для voice: [✅ Создать] [✏️ Изменить] [🗑 Отменить].
- `/calendar` — status connected / connect button / link to Mini App.

**Уведомления (напоминания):** отправка только `send_message` в direct chat пользователя; rate: ≤1 msg/s per chat, ≤30 msg/s global, jitter ±60s на создание jobs. 429 → respect `retry_after` (Redis), backoff в Redis.

**Graceful shutdown:** `tokio::signal` + `axum::serve(...).with_graceful_shutdown(...)`, `CancellationToken`, в процессе shutdown → не бросать новые jobs; после shutdown — `update_id` в Redis.

---

## 8. Pipeline голоса (голос → задача)

**Состояние:**
```
voice.message (Bot chat)
  → download (MessageMedia → file, size ≤50MB, duration ≤15min)
  → save to S3: audio/{user_id}/{uuid}.{ogg|mp3|wav}
  → enqueue job `voice.process` (payload: {job_id, user_id, chat_id, audio_key})
  → worker:
      1) STT: adapter VoiceTranscriber (OpenAiWhisperAPI | YandexSpeechKit | LocalWhisper sidecar)
      2) transcript → parse:
           a) deterministic (chrono): explicit dates, «завтра», «через N дней», «в пятницу»
           b) LLM: response_format json_schema →
              {title, due_at?, remind_offset?, priority, tags?, confidence}
      3) validate schema + confidence threshold:
           if fail or confidence < 0.8 → status needs_review
      4) store in pending_confirms (payload, expires_at=now+30min)
      5) reply to user:
           - Bot: inline keyboard [✅ Создать] [✏️ Изменить] [🗑 Отменить]
             (text of the task preview)
           - Mini App: GET /voice/jobs/{job_id} → screen with editable fields
      6) user action:
           - confirm → create task (INSERT)
              if due_at & connection active → enqueue `calendar.sync`
              → success message + push to Mini App (poll or WS)
           - update fields → reparse (≤2 retries); fail 2 → manual (no auto-create)
           - cancel → delete pending_confirm, no task
```

**STT provider:**
- Основной: **OpenAI Whisper API** (voice-1 / whisper-1), Russian quality, high latency.
- Фоллбек: **Yandex SpeechKit** (STT), или локальный **whisper.cpp** sidecar (http, /transcribe, no PII leaves).
- Интерфейс: `trait VoiceTranscriber { async fn transcribe(&self, data: Vec<u8>) -> Result<String, TranscribeError>; }`
- Cost: ~$0.002-0.005 per voice (2026-09, проверять); в v1 — только OpenAI, Yandex — как fallback (v1.1).

**LLM extraction:**
- Any endpoint with JSON schema (OpenAI/DeepSeek): `response_format: {json_schema: {...}}`.
- Schema: `title: string (3..512)`, `due_at: string|null` (ISO-8601 with offset), `remind_offset: string|null` («-60m», «+2h»), `priority: int(0..3)`, `tags: string[]`, `confidence: float(0..1)`.
- Validation: chrono parse, confidence threshold ≥ 0.8; fail → needs_review (user edits).
- No PII outside app (LLM provider gets only transcript, no metadata).

**Deterministic parser (pre-LLM):**
- ISO-8601 / `dd.mm.yyyy hh:mm` / `yyyy-mm-dd` → `due_at`.
- «завтра», «послезавтра», «через 3 дня», «в пятницу» → relative from `now`.
- «вечером», «после обеда» → default offset (12:00/18:00).
- Result feeds LLM as hints (or LLM runs on empty input).

**Edge cases:**
- Voice > 15 min or > 50 MB → reject «too long» (200/422 + suggestion «split into 2»).
- STT timeout 60s → retry 2x → failed job → user message «Could not recognize».
- LLM down → deterministic only (title = transcript) → confirm.
- No transcript → same.
- pending_confirms expires → auto delete + notify if still not confirmed (after 3 days: message «task not created»).

---

## 9. Calendar sync

**Провайдеры:**
1. **Google** — Google Calendar API v3 (events CRUD), OAuth2 `Authorization Code + PKCE`, `refresh_token` storage. Scope: `calendar.events.*`. Connect: browser redirect (consent), callback → our page → store refresh_token (encrypted).
2. **CalDAV** — iCloud (endpoint: `https://me.icloud.com/{domain}/...`), Fastmail, Thunderbird, other. Auth: email + app-specific password. Sync: `PROPFIND`/`FETCH` (RFC 4288/844), ETag-based deltas. ICS read/write via `icalendar` crate.

**ICS (iCalendar) и события:**
- Event for a task = ICS with `X-PERSONAL-PLANNER-TASK-ID` = task UUID, `SUMMARY` = title, `DESCRIPTION` = description, `DTSTART`/`DTEND` = due_at/+1h (if no duration), `STATUS` = task status (mapped: `done` → `COMPLETED`, `canceled` → `CANCELLED`).
- Marker property is the only way to recognize app events. User's own events (without marker) — ignored.

**Conflict resolution v1:**
- **Task wins**: any task change always overrides event (update, create, delete).
- Event changes in calendar: if has marker → task updated (from event), user notified; if no marker → ignored.
- (v2: two-way, UI.)

**Job:**
- `calendar.connect`: fetch token/folders, set `active`, `last_sync_at`.
- `calendar.sync`:
  1. fetch remote events (by ETag) for the folder.
  2. apply remote changes (update `calendar_events`).
  3. push local changes (tasks since `last_sync`): for each task → create/update event with marker; for each cancelled/closed → delete.
  4. save `last_sync_at`.
  5. debounce: if 3+ triggers within 5 min → merge into 1 job.
  6. max_attempts = 5, delay ×2 (1 min → 10 min), alert after 3 failed sync for the connection.
- Triggers: task create/update/delete, connection create, manual `/sync`, daily scheduler (realign `last_sync` to prevent drift).

**iCloud-specific:**
- Use **app-specific password** (User Settings → Security → Two-Factor Auth → App-Specific Passwords) — same mechanism the user is using for personal sync (vdirsyncer/khal).
- Document in onboarding.
- Failure: refresh token / app password rotation → user re-connects.

**Google-specific:**
- Refresh token lifetime: Google rotates refresh_token on `access_token` refresh; handle in `calendar.sync` (new `refresh_token` → save encrypted).
- Event ID: Google uses `eventId`; CalDAV uses `UID`. Store as `remote_uid`.

**Test matrix:**
- Local CalDAV server (owncloud + test app password) or minimal CalDAV (davpy / owncloud docker).
- Google test account (staging, not personal) + refresh scenario.
- `httpmock` + fake `minicaldav` client for unit tests.

---

## 10. Reminders

**Механизм:**
- On task create/update with `due_at` → insert/update job `reminder.send`:
  - `scheduled_at` = `max(due_at - user.reminder_offset_min, now)`
  - payload: `{task_id, user_id, remind_at, text}` (text: «В {offset} — {title}»)
- Scheduler (background loop every 30s): `SELECT ... FROM jobs WHERE kind='reminder.send' AND status='pending' AND scheduled_at<=now() LIMIT 20 FOR UPDATE SKIP LOCKED`.
- Dispatch worker: rate limiter per chat (≤1 msg/s), per user (≤2/5min), global (≤30 msg/s). Send via bot `send_message`. Mark job `done`.
- If reminder not sent and task deleted → cancel job.
- If reminder not sent and task done/cancel → delete job.

**Пользователь:** settings (`PUT /me`): offset (min, default 60), notify_enabled (bool, default true).

**Edge cases:**
- 10k users with reminders at the same minute → queue (rate limit 30 msg/s) → delay 3–4 hours → alert on queue depth > 100k.
- 429 → respect `retry_after` (Redis), backoff.
- Duplicate reminders (same task twice) → unique (kind=reminder.send, uidemp=task_id:reminder) — cancel old on update.

---

## 11. Frontend (Mini App)

**Стек:** JS (ESM), Vite build, tma.js, no framework (React/Vue — optional if complex UI, v1 — no).

**Экраны:**
1. **Backlog**: filters (status, date: all/today/tomorrow/week), search, list: `[date] title (tags, priority icon)`. Tap → card (description, edit, status buttons, delete).
2. **Create**: form (title, date+time pickers, priority, tags), **voice button** (MediaDevices if supported → record + POST /api/v1/voice; else → `webApp.openTelegramPage('tg://t.me/<username>')`), submit → POST /api/v1/tasks.
3. **Calendar**: status (active/last_sync), connect button (provider: google/caldav), manual sync button.
4. **Settings**: reminder settings, notify toggle, privacy link, delete data (2-step confirmation).
5. **Voice confirm**: screen with extracted fields (title, due, priority) + editable + confirm/cancel buttons.

**Errors:**
- 401/403 → «Log in with Telegram» (re-auth).
- 422 → field validation (highlight).
- 429 → «wait 30s».
- Network → retry + toast.

**CSP:** `default-src 'self'; script-src 'self' <tma.js> <tma.js pin>; img-src 'self' data:; connect-src 'self' <api>; style-src 'self' 'unsafe-inline'`. No inline scripts.

**Deployment:** static HTTPS (Caddy / Vercel / GitHub Pages). Production URL stable. tma.js pinned version.

**Testing:** Desktop, Web, iOS, Android (TG beta). Voice — MediaDevices support check (if no → fallback to bot).

---

## 12. Information security

### 12.1. Threat model and measures

| # | Threat | Consequence | Measure |
|---|---|---|---|
| 1 | Bot token leak | Full bot control: sends, reads, deletion | Secret manager (systemd credentials / Vault), not in git/images/logs, `/revoke` procedure, separate dev/prod tokens, alert on 401 spike |
| 2 | Fake webhook | Fake updates, business logic bypass | secret_token + `X-Telegram-Bot-Api-Secret-Token` (constant time comparison) + IP allowlist (149.154.160.0/20, 91.108.4.0/22) + hidden path + body limit + HTTPS |
| 3 | Traffic interception/manipulation | Session theft, data theft | TLS 1.2+ (rustls), HSTS, no HTTP redirects |
| 4 | initData forgery | Login as someone else, data theft | Server-side HMAC-SHA256 + auth_date (TTL 1h), no `initDataUnsafe`, per-request validation (stateless), test vectors from official docs |
| 5 | Client data manipulation | Delete someone's tasks, change status | All IDs/roles from server; 404/403 if not yours; no user-controlled fields (due_at etc.) from client without validation |
| 6 | SQL injection | DB breach, data loss | Parameterized queries only (sqlx bind-params); no dynamic SQL; whitelisted identifiers |
| 7 | Voice audio leak | PII (voice) theft | S3: private access only, lifecycle delete 7 days, encrypted at rest, no public read |
| 8 | Calendar credentials leak | Access to user's calendar | AES-256-GCM envelope per connection (random IV per record, key from master in secret manager), decrypt only in `calendar.*` jobs, no PII/email in logs |
| 9 | XSS/CSP in Mini App | Session theft, UI spoofing | Escape, CSP (see §11), no `innerHTML` with user input, server-side checks > client |
| 10 | DoS/DoS (flood) | Service outage, bot quota | Per-user rate limit (10 voice/5min, 200 req/5min), server body limit, job max concurrency (voice ≤4/instance), HTTP 429, backoff |
| 11 | Supply chain | Vulnerable/malicious crate in prod | cargo audit + cargo deny in CI, pinned toolchain, pinned Cargo.lock, Renovate (minor: auto with tests; major: manual), signed images (cosign) |
| 12 | Container/host compromise | All data access | Non-root, read-only rootfs, no-new-privileges, seccomp, drop capabilities, distroless/musl, image by digest, minimal base |
| 13 | PII leak in logs | 152-FZ breach | Structured JSON logs, masking (tg_user_id, email, transcript), no initData/credentials/token, no full transcript in `DEBUG` (grep-audit in CI: `grep -E '(initData|token|refresh|password)'` in prod logs |
| 14 | Admin abuse | Unauthorized operations | RBAC: allowlist `tg_user_id` in config, audit_log on all admin actions, 2-step for mass ops (v1: per-user only) |
| 15 | 152-FZ compliance | Legal | Localize data (Russian Federation server), consent (first launch: policy link + button, `consent_at`), policy page (public URL), deletion procedure (API + bot), retention period, deletion on request, register of processing types |

### 12.2. Secrets

- Bot token: systemd credentials / env (prod), CI secret; not in images, git, `.proc`, logs.
- Calendar credentials: AES-256-GCM envelope in `calendar_connections.config`.
- LLM/OpenAI key: secret manager, used only in `voice.worker`.
- JWT/keys: if session cookie (v2: no, stateless).
- All: `secrecy::SecretString`, generate (no hand-written), rotate (bot — `/revoke`; LLM — dashboard; calendar — re-connect).

### 12.3. Webhook perimeter (repeat, exact)
- `setWebhook(url, secret_token, max_connections=40, allowed_updates=...)`.
- Firewall: port 443 only for `149.154.160.0/20` + `91.108.4.0/22`; rest — closed.
- Hidden path `/webhook/<hex12>`, body limit 128 KB, response < 100ms, 200 fast.
- Complete certificate chain (otherwise webhook doesn't work) + no redirects + no wildcard cert.

### 12.4. Data (152-FZ / GDPR)

- **Localization:** server in Russian Federation (Russian Federation cloud: Yandex/Selectel) or EU if data not Russian users.
- **Consent:** first launch → `/start` → button «Получаем» → policy link (`/privacy`) + `consent_at`; no consent → no data collection (except `tg_user_id`).
- **Minimization:** no phone, only `first_name` (optional, from initData, with consent), `tg_user_id`, tasks, `last_seen_at`.
- **Retention:** tasks — user lifetime (per `DELETE /me`); voice audio — 7 days (lifecycle); `audit_log` — 90 days; `jobs` — 7 days after done.
- **Deletion:** `DELETE /api/v1/me` → 200 → job `data_delete` (delete users, tasks, calendars, audit, pending) + bot `deleteChat` (bot history). Confirmed in UI.
- **Policy:** public URL, public access, Russian language, updated on data changes.

### 12.5. Monitoring and incidents

- **Metrics:** RPS by endpoint, p95 latency, queue depth per kind, job failures, Bot API 401/403/429, webhook `last_error`, STT/LLM errors, calendar sync failures.
- **Alerts:** 401 spike (fake webhook), queue depth > 10k, p95 > 1s, webhook down (no updates for 5 min), 5+ failed calendar sync for connection.
- **Runbook (docs/ops/runbook.md):**
  1. Bot token leak → revoke → new token → deploy → audit bot actions.
  2. Fake webhook → rotate `secret_token` → check IP log → alert.
  3. Container compromise → isolate → new secret → artifact forensics.
  4. DB outage → read replica (v2) / restore from backup → PITR.
- **Restore drill:** quarterly, restore PG from backup, verify data, restore service.

---

## 13. Scale to thousands

- **DAU 100 → 10000:** 1 server instance (4 vCPU / 4 GB), 1 PG (8 vCPU / 16 GB), 1 Redis, 100 GB storage. No sharding.
- **Load:** 500 RPS (k6 test), 5k concurrent Mini App users, webhook 1 msg/s per chat, 30 msg/s global (reminders queue).
- **File:** voice ≤50 MB (Bot API limit 50/20), S3 lifecycle 7 days.
- **Postgres:** <1M task rows (10k users × 100), fine.
- **Stateless:** no in-memory state (rate limit — Redis), horizontal scale = add replica.
- **PG queue:** `SKIP LOCKED`, worker per kind (voice ≤4, calendar ≤2, reminder dispatch ≤8), max concurrent per user (voice ≤2).
- **Alerts:** queue depth > 10k (reminders), STT/LLM errors > 5%.
- **SLO:** 99.5% monthly uptime, p95 < 500 ms.

---

## 14. Testing

- **Unit:** auth (initData HMAC vectors), date parser, extraction validator, crypto (AES envelope), priority/tags validation, status machine.
- **Integration:** axum test client + docker PG + httpmock/wiremock (fake STT/LLM/Google/CalDAV), voice pipeline end-to-end, calendar sync (delta, conflict), reminder dispatch (fake bot API via teloxide set_api_url).
- **Voice pilot:** 100 real recordings (Russian, 10 speakers, 5 environments), score (word error rate, extraction accuracy > 90% on 50 labeled samples) before prod.
- **Calendar:** real iCloud + Google test account (staging), refresh scenario, conflict scenarios.
- **E2E:** real bot + real Mini App + 1 user, full flow (voice → confirm → save → calendar → reminder).
- **Load:** k6 (5k users, 500 RPS), no memory leak, p95 < 1s.
- **Security:** grep-audit PII in logs (CI), container scan (trivy), audit audit_log, deletion procedure.

---

## 15. Deployment and operations

**Docker Compose (dev):**
- plansrv-server, plansrv-jobs, postgres (pg15), redis, minio, caddy.

**Prod:**
- Caddy (auto Let's Encrypt, proxy to server/jobs), systemd units (server, jobs) or docker containers.
- Secrets: systemd credentials (prod) / env (dev), not in images.
- Migrations: `sqlx migrate` before deploy (expand/contract: add columns non-strict, backfill later, drop after verification).
- Zero-downtime: graceful shutdown, healthchecks, healthcheck not public.
- CI: build (multi-stage, musl, LTO, strip), fmt, clippy, test, cargo audit, cargo deny, build image, push staging, deploy (manually by tag), push prod.
- Monitoring: Prometheus + Grafana, alerts (see §12.5).

---

## 16. Phases (sub-agent decomposition blocks)

Each block — self-contained, with deliverables and exit criteria. Sub-agent receives this block + this spec + repo access.

### P0 — Scaffold and foundation
- **Deliverables:** repo (git, .gitignore, .env.example), Cargo workspace (one crate `plansrv` with two binaries: `server`, `jobs`), sqlx migrations (schema §5), config module (clap + secrecy), error handler, CI (fmt, clippy, test, audit, deny, build), Dockerfile (multi-stage, musl, rustls), docker-compose.yml, Caddyfile.
- **Exit criteria:** `cargo test` green, CI green, `docker compose up` works, `/healthz` from external, error handler unified (no traceback).

### P1 — Auth and user
- **Deliverables:** initData module (HMAC-SHA256 + auth_date TTL 1h, test vectors from official docs), user bootstrap (create user on `/start` and `whoami`), rate limit module (per-user voice/req, Redis), `POST /api/v1/me` and `POST /api/v1/auth/whoami`.
- **Exit criteria:** integration tests (fake token validation), no `initDataUnsafe` in logs, rate limit tests (10 voice/5min), 401/403/409 tests.

### P2 — Core tasks (CRUD)
- **Deliverables:** task domain (status machine, validation, defaults), API (`POST /tasks`, `GET /tasks`, `GET /tasks/:id`, `PUT /tasks/:id`, `PATCH /tasks/:id/status`, `DELETE /tasks/:id`), cursor pagination, indexes.
- **Exit criteria:** all CRUD via API, invalid input → 422 + details, pagination stable (100 items), p95 < 50ms (10k rows), no SQL injection (parameterized), cross-user 404/403 tests.

### P3 — Bot and webhook
- **Deliverables:** teloxide (webhooks-axum + rustls) + axum, webhook (setWebhook, secret_token, IP allowlist, hidden path), update dedup (update_id Redis), commands (`/start`, `/tasks`, `/voice`, `/help`, `/settings`), inline confirmations base (confirmations — no voice yet, use dummy data), graceful shutdown.
- **Exit criteria:** `getWebhookInfo` clean, `pending_update_count` stable, duplicate `update_id` not reprocessed, 429 backoff tests (send_message), graceful shutdown no update loss (stop test).

### P4 — Voice pipeline
- **Deliverables:** audio download (Bot + API multipart), S3 storage module, `voice.process` job queue, STT adapter (OpenAiWhisperAPI + trait `VoiceTranscriber`, Yandex fallback stub), LLM extraction adapter (JSON schema, deterministic parser pre-LLM, confidence threshold), pending_confirms (store, expire 30min), inline confirmations (Bot), Mini App confirm (REST).
- **Exit criteria:** e2e tests with fake STT + fake LLM, 100 recordings pilot (word error rate, extraction > 90%), voice job retry tests, pending_confirms expiry tests, no PII in logs (transcript only in storage).

### P5 — Calendar
- **Deliverables:** provider module (trait `CalendarProvider`: connect, sync, events CRUD), ICS via icalendar (generate/present events with marker), Google provider (OAuth2 refresh, REST CRUD), CalDAV provider (minicaldav: PROPFIND/FETCH, app-specific password), `calendar_connections` + `calendar_events` tables, `calendar.connect` + `calendar.sync` jobs, debounce, conflict resolution (task-wins).
- **Exit criteria:** e2e tests with local CalDAV + Google test account (staging), refresh scenario (Google), conflict scenarios, delete event (task delete) test, no credential leak (encryption tests), last_sync drift check.

### P6 — Reminders
- **Deliverables:** scheduler (background loop 30s, SKIP LOCKED), `reminder.send` job, dispatch worker (per-chat 1 msg/s, per-user 2/5min, global 30 msg/s, jitter, 429 backoff), task delete → job cancel, `PUT /me` (offset, notify), no reminder (due_at null).
- **Exit criteria:** staging: reminders at correct time, rate limit holds, no duplicates (same task twice), task delete → no reminder, 429 tests.

### P7 — Frontend (Mini App)
- **Deliverables:** Vite JS app, screens (backlog, create, calendar, settings, voice confirm), tma.js, API client, error handling (401/403/422/429), deploy (static, HTTPS, CSP).
- **Exit criteria:** works on Desktop/Web/iOS/Android (TG), full flow (voice → confirm → save → show in list), CSP headers, no inline scripts, MediaDevices fallback test.

### P8 — Security hardening
- **Deliverables:** 152-FZ (consent flow, policy page, deletion procedure), log masking audit (grep CI), container hardening (non-root, read-only, seccomp, drop caps), egress block list (RFC1918, 169.254.169.254), admin allowlist + audit_log, load test (k6 5k users, 500 RPS), backup + restore drill, runbook (docs/ops/runbook.md).
- **Exit criteria:** checklist §6.2 complete, grep-audit no PII in logs, restore drill passed, k6 p95 < 1s, no container vulnerabilities (trivy).

### P9 — Pilot and prod
- **Deliverables:** prod deploy (Caddy, secrets in manager, webhook registration), on-call, pilot with 10 users (including the owner), metrics review, v1.1 list (subtasks, two-way sync, WS live updates, multi-calendar).
- **Exit criteria:** 10 users active, no P2+ bugs, metrics stable (p95 < 1s, no queue growth), runbook tested.

---

## 17. Risks and open questions

- **STT quality** (Russian, 60+ speakers, noise) → pilot before P5; fallback deterministic parser; Yandex as fallback (v1.1).
- **iCloud app-specific password** (no 2FA) → document; fallback Google.
- **Mini App MediaDevices** (Android/iOS support) → P7 early test; if no → bot is primary.
- **Google refresh_token** (rotation) → handle in `calendar.sync` (new token → save encrypted).
- **Bot API 429 global** (1 msg/s per chat, 30 msg/s global) → reminders queue, no sync.
- **LLM cost/availability** → deterministic fallback, cost monitoring.
- **152-FZ**: server in Russian Federation, consent, policy — P8.
- **Webhook**: 1 bot — shared resource; if one user floods → rate limit per user.

---

## 18. References

- Official Telegram docs (Bot API 10.3, webhooks, Mini Apps, authorizing user): https://core.telegram.org/bots/api, /webhooks, /bots/webapps, https://docs.telegram-mini-apps.com/platform/authorizing-user
- Rust crates (verified 30.09.2026): teloxide 0.17, axum 0.8, sqlx, chrono, icalendar (28.07.2026), minicaldav, oauth2, rustls, tokio, tracing, secrecy, validator
- ICS/CalDAV: RFC 5545, RFC 4288 (CalDAV), RFC 844 (WebDAV)
- Google Calendar API v3 docs
- 152-FZ (personal data): https://www.fzp152.ru
- Internal guide: /home/dev/reports/telegram-rust-webapp-guide.md