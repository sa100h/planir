# Декомпозиция разработки «Планир» на задачи для сабагентов

- Дата: 03.10.2026
- Основание: `/home/dev/reports/telegram-planner-tz.md` (ТЗ v1.0)
- Назначение: 33 задачи (P0–P9), каждая — одна сессия одного сабагента с проверяемым результатом
- Статус: задачи готовы к постановке. Сабагенты **не запущены**

---

> **ОБНОВЛЕНО 2026-10-03 (вечер).** Часть этого документа устарела и переопределена журналом решений `docs/decisions.md`:
> - **§1 «Ограничения среды»** — машина проапгрейдена (4 vCPU / 7.8 ГБ / 40 ГБ), Rust 1.99 установлен, `just`/`k6`/`trivy` стоят, kanban настроен. Актуально — D4.
> - **§7 «Открытые вопросы»** — все закрыты, ответы в D1–D10.
> - **P4-T3 / P4-T4 (голос)** — STT и извлечение делаются **локально**, облако не используется (D6).
> - **P5-T4 (Google Calendar)** — перенесено в v1.1; в v1 только CalDAV (D7).
> - **P5-T4-строки про `gh`/токен (§1, §9)** — пуш идёт по SSH, `gh` не нужен.
>
> При расхождении этого документа и `docs/decisions.md` приоритет у `docs/decisions.md`.

---

## 0. Как пользоваться

1. Задачи идут волнами (≤2 параллельно — лимит `delegation.max_concurrent_children`).
2. Родитель (я) перед каждой волной отдаёт сабагенту: цель задачи, контекст, пути файлов, шаги, AC, запреты. Шаблон — §3.
3. После каждой задачи родитель **сам** проверяет результат (§4) и только потом сливает ветку и открывает следующую волну.
4. Отчёту сабагента («всё работает») верить нельзя: критерий приёмки — вывод команд, воспроизведённый родителем.

---

## 1. Ограничения среды (проверено 03.10.2026)

| Факт | Последствие для плана |
|---|---|
| Rust/cargo/rustup **не установлены** | P0-T1 первым шагом ставит rustup + toolchain по `rust-toolchain.toml` |
| **Docker не установлен**, есть `podman` (/usr/bin/podman) | Локальный стенд — `podman-compose` (Postgres, Redis, MinIO), Dockerfile остаётся валидным для CI/прода |
| PostgreSQL установлен и **активен** (psql есть), Redis отсутствует | P0-T3 гоняет миграции на локальном PG; Redis поднимается в podman (P0-T4) |
| **2 vCPU / 3 GB RAM / 11 GB свободно на диске** | Полная сборка teloxide+sqlx+aws-sdk-s3+LTO локально нежелательна (риск OOM по памяти и по диску): сборка и тесты — в GitHub Actions, локально `cargo check` и юнит-тесты. `target/` чистить между волнами |
| `gh` CLI **не установлен** | Пуш через `git` с токеном из hermes dotenv (не в репозиторий); либо поставить `gh` в P0-T1 |
| Kanban-доска не настроена | Раскатка через `delegate_task`, не через kanban |
| Фоновые процессы Hermes получают SIGTERM через ~15–20 мин | Долгие сборки — только в CI или в foreground-вызове с notify; не запускать длинный билд в фоне |
| В окружении есть `~/gigachat-test`, `~/giga_plugin` (GigaChat) | Аргумент за РФ-провайдера STT/LLM для прода (152-ФЗ) — см. §7 |

**Вывод:** проект реалистичен, но локальная сборка — узкое место. Правило: **истина о сборке = CI**, локально — только быстрые проверки.

---

## 2. Правила декомпозиции

- **Единица делегирования** = одна задача = один сабагент = одна сессия (30–60 мин). Внутри сессии сабагент дробит работу сам (TDD: тест → падение → код → зелёный → коммит).
- **Файловая эксклюзивность.** У каждой задачи явный список файлов, которые она создаёт/меняет. Параллельные задачи в одной волне не пересекаются по файлам. Общие файлы (`Cargo.toml`, `src/main.rs`, `docker-compose.yml`) закреплены за конкретной задачей, остальные их не трогают.
- **Ветки.** Каждый сабагент работает в ветке `task/<ID>` от актуального `main`, коммитит, возвращает имя ветки и отчёт. Родитель проверяет и сливает (`merge-reconciler`, если конфликт).
- **Запрещено сабагенту:** добавлять зависимости вне утверждённого списка (§4 ТЗ); `#[ignore]`, `--no-verify`, отключение линтов; секреты/токены в коде и тестах; выход за список файлов; «подтверждать» безопасность моками там, где нужен реальный код (webhook, initData).
- **Задачи с внешними ключами** (STT/LLM/календарь) обязаны иметь провайдер-абстракцию и тесты на фикстурах, чтобы не блокироваться отсутствием ключа у сабагента.
- **Открытый вопрос внутри задачи запрещён.** Если сабагенту нужна развязка — задача плохо декомпозирована; такие места вынесены в §7.

---

## 3. Шаблон контекста для сабагента

```
Проект: «Планир» — персональный планировщик задач в Telegram, Rust.
ТЗ: /home/dev/reports/telegram-planner-tz.md — читать разделы <N, M>.
Декомпозиция: /home/dev/reports/telegram-planner-decomposition.md (§ задачи <ID>).
Репозиторий: <путь>, ветка task/<ID> от main (базис — коммит <sha>).
Среда: <что доступно: podman/pg/redis; сборка тяжёлая — проверка через CI>.
Цель: <одно предложение>.
Файлы, которые можно создавать/менять: <список>. Вне этого списка — не трогать.
Шаги: <нумерованные, с точными командами>.
Критерии приёмки: <проверяемые>.
Обязательно перед отчётом: cargo fmt --check && cargo clippy --all-targets -- -D warnings && <конкретные тесты> && git commit.
Отчёт: docs/tasks/<ID>.md — что сделано, точные команды, их вывод, что не сделано/известные ограничения.
```
Приёмочные тесты — те, которые сабагент **не может подделать**: интеграционные с реальным Postgres/Redis/podman, проверка секретов grep'ом, проверка HTTP-заголовков на реальном коде.

---

## 4. Протокол верификации (родитель, обязателен для каждой задачи)

1. `git log --oneline main..task/<ID>` — коммиты есть, сообщения осмысленны.
2. `git diff --stat main..task/<ID>` — файлы строго из разрешённого списка; нет посторонних правок.
3. Прочитать диff по критичным местам (безопасность, SQL, обработка ошибок).
4. **Самому** запустить приёмочные команды (`cargo test --test <AC-тест>`, `podman-compose up`, curl-эквивалент через `web`/`httpie`/`nc`, grep секретов). Обязательно: `grep -rn -E '(initData|token|refresh|password|BEGIN (RSA|PRIVATE))' src/ web/ --include='*.rs' --include='*.js'` → чисто (кроме тестовых фикстур).
5. Проверить AC из ТЗ поимённо; чего нельзя проверить в текущей среде — записать в «долг верификации» и не закрывать фазу.
6. Только после этого — merge в `main`; провал → задача возвращается сабагенту с конкретным списком правок (не переписывается заново).

---

## 5. Задачи (33)

Формат: **ID** · цель → deliverable/файлы → зависит от → AC/верификация → out of scope.

### P0 — Фундамент

**P0-T1 · scaffold-repo-toolchain**
- Цель: рабочий Rust-каркас, репозиторий, toolchain, зафиксированные зависимости.
- Файлы: `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `.gitignore`, `.env.example`, `README.md`, `rustfmt.toml`, `clippy.toml`, `deny.toml`, `justfile`.
- Зависит от: —
- Шаги: 1) установить Rust **без curl** (правило пользователя): `apt install rustup`, затем `rustup toolchain install` по `rust-toolchain.toml` (Rust 1.85+, edition 2024); 2) `git init`, создание структуры `src/bin/{server,jobs}.rs`, `src/lib.rs`, пустых модулей (`auth`, `tasks`, `bot`, `voice`, `calendar`, `jobs`, `http`, `telemetry`); 3) занести **все** зависимости и фичи из §4 ТЗ (teloxide 0.17 c `webhooks-axum`+`rustls`, axum 0.8, sqlx postgres+runtime, redis, aws-sdk-s3, icalendar, minicaldav, oauth2, reqwest rustls, chrono, validator, thiserror, secrecy, tracing, tracing-subscriber, uuid, clap, tokio, serde); 4) `cargo check --workspace`.
- AC/верификация: `rustc --version` ≥1.85; `cargo fmt --check`; `cargo clippy --all-targets -- -D warnings`; `cargo check --workspace` — зелёно; первый коммит в `main`.
- Out of scope: логика, CI, Docker.

**P0-T2 · ci-pipeline**
- Цель: CI, который является источником истины по сборке и тестам.
- Файлы: `.github/workflows/ci.yml`, `.github/workflows/audit.yml`.
- Зависит от: P0-T1.
- Шаги: job'ы `fmt`, `clippy -D warnings`, `test` c services postgres:16 + redis:7 (healthcheck, env `DATABASE_URL`), `audit` (`cargo audit`), `deny` (`cargo deny check`), `build-release` (кэш `Swatinem/rust-cache`, инкрементально), `docker` (сборка образа без пуша).
- AC: workflow зелёный на push в `main`; тесты получают живой Postgres; кэш ускоряет повторный прогон; `deny.toml` валиден.
- Out of scope: деплой.

**P0-T3 · db-schema-migrations**
- Цель: схема БД из §5 ТЗ, накатываемая миграциями.
- Файлы: `migrations/*.sql`, `src/db/mod.rs`, `tests/db_schema.rs`.
- Зависит от: P0-T1.
- Шаги: миграции по таблицам users / tasks / calendar_connections / calendar_events / jobs / pending_confirms / audit_log; пул `sqlx::PgPool` из конфига; тест `db_schema` проверяет наличие таблиц, индексов, CHECK-ограничений, генератор `uidemp`.
- AC: `DATABASE_URL=... cargo test --test db_schema` зелёный; повторный `sqlx migrate run` идемпотентен.
- Out of scope: репозитории и бизнес-логика.

**P0-T4 · infra-local**
- Цель: локальный стенд и контейнеризация.
- Файлы: `Dockerfile`, `.dockerignore`, `deploy/compose.yaml` (podman-compose: postgres:16, redis:7, minio, createbuckets), `deploy/Caddyfile`, `deploy/README.md`.
- Зависит от: P0-T1.
- Шаги: multi-stage Dockerfile (builder `rust:1.85` + `cargo-chef`, runtime `debian:bookworm-slim` или musl; `strip`/LTO); compose c healthcheck'ами; MinIO-бакет `plannir-audio` (private); Caddy для локального HTTPS.
- AC (верификация родителем): `podman-compose up -d` → `pg_isready`, `redis-cli ping`, S3-бакет существует; образ `plansrv` собирается в CI.
- Out of scope: код приложения.

**P0-T5 · app-framework**
- Цель: HTTP-каркас, конфиг, ошибки, наблюдаемость.
- Файлы: `src/main.rs`, `src/config.rs`, `src/error.rs`, `src/telemetry.rs`, `src/http/mod.rs`, `src/http/middleware/*`, `tests/health.rs`.
- Зависит от: P0-T1, P0-T3.
- Шаги: `Config` (clap + `secrecy::SecretString`, `.env` только dev); `AppState` (`PgPool`, Redis, S3, config); единый `AppError` → JSON без трейсбеков; `tracing` JSON + request-id (header + span); body limit 128 KB; `/healthz` (200) и `/readyz` (PG+Redis ping); graceful shutdown (`CancellationToken`).
- AC: тест `health` зелёный; `/readyz` отдаёт 503 при недоступном Redis; в логах нет `DATABASE_URL`/токенов.
- Out of scope: бизнес-роуты.

### P1 — Аутентификация и пользователи

**P1-T1 · initdata-auth**
- Цель: серверная валидация `initData` (вход в Mini App).
- Файлы: `src/auth/initdata.rs`, `src/auth/extractor.rs`, `tests/initdata_vectors.rs`.
- Зависит от: P0-T5.
- Шаги: HMAC-SHA256 по официальной схеме (ключ из токена бота), проверка `auth_date` (TTL 1 ч), парсинг полей **только** после валидной подписи; axum-extractor `AuthUser`; генератор векторов + фиксированные векторы из документации; константное по времени сравнение (`subtle` или `hmac::verify_slice`).
- AC: тесты: валидный / истёкший `auth_date` / подделанная подпись / подмена `user.id` → отказ; `initData` не попадает в логи (grep).
- Out of scope: сессии/cookies (stateless), привязка к БД.

**P1-T2 · users-me-api**
- Цель: пользователь и его настройки.
- Файлы: `src/users/mod.rs`, `src/users/repo.rs`, `src/http/routes/me.rs`, `tests/users_api.rs`.
- Зависит от: P1-T1.
- Шаги: идемпотентный upsert пользователя по `tg_user_id` при первом запросе; `consent_at` (если нет согласия → 403 + ссылка на политику); `GET /api/v1/me`, `PUT /api/v1/me` (offset 0..10080 мин, notify bool), `POST /api/v1/auth/whoami`.
- AC: тесты на живом PG: повторный bootstrap не дублирует; 403 без согласия; 422 на offset вне диапазона.
- Out of scope: удаление данных (P8-T1).

**P1-T3 · rate-limit-redis**
- Цель: лимиты на пользователя (защита от флуда и выжигания квот бота).
- Файлы: `src/ratelimit/mod.rs`, `src/http/middleware/ratelimit.rs`, `tests/ratelimit.rs`.
- Зависит от: P0-T5.
- Шаги: скользящее окно на Redis (INCR+EXPIRE или Lua-скрипт), ключи `rl:{uid}:{scope}`; квоты: voice 10/5 мин, api 200/5 мин, tasks-write 60/мин; ответ 429 + `Retry-After`; метрика hit/miss.
- AC: тесты квот на живом Redis; TTL у ключей есть (нет вечной утечки); при недоступном Redis — fail-open с алертом (решение зафиксировать в коде).
- Out of scope: глобальные лимиты Bot API (P3-T3).

### P2 — Задачи (ядро продукта)

**P2-T1 · task-domain-repo**
- Цель: домен задач и доступ к данным.
- Файлы: `src/tasks/mod.rs`, `src/tasks/domain.rs`, `src/tasks/repo.rs`, `tests/task_domain.rs`.
- Зависит от: P0-T3.
- Шаги: модель `Task`, валидация полей (`validator`: title 3..512, description ≤10000, priority 0..3, ≤20 тегов по ≤50, due_at в пределах −1 д .. +10 л), машина статусов (`backlog→todo→doing→done` + `canceled`), дефолт `remind_at = due_at − offset` при создании, репозиторий sqlx (только bind-параметры), `updated_at` триггером приложения.
- AC: unit-тесты правил и машины статусов; тесты репозитория на PG (CRUD + выборка по пользователю); grep — нет конкатенации SQL.
- Out of scope: HTTP-слой.

**P2-T2 · tasks-rest-api**
- Цель: REST задач для Mini App.
- Файлы: `src/http/routes/tasks.rs`, `src/http/dto/task.rs`, `tests/tasks_api.rs`, `tests/tasks_perf.rs`, `src/bin/seed.rs`.
- Зависит от: P2-T1.
- Шаги: `POST /tasks`, `GET /tasks` (фильтры status/due_from/due_to/priority/tags/q + cursor-пагинация `limit≤100`), `GET/PUT/DELETE /tasks/{id}`, `PATCH /tasks/{id}/status`; 404/403 на чужие; 422 с деталями полей; сид 100k задач и проверка `EXPLAIN (ANALYZE)` по основным запросам.
- AC: интеграционные тесты всех эндпоинтов на PG; кросс-пользовательская изоляция; p95 < 50 мс на 10k задач пользователя; пагинация без пропусков/дублей при вставке.
- Out of scope: голос, календарь.

### P3 — Бот и webhook

**P3-T1 · bot-webhook-core**
- Цель: приём апдейтов безопасно и без потерь.
- Файлы: `src/bot/mod.rs`, `src/bot/webhook.rs`, `src/http/routes/webhook.rs`, `src/shutdown.rs`, `tests/webhook_security.rs`.
- Зависит от: P0-T5.
- Шаги: teloxide (фичи `webhooks-axum`,`rustls`); `setWebhook` c `secret_token`, `allowed_updates` (включая нужные типы), `max_connections=40`; скрытый путь `/webhook/<hex12>`; проверка `X-Telegram-Bot-Api-Secret-Token` константным сравнением; dedup `update_id` в Redis (SETEX 120 с); быстрый 200 (тяжёлое — в очередь jobs); graceful shutdown с дренажом.
- AC: тесты: запрос без заголовка/с неверным = 403 и не создаёт задач; дубль `update_id` не перерабатывается; при shutdown in-flight апдейт доводится; `getWebhookInfo` (staging) чист.
- Out of scope: команды (P3-T2).

**P3-T2 · bot-commands**
- Цель: пользовательские команды и инлайн-действия.
- Файлы: `src/bot/handlers/*.rs`, `tests/bot_commands.rs`.
- Зависит от: P3-T1, P1-T2, P2-T2.
- Шаги: `/start` (bootstrap + согласие + ссылка на политику), `/help`, `/settings` (offset/notify), `/tasks` (5 ближайших + inline: смена статуса, удаление), `/calendar` (статус + ссылка в Mini App), `/voice` (подсказка); проверка владельца по callback-данным (никакого доверия значениям из callback без сверки с БД).
- AC: тесты хендлеров против wiremock Bot API; чужой task_id из callback → отказ; нет падений на неизвестных командах.
- Out of scope: подтверждение голоса (P4-T5).

**P3-T3 · bot-send-queue**
- Цель: корректная исходящая отправка в пределах лимитов Bot API.
- Файлы: `src/bot/send.rs`, `tests/bot_send.rs`.
- Зависит от: P3-T1.
- Шаги: обёртка `send_message`; лимитер per-chat 1 msg/s, per-user 2/5 мин, глобально 30 msg/s; обработка 429 с `retry_after` и backoff; джиттер; идемпотентность (ключ `chat_id:dedup`); метрики отправок/429.
- AC: тесты лимитеров и 429 на моках; при 429 сообщение не теряется, а откладывается; нет busy-loop.
- Out of scope: диспетчер напоминаний (P6-T1) — но API лимитера переиспользуется им.

### P4 — Голосовой ввод

**P4-T1 · jobs-queue**
- Цель: надёжная очередь фоновых работ.
- Файлы: `src/jobs/mod.rs`, `src/jobs/queue.rs`, `src/jobs/worker.rs`, `src/bin/jobs.rs`, `tests/jobs_queue.rs`.
- Зависит от: P0-T5.
- Шаги: enqueue с `scheduled_at` и idempotency-key; claim `FOR UPDATE SKIP LOCKED` + lease + heartbeat; complete/fail; экспоненциальный retry до `max_attempts`; реестр обработчиков по `kind`; метрики depth/failed/attempts; цикл воркера с graceful shutdown.
- AC: тест «два воркера не берут одну job»; протухший lease возвращается в очередь; исчерпание попыток → `failed` + лог; задания не теряются при рестарте.
- Out of scope: конкретные обработчики.

**P4-T2 · audio-intake-storage**
- Цель: приём аудио и объектное хранилище.
- Файлы: `src/voice/intake.rs`, `src/storage/mod.rs`, `src/storage/s3.rs`, `src/http/routes/voice.rs`, `tests/audio_intake.rs`.
- Зависит от: P4-T1, P3-T1.
- Шаги: скачивание voice/audio/file из бота (`getFile`) с лимитами: ≤50 МБ, длительность ≤15 мин, допустимые MIME; ключ `audio/{user_id}/{uuid}.{ext}`; S3 (aws-sdk-s3, MinIO dev) — только приватный доступ; multipart-эндпоинт `POST /api/v1/voice` → job `voice.process`; отказ «слишком длинное» без создания записи.
- AC: тесты лимитов (файл/длительность/тип); в MinIO объект приватный; имя файла из апдейта не используется в пути (path traversal).
- Out of scope: STT (P4-T3).

**P4-T3 · stt-adapter**
- Цель: транскрибация речи за абстракцией провайдера.
- Файлы: `src/voice/stt/mod.rs`, `src/voice/stt/local.rs`, `src/voice/stt/openai.rs`, `tests/stt_adapter.rs`.
- Зависит от: P4-T1.
- **Решение D6: в v1 STT работает локально, облако не используется.** Основная реализация — локальный whisper-сервер на Mac с HTTP-интерфейсом, совместимым с OpenAI `/v1/audio/transcriptions` (адрес/порт сообщает владелец). Вторая реализация — `openai.rs` как совместимый по протоколу провайдер: годится и для внешнего OpenAI, и для Яндекс SpeechKit/GigaChat при подключении позже, без переписывания кода.
- Шаги: трейт `VoiceTranscriber { async fn transcribe(&self, audio: &[u8], mime:&str) -> Result<Transcript, SttError> }`; `local.rs` — клиент к whisper-серверу (multipart, модель/язык `ru` из конфига); `openai.rs` — тот же протокол, другой `base_url`; таймаут 60 с, 2 ретрая, метрики длительности аудио (стоимость не считается — локально её нет), классификация ошибок (`transient`/`permanent`).
- AC: тесты на httpmock-фикстурах (успех, пустой ответ, 401, 429, 500, таймаут); без запущенного whisper — тесты проходят на фикстурах; переключение провайдера конфигом.
- Приёмка координатором: реальный прогон против запущенного whisper-сервера владельца на русском голосовом сообщении.
- Out of scope: разбор текста (P4-T4).

**P4-T4 · nlp-extraction**
- Цель: из фразы — структурированные поля задачи.
- Файлы: `src/voice/extract/mod.rs`, `src/voice/extract/dates.rs`, `src/voice/extract/llm.rs`, `tests/extraction_golden.rs`.
- Зависит от: P2-T1 (схема полей), P4-T1.
- Шаги: детерминированный парсер дат (chrono: `12.10.2026 18:00`, `2026-10-12`, «завтра», «послезавтра», «через 3 дня», «в пятницу», «вечером»), таймзона из `user.time_zone_name`; LLM-извлечение по JSON-схеме (`title, due_at, remind_offset, priority, tags, confidence`); валидация результата доменными правилами; порог `confidence ≥ 0.8`, иначе `needs_review`; деградация без LLM (title = транскрипт).
- AC: golden-корпус ≥30 русских фраз → ожидаемые поля, точность ≥90%; тесты деградации/мусора/очень длинного текста; обрезание ответа по лимиту.
- Out of scope: подтверждение пользователем (P4-T5).

**P4-T5 · confirmation-flow**
- Цель: голос → подтверждённая задача.
- Файлы: `src/voice/confirm.rs`, `src/http/routes/confirmations.rs`, `tests/voice_e2e.rs`.
- Зависит от: P4-T2, P4-T3, P4-T4, P2-T2, P3-T2.
- Шаги: сохранение в `pending_confirms` (TTL 30 мин); inline-клавиатура «Создать / Изменить / Отменить»; редактирование полей (состояние диалога, повторное извлечение ≤2 раз); confirm → задача + enqueue `calendar.sync`; эндпоинты Mini App (`GET /voice/jobs/{id}`, `POST /confirmations/{id}/confirm|fields`); идемпотентность повторного confirm.
- AC: e2e-тест с fake STT+LLM+Telegram (wiremock): голос → подтверждение → задача в БД → job calendar.sync; истёкший pending удаляется; повторный confirm не создаёт второй задачи.
- Out of scope: реальные ключи провайдеров.

### P5 — Календарь

**P5-T1 · ics-core**
- Цель: корректный iCalendar-слой.
- Файлы: `src/calendar/ics.rs`, `tests/ics_roundtrip.rs`.
- Зависит от: P2-T1.
- Шаги: построение события из задачи (SUMMARY/DESCRIPTION/DTSTART/DTEND/STATUS), маркер `X-PERSONAL-PLANNER-TASK-ID`, `UID` стабильный (детерминированный от task_id); парсинг чужого ICS без падений; round-trip.
- AC: round-trip тесты; корректная обработка таймзон (UTC в ICS, локальная в UI); чужие/битые события → понятная ошибка, не паника.
- Out of scope: транспорт к провайдерам.

**P5-T2 · calendar-provider-crypto**
- Цель: единый интерфейс провайдера + шифрование учётных данных календаря.
- Файлы: `src/calendar/provider.rs`, `src/crypto/envelope.rs`, `tests/crypto_envelope.rs`.
- Зависит от: P0-T5.
- Шаги: трейт `CalendarProvider` (connect/list/put/delete/pull); AES-256-GCM envelope для `calendar_connections.config` (свой IV на запись, ключ из секрет-менеджера, ключ-ID для ротации); отсутствие секретов в логах/ошибках.
- AC: тест: в БД нет открытого текста credential; неверный ключ → контролируемая ошибка; ротация ключа (ключ-ID) сценарием.
- Out of scope: реализация провайдеров.

**P5-T3 · caldav-provider**
- Цель: iCloud/Radicale/Fastmail через CalDAV.
- Файлы: `src/calendar/caldav.rs`, `tests/caldav_integration.rs`.
- Зависит от: P5-T1, P5-T2.
- Шаги: на `minicaldav` — discovery (`PROPFIND`), листинг с ETag, PUT/DELETE события, auth email + app-specific password; обработка 412 (ETag-конфликт); интеграционный тест против локального Radicale в podman.
- AC: интеграционный тест create/update/delete/etch-конфликт; таймауты на все запросы; ошибки не раскрывают пароль.
- Out of scope: OAuth-провайдеры.

**P5-T4 · google-provider-oauth — ПЕРЕНЕСЕНО В v1.1 (решение D7)**

Причины переноса: OAuth-приложение Google в статусе Testing выдаёт `refresh_token` с истечением через 7 дней, а публикация приложения требует верификации Google для sensitive scope `calendar.events`; плюс ещё один канал трансграничной передачи данных. В v1 календарь закрывается CalDAV-провайдером (P5-T3), который покрывает iCloud владельца. Задача ниже сохранена как заготовка на v1.1 и в текущих волнах не запускается.


- Цель: Google Calendar.
- Файлы: `src/calendar/google.rs`, `src/http/routes/oauth.rs`, `tests/google_provider.rs`.
- Зависит от: P5-T1, P5-T2.
- Шаги: OAuth2 `authorization_code` (+PKCE) — URL согласия, обмен кода, сохранение/ротация `refresh_token` (шифрованно); events CRUD через REST; job `calendar.connect`; revoke при удалении подключения.
- AC: тесты на моках + ручная проверка на тестовом Google-аккаунте (родитель); ротация refresh_token обрабатывается; удаление подключения → revoke.
- Out of scope: CalDAV.

**P5-T5 · calendar-sync-worker**
- Цель: синхронизация задач и событий.
- Файлы: `src/calendar/sync.rs`, `tests/sync_conflicts.rs`.
- Зависит от: P5-T3, P5-T4, P4-T1.
- Шаги: job `calendar.sync`: pull по ETag-дельте → upsert `calendar_events`; push локальных изменений (задачи с `updated_at > last_sync_at`); правило **task-wins**; игнор событий без маркера; debounce (3 триггера/5 мин → 1 job); ретраи (5, backoff ×2) + алерт после 3 неудач; ежедневный realign.
- AC: тесты: дельта без дублей, конфликт (изменение в календаре события с маркером) → задача обновлена+уведомление, удаление задачи → событие удалено; идемпотентность (повторный sync ничего не меняет).
- Out of scope: UI.

**P5-T6 · calendar-rest-api**
- Цель: подключение календаря из Mini App.
- Файлы: `src/http/routes/calendars.rs`, `tests/calendars_api.rs`.
- Зависит от: P5-T5.
- Шаги: `POST /calendars` (провайдер + параметры), `GET /calendars` (статус, `last_sync_at`), `DELETE /calendars/{id}`, `POST /calendars/{id}/sync` (202 + job_id).
- AC: тесты; чужое подключение → 404; удаление → отмена связанных jobs и удаление событий с маркером.
- Out of scope: фронтенд-экран (P7-T4).

### P6 — Напоминания

**P6-T1 · reminders**
- Цель: напоминания в срок и без дублей.
- Файлы: `src/reminders/schedule.rs`, `src/reminders/dispatch.rs`, `tests/reminders.rs`.
- Зависит от: P3-T3, P5-T5 (enqueue sync), P4-T1.
- Шаги: создание/пересоздание job `reminder.send` при CUD задачи (`scheduled_at = max(due_at − offset, now)`, uidemp = `task_id:remind_at`); отмена при done/canceled/удалении; планировщик 30 с (`SKIP LOCKED LIMIT 20`); диспетчер через лимитер P3-T3; джиттер ±60 с; метрика глубины очереди + алерт >10k.
- AC: тест времени срабатывания (фиктивные часы); нет дублей при повторном обновлении задачи; удаление задачи → отправки нет.
- Out of scope: настройки UI (P7-T4).

### P7 — Frontend Mini App

**P7-T1 · miniapp-scaffold**
- Цель: каркас Mini App и безопасный API-клиент.
- Файлы: `web/package.json`, `web/vite.config.js`, `web/index.html`, `web/src/api.js`, `web/src/tma.js`, `web/CSP.md`.
- Зависит от: P1-T2.
- Шаги: Vite + JS (ESM) + tma.js (пин версии); API-клиент с `Authorization: Bearer tma <raw initData>`; единая обработка 401/403/422/429; CSP (без inline-скриптов); скрипт сборки статики; локальный запуск против dev-API.
- AC: сборка проходит; запрос с валидным initData в dev-режиме доходит; 401 → ре-авторизация; CSP-заголовки отдаются.
- Out of scope: экраны.

**P7-T2 · miniapp-backlog-ui**
- Цель: работа с backlog.
- Файлы: `web/src/screens/backlog/*`, `web/src/components/*`.
- Зависит от: P7-T1, P2-T2.
- Шаги: список задач (дата, заголовок, теги, приоритет), фильтры (статус/период/приоритет), поиск, карточка задачи, смена статуса, удаление с подтверждением, пустое состояние/ошибки.
- AC: ручной чек-лист на Telegram Desktop + Web + mobile (iOS/Android); нет XSS при вводе пользователя (title с `<script>`).
- Out of scope: голос, календарь.

**P7-T3 · miniapp-create-voice-ui**
- Цель: создание задачи и голосовой ввод из Mini App.
- Файлы: `web/src/screens/create/*`, `web/src/screens/voice/*`.
- Зависит от: P7-T1, P4-T5.
- Шаги: форма (заголовок, дата/время, приоритет, теги) с клиентской валидацией; запись через MediaDevices → `POST /api/v1/voice`; **fallback**: если MediaDevices недоступен → `openTelegramPage('tg://t.me/<bot>')` с подсказкой; экран подтверждения извлечённых полей (правка + confirm/cancel).
- AC: оба пути проверены (с микрофоном и без); прогресс обработки; ошибка STT показывается человеку понятно.
- Out of scope: календарь/настройки.

**P7-T4 · miniapp-calendar-settings-ui**
- Цель: подключение календаря и настройки.
- Файлы: `web/src/screens/calendar/*`, `web/src/screens/settings/*`.
- Зависит от: P7-T2, P5-T6, P8-T1 (страница политики).
- Шаги: подключение провайдера (google/caldav) с формой, статус + `last_sync_at` + «Синхронизировать», настройки напоминаний (offset/notify), ссылка на политику, удаление данных в 2 шага.
- AC: подключение CalDAV-теста проходит end-to-end; удаление данных требует подтверждения и приводит к удалению (проверка родителем).
- Out of scope: прод-деплой фронтенда (P9-T1).

### P8 — Безопасность, приватность, нагрузка

**P8-T1 · privacy-152fz**
- Цель: юридический контур и удаление данных.
- Файлы: `src/privacy/mod.rs`, `src/http/routes/privacy.rs`, `web/privacy.html`, `migrations/*_retention.sql`, `tests/deletion.rs`.
- Зависит от: P1-T2.
- Шаги: consent-поток (бот + API, `consent_at`); страница политики (публичный URL, RU); `DELETE /api/v1/me` → job `data_delete` (users/tasks/calendars/pending/audit + удаление истории чата бота); джобы ретеншна: аудио 7 д, jobs 7 д, audit 90 д; отдельная фиксация согласия на трансграничную передачу (если провайдеры вне РФ).
- AC: тест: после удаления в БД не остаётся строк пользователя (FK-каскады проверены) и объекты S3 удалены; политика отдаётся; ретеншн-джоб удаляет по TTL.
- Out of scope: деплой в РФ-облако (P9-T1).

**P8-T2 · runtime-hardening-admin**
- Цель: контейнер, сеть, админ-доступ, логи.
- Файлы: `deploy/hardening.md`, `deploy/firewall.sh`, `deploy/compose.yaml` (правки security_opt), `src/admin/*`, `src/telemetry/mask.rs`, `tests/admin_access.rs`.
- Зависит от: P0-T4, P3-T2.
- Шаги: non-root, read-only rootfs, `no-new-privileges`, drop caps, seccomp, образ по digest; egress-ограничения (блок RFC1918 + 169.254.169.254); allowlist админов из конфига + админ-эндпоинты + запись `audit_log`; маскирование PII в tracing (tg_user_id хэш/усечение, email, транскрипт — только в S3); firewall: webhook-порт только для `149.154.160.0/20`, `91.108.4.0/22`.
- AC: не-админ → 403 и запись в аудит; grep-аудит логов чист; `podman inspect` подтверждает non-root/read-only.
- Out of scope: нагрузочные тесты.

**P8-T3 · load-and-audit-tests**
- Цель: доказать масштаб и закрыть чек-лист ИБ.
- Файлы: `tests/load/*.js` (k6), `.github/workflows/security.yml`, `scripts/restore_drill.sh`, `docs/ops/runbook.md`.
- Зависит от: P8-T1, P8-T2.
- Шаги: k6-сценарии (500 RPS API, 5k VU, генератор вебхук-апдейтов); trivy-скан образа; grep-PII в CI; скрипт и прогон restore drill (pg_dump → restore → сверка); runbook (утечка токена, поддельный webhook, компрометация контейнера, отказ БД).
- AC: p95 < 1 с на 500 RPS; утечек в отчёте trivy по критичным — нет (или зафиксированный accepted-risk список); restore drill воспроизведён родителем; чек-лист §6.2 ТЗ закрыт поимённо.
- Out of scope: прод-эксплуатация.

### P9 — Прод и пилот

**P9-T1 · prod-deploy-monitoring**
- Цель: прод-стенд и наблюдаемость.
- Файлы: `deploy/prod/*`, `deploy/Caddyfile.prod`, `docs/ops/deploy.md`, `docs/ops/monitoring.md`, `deploy/prometheus/*`.
- Зависит от: P8-T3.
- Шаги: прод-хостинг (РФ-облако — §7 п.3), секреты через systemd credentials/секрет-менеджер, миграции отдельным шагом до старта новой версии, регистрация вебхука, Prometheus+Grafana, алерты (401-всплеск, глубина очередей, p95, падение синка, отсутствие апдейтов), деплой по тегу.
- AC: прод-URL по HTTPS (полная цепочка, без редиректов), `getWebhookInfo` чист, тестовый алерт доставлен, деплой и откат воспроизведены.
- Out of scope: маркетинг/онбординг пилота (делает родитель).

---

## 6. График волн (≤2 параллельно)

| Волна | Задачи | Замечание |
|---|---|---|
| W0 | P0-T1 | обязательный единоличный старт |
| W1 | P0-T2 ∥ P0-T3 | CI и миграции независимы; CI — единственный источник правды по сборке |
| W2 | P0-T4 ∥ P0-T5 | `deploy/` vs `src/` |
| W3 | P1-T1 ∥ P1-T3 | auth vs rate-limit |
| W4 | P1-T2 ∥ P2-T1 | users vs домен задач |
| W5 | P2-T2 ∥ P3-T1 | REST задач vs webhook |
| W6 | P3-T2 ∥ P4-T1 | команды vs очередь |
| W7 | P3-T3 ∥ P4-T2 | отправка vs приём аудио |
| W8 | P4-T3 ∥ P4-T4 | STT vs извлечение (разные провайдеры) |
| W9 | P4-T5 ∥ P5-T1 | сквозной голос vs ICS |
| W10 | P5-T2 ∥ P6-T1 | crypto/trait vs напоминания |
| W11 | P5-T3 ∥ P5-T4 | CalDAV vs Google |
| W12 | P5-T5 ∥ P7-T1 | sync vs каркас фронта |
| W13 | P5-T6 ∥ P7-T2 | API календаря vs backlog UI |
| W14 | P7-T3 ∥ P8-T1 | голос UI vs 152-ФЗ |
| W15 | P7-T4 ∥ P8-T2 | настройки UI vs hardening |
| W16 | P8-T3 ∥ P9-T1 | нагрузка/аудит vs прод-стенд |
| W17 | merge-gate | финальная верификация чек-листов ТЗ |

**Критический путь:** P0-T1 → P0-T3 → P0-T5 → P4-T1 → P4-T4 → P4-T5 → P5-T5 → P8-T3 → P9-T1 (9 задач последовательно). Всего 17 волн + приёмки.

**Оценка:** 33 задачи × (1 сессия сабагента + верификация родителя). При 2 параллельных — ~17–20 циклов «волна + приёмка».

---

## 7. Открытые вопросы — ЗАКРЫТЫ 03.10.2026

Все шесть вопросов решены; ответы и обоснования — в `docs/decisions.md` (D1–D10). Ниже — исходная формулировка, сохранена для истории.

- п.1 (репозиторий/remote) → **D1**: `~/projects/planner`, `sa100h/planner`, пуш по SSH.
- п.2 (STT/LLM под 152-ФЗ) → **D6**: всё локально на Mac, облако не используется.
- п.3 (прод-контур) → **D8**: прод отложен до волны P9, контур — личный инструмент.
- п.4 (масштаб) → **D8**: личный инструмент с фундаментом под масштаб.
- п.5 (локальный стенд) → **D4**: rustup/just/k6/trivy стоят, PG 18 локально, podman для стенда.
- п.6 (формат раскатки) → **D2**: kanban-доска `planner`, профиль `planner-dev`.

### Исходная формулировка (для истории)

1. **Репозиторий и remote.** Предлагаю `~/projects/planner`, GitHub `sa100h/planner` (приватный). Подтвердить имя/владельца; `gh` нет — пуш через токен из hermes dotenv.
2. **STT/LLM-провайдер под 152-ФЗ.** Варианты: (а) РФ-контур — Yandex SpeechKit / GigaChat-Speech (+ GigaChat как LLM): нет трансграничной передачи, у тебя уже есть `~/gigachat-test` и `~/giga_plugin`; (б) OpenAI Whisper + внешняя LLM: проще, но голос/текст уходят за границу → отдельное согласие + уведомление РКН. Рекомендация: абстракция (§P4-T3) с РФ-провайдером в прод, OpenAI для dev/личного контура.
3. **Прод-контур.** РФ-хостинг (Selectel/Yandex Cloud) для 152-ФЗ — согласен? Это влияет на P9-T1 и на P8-T1.
4. **Масштаб запуска.** Это публичный сервис на тысячи пользователей или личный инструмент с фундаментом под масштаб? От этого зависит объём юридического контура (уведомление РКН, регистр обработки, политика) и приоритет P8-T1.
5. **Локальный стенд.** Ставить rustup + podman-compose + Redis на эту машину (2 vCPU/3 GB), или считать рабочей средой CI и держать локально только быстрые проверки?
6. **Формат раскатки.** Kanban-доски нет — идём через `delegate_task` (волна ≤2 сабагента). Если нужна доска — создать заранее.

---

## 8. Риски декомпозиции

| Риск | Митигация |
|---|---|
| Параллельные сабагенты конфликтуют по файлам | файловая эксклюзивность + ветки `task/<ID>` + merge только родителем |
| Сабагент отчитывается «всё работает» без доказательств | протокол §4: родитель сам запускает AC-команды |
| Тяжёлая сборка Rust на 2 vCPU/3 GB (OOM/диск) | сборка в CI; локально `cargo check`; чистка `target/`; при необходимости добавить RAM/диск |
| Долгие фоновые процессы убиваются Hermes через ~15–20 мин | длинные билды — в CI или foreground с notify |
| Внешние ключи (STT/LLM/Google/iCloud) недоступны сабагенту | провайдер-абстракции + фикстуры; живые ключи — только на приёмке родителя |
| Задача крупнее одной сессии (P4-T5, P5-T5, P8-T3) | допускается частичный отчёт + добивание отдельной задачей (ID суффикс `-b`) |
| Расползание объёма (v1 растёт) | Non-Goals §2 ТЗ — обязательны; всё новое — в список v1.1 |

---

## 9. Что готовит родитель до старта сабагентов

- Подтверждение §7 (репо, провайдеры, прод-контур).
- Dev-бот у `@BotFather` (отдельный от прод) + запись токена в секреты (не в репо).
- GitHub-remote и токен для пуша; при необходимости — `gh`.
- Тестовые аккаунты: Google-проект с OAuth-клиентом + тестовый календарь; CalDAV-тест (Radicale в podman, либо iCloud app-specific password на отдельном аккаунте).
- Ключи dev-контуров STT/LLM (если выбран вариант с внешним API) с лимитом расходов.
- Заготовка `docs/tasks/` и правила приёмки (§4) в репозитории.

---

## 10. Готовый блок для первой волны (P0-T1)

```
Проект: «Планир» — персональный планировщик задач в Telegram (Rust).
ТЗ: /home/dev/reports/telegram-planner-tz.md (§4 стек, §5 модель данных).
Декомпозиция: /home/dev/reports/telegram-planner-decomposition.md (задача P0-T1).
Репозиторий: <путь из §7 п.1>, ветка task/P0-T1 от main (первый коммит — скелет).
Среда: Ubuntu 26.04, 2 vCPU / 3 GB RAM / 11 GB свободно; rustup НЕ установлен; docker НЕТ (есть podman).
Цель: создать рабочий Rust-каркас с зафиксированным стеком зависимостей.
Разрешённые файлы: Cargo.toml, Cargo.lock, rust-toolchain.toml, rustfmt.toml, clippy.toml, deny.toml, .gitignore, .env.example, README.md, justfile, src/lib.rs, src/bin/server.rs, src/bin/jobs.rs, пустые модули src/{auth,tasks,bot,voice,calendar,jobs,http,telemetry}/mod.rs.
Шаги: 1) установить rustup (без curl: скачать установщик разрешённым способом / apt-пакет) и toolchain по rust-toolchain.toml (Rust 1.85+, edition 2024); 2) git init + структура выше; 3) прописать ВСЕ зависимости и фичи из §4 ТЗ с пиннингом версий; 4) cargo check --workspace.
Запрещено: любые зависимости вне §4 ТЗ; логика/роуты; секреты в файлах; менять файлы вне списка.
Обязательно перед отчётом: cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo check --workspace && git commit.
Отчёт: docs/tasks/P0-T1.md — что сделано, точные команды и вывод, ограничения.
```

Дальнейшие волны выкладываются по мере приёмки предыдущих (содержимое блоков — из §5 + §3).
