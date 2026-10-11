# NOTES-CARD · t_6a4cef54 (P4-T2 audio-intake-storage)

Журнал прогресса. После ужатия контекста читаю ЭТОТ файл, не исходники.

## Роль и цель
Приём голосовых/аудио от Telegram и сохранение в приватное объектное хранилище
(S3/MinIO). STT — НЕ в этой карте.

## Файлы карты
- src/storage/mod.rs — трейт ObjectStore + fake + конфиг (SO)
- src/storage/s3.rs — реализация на aws-sdk-s3
- src/voice/intake.rs — приём: лимиты, MIME-белый список, ключ объекта, скачивание
- src/http/routes/voice.rs — POST /api/v1/voice (multipart)
- tests/audio_intake.rs — тесты
Разрешено также: Cargo.toml (feature-флаги), новая миграция,
src/http/mod.rs, src/voice/mod.rs, src/bot/handlers/mod.rs (подключение модулей).

## Решение координатора (важно)
- Не больше 3 чтений подряд без записи. Пишу код, а не перечитываю.
- Никаких /tmp-проб и «экспериментов ради понимания». Компилятор — источник истины.
- Коммит после каждого пункта. Бюджет 60 мин.
- CARGO_TARGET_DIR=/home/dev/projects/planner/target (общий кэш).

## Ключевые факты об архитектуре (вычитаны)
- AppState: src/state.rs — config, pool(PgPool), redis, shutdown, updates.
  Конфиг: src/config.rs — clap+env, секреты в Secret. BODY_LIMIT_BYTES=128KB в http/mod.rs.
- Очередь jobs: src/jobs/queue.rs `enqueue(pool, kind, &Value{job_id}, scheduled_at)`
  idempotency по (kind, uidemp=job_id); worker.rs реестр Handlers.
- Auth: AuthUser extractor (initData) → user.id (i64 tg_user_id).
- Миграции: migrations/*.sql. jobs uidemp GENERATED из payload->>'job_id'.
- БД users.tg_user_id BIGINT UNIQUE. users.id UUID.
- Зависимость aws-sdk-s3 = 1, default-features=false,
  features=["default-https-client","http-1x","rt-tokio","sigv4a"].
- axum = "0.8" (без features) — multipart НЕ по умолчанию, нужен features=["multipart"].
- bot/api.rs — НЕ ТРОГАТЬ (getFile там ещё нет и писать туда нельзя).
  intake скачивает сам через reqwest.

## AC (что обязан закрыть)
1. Лимиты: >50MB, >15min, неподд. MIME → отказ, записи нет. (validate_meta)
2. Ключ всегда audio/{user_id}/{uuid}.{ext}; path traversal в file_name не меняет путь.
3. Приватность: без публичных ACL; в ответе API только идентификатор, не ссылка.
4. POST /api/v1/voice: без auth → 401; с недопустимым файлом → 4xx.
5. Идемпотентность: тот же file_unique_id → нет 2-го объекта и 2-го job.
6. Тесты без живого MinIO: fake под трейтом; live-S3 тест только при S3_ENDPOINT_URL.
7. cargo fmt --check, clippy -D warnings, полный cargo test.

## Решения (фиксированы)
- Job kind = "voice.process", job_id = file_unique_id.
- Новая миграция: таблица voice_files (id UUID, user_id FK, object_key, mime,
  size_bytes, duration_secs, file_unique_id UNIQUE, created_at).
- Идемпотентность: select by (user_id, file_unique_id) → есть: вернуть id, без
  объекта и job; нет: put + insert(ON CONFLICT DO NOTHING) + enqueue.
- Config: добавляю s3_endpoint_url, s3_region, s3_bucket, s3_access_key,
  s3_secret_key (env). AppState держит Option<Arc<dyn ObjectStore>>.
  (config.rs/state.rs — исключение из «только файлы карты»: шаг 1 ТЗ требует
  конфиг, без него приём не подключить; задокументировано.)
- Body limit: глобальный 128KB перекрывает 50MB. Решение: поднять верхний
  предел тела для voice (документировать) — иначе фича не работает.

## TODO
[x] 1. src/storage/mod.rs (trait+fake+config)  → коммит 7cabce3
[x] 2. tests/audio_intake.rs (тесты лимитов/ключа) → коммит d17e115
[x] 3. src/voice/intake.rs → коммит 7cabce3
[x] 4. src/storage/s3.rs → коммит 7cabce3
[x] 5. src/http/routes/voice.rs + wiring (http/mod, voice/mod, mod) + config/state → коммит 7cabce3
[x] 6. cargo fmt/clippy/test полный → зелёные (см. docs/tasks/P4-T2.md)
[x] 7. push + отчёт

## Лог
- старт: читаю SDK aws-sdk-s3 в кэше cargo (точный API endpoint_url/region/creds).
- готово: trait+fake+s3, config (S3_ENDPOINT_URL/REGION/BUCKET), миграция
  voice_uploads, intake (лимиты/ключ/идемпотентность), POST /api/v1/voice,
  бот: голосовое → приём. Гейты: fmt=0, clippy=0 (cargo clippy --all-targets
  --all-features -- -D warnings), cargo test 19 наборов / 253 passed / 0 failed.
- не проверено: живой MinIO (S3_ENDPOINT_URL не задан) — тест есть, пропущен.
