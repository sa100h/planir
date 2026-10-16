# Ревью работы P4-T4b · таймзона пользователя (миграция, /me, разбор дат) — карта `t_ca1240da`

**ВЕРДИКТ: ПРИНЯТО, с одной обязательной правкой перед мержем** (находка 1 — гигиена: посторонний
файл в `migrations/`). Критерии приёмки карты закрыты: гейты зелёные в моём прогоне, миграция
накатывается и на пустую БД, и на БД с существующими пользователями (те строки получают 180),
`/me` отдаёт и принимает `tzOffsetMinutes` с 422 вне диапазона в общей обёртке, сдвиг в разборе дат
берётся из настроек, `Cargo.lock` не изменён, `chrono-tz` не протащен.

Роль — ревьюер (вторая из трёх ролей карты). Код исполнителя не правил.

- Судимая ветка: `planner/t_abac04e8-p4-t4b-me` (origin).
- Судимый HEAD: **`be8baf87d01a14088f328e4a481202251352b465`** (`be8baf8`), база сравнения —
  `origin/main` = `e819d6c781db25783348aea79638088598cee053`.
- Площадка суда: отдельный worktree `…/cache/scratch/revp4t4b` (не чекаут координатора, не площадка
  исполнителя). Сборка — из этого worktree: `sqlx::migrate!` берёт `migrations/` относительно
  `CARGO_MANIFEST_DIR`, поэтому из чекаута координатора встраиваются чужие миграции (та самая
  причина `VersionMissing(20261014000000)` в отчёте исполнителя; пробегом подтверждаю причину).
- 4 коммита карты поверх `26548b2`: `eee8aeb`, `9404ed1`, `45bd132`, `be8baf8`.

## Состав диффа (`git diff origin/main...HEAD --stat`, 13 файлов, +593/−32)

| Файл | Что | В списке карты |
| --- | --- | --- |
| `migrations/20261014000000_users_time_zone.sql` | +23: `ADD COLUMN tz_offset_minutes INT NOT NULL DEFAULT 180 CHECK (BETWEEN -1080 AND 1080)` | да |
| `src/users/repo.rs` | +77/−5: поле в `UserProfile` и во всех `SELECT`/`RETURNING`, границы `MIN/MAX_TZ_OFFSET_MINUTES`, `update_settings_with_tz` (COALESCE), `get_tz_offset_minutes` | да |
| `src/http/routes/me.rs` | +58/−8: `tzOffsetMinutes` в `GET`, частичный приём в `PUT`, `validate_tz_offset` → 422 | да |
| `src/voice/extract/dates.rs` | +61/−11: `DEFAULT_TZ_OFFSET_MINUTES`, `DateParser::new` | да |
| `src/voice/confirm.rs` | +48/−6: `extract_fields(…, tz)`, `user_tz_offset_minutes`, вызовы в `run_voice_job` и `apply_edit` | да |
| `src/voice/extract/llm.rs` | +39/−6: тест-хелперы на `DateParser::new`, тест влияния сдвига на `due_at` | да |
| `tests/db_schema.rs` | +90: 2 испытания миграции | да |
| `tests/users_api.rs` | +69: дефолт в `GET`, 422 и частичность в `PUT` | да |
| `docs/tasks/P4-T4b.md` | +157: отчёт | да |
| `src/bot/handlers/start.rs`, `src/http/routes/confirmations.rs`, `src/bot/handlers/settings.rs` | по +1 строке в `#[cfg(test)]`-литералах `UserProfile` | **нет** (см. находку 5) |
| `migrations/.hermes-tmp.phuT9S` | 0 байт, добавлен коммитом `26548b2` | **нет** (см. находку 1) |

`Cargo.toml`, `Cargo.lock`, `web/`, `deploy/`, `.env.example`, `src/db/` — в диапазоне
`origin/main...HEAD` не тронуты (`git diff … --stat -- Cargo.lock Cargo.toml` пуст).
`chrono-tz` отсутствует и в `Cargo.toml`, и в `Cargo.lock` (grep — 0 совпадений): IANA-имена
контрабандой не протащены.

## Что проверено и каким выводом

### Гейты — мой прогон (лог `…/cache/scratch/gates-p4t4b.log`)

Окружение: `DATABASE_URL=postgres:///planner?host=/var/run/postgresql&user=planner`,
`REDIS_URL=redis://127.0.0.1:6379`, `CARGO_TARGET_DIR=/home/dev/projects/planner/target`.

| Команда | Вывод | Итог |
| --- | --- | --- |
| `cargo fmt --check` | вывод пуст → `FMT_EXIT=0` | exit 0 |
| `cargo clippy --all-targets -- -D warnings` | `CLIPPY_EXIT=0`; единственный warning — future-incompat зависимость `proc-macro-error2 v2.0.1` (не наш код) | exit 0 |
| `cargo test --workspace` | `TEST_EXIT=0`; наборов **34**: **461 passed; 0 failed; 0 ignored**, строк `test result: FAILED` — 0, пропусков стенда (`[пропуск]`) — 0 | exit 0 |

Сумма по наборам (202 lib + 0/0/0 у трёх бинарей + … ) сходится ровно в **461** — совпадает с числом
в отчёте карты. Испытания карты отмечены как пройденные поимённо:

```
tests/db_schema.rs:  users_tz_offset_column_defaults_and_check ... ok
                     users_tz_offset_migration_backfills_existing_rows ... ok
tests/users_api.rs:  put_validates_tz_offset_and_updates_partially ... ok
                     me_returns_profile_after_consent ... ok   (assert tzOffsetMinutes == 180)
lib:  users::repo::tests::tz_offset_bounds_cover_world_range ... ok
      http::routes::me::tests::tz_offset_validation_bounds ... ok
      voice::extract::dates::tests::default_offset_is_msk_and_constructor_wires_it ... ok
      voice::extract::dates::tests::same_phrase_different_offsets_give_different_utc ... ok
      voice::extract::llm::tests::phrase_due_at_reflects_parser_tz_offset ... ok
```

### Миграция — своя проба на отдельной БД (не `planner`)

Проба: `p4t4b_review` (накат миграций до P4-T4b, затем 2 пользователя, затем ровно файл карты) и
`p4t4b_review_clean` (все миграции по порядку). Ключевой вывод:

```
psql -f migrations/20261014000000_users_time_zone.sql   → ALTER TABLE
tg_user_id | tz_offset_minutes       → -777001: 180, -777002: 180   (существующие строки)
column_name       | is_nullable | column_default
tz_offset_minutes | NO          | 180
conname                        | pg_get_constraintdef
users_tz_offset_minutes_check  | CHECK (((tz_offset_minutes >= '-1080') AND (tz_offset_minutes <= 1080)))
users_tz_offset_minutes_not_null | NOT NULL tz_offset_minutes
INSERT INTO users (tg_user_id) VALUES (-777003) RETURNING tz_offset_minutes → 180
UPDATE … = 1080 → UPDATE 1;  UPDATE … = 1081 / -1081 →
  ERROR: new row for relation "users" violates check constraint "users_tz_offset_minutes_check"
чистая БД: 5 файлов миграций по порядку, все exit=0; новый пользователь → 180
```

То есть: колонка `NOT NULL DEFAULT 180`, CHECK в диапазоне, дефолт применён к существующим строкам
(бэкфилл делает `ADD COLUMN … NOT NULL DEFAULT`, а не только новые строки), значение вне диапазона
отклоняет сама БД.

### `/me` — 422 в общей обёртке, поведение как у `reminderOffsetMin`

`src/error.rs:93,114,135,208-219`: `AppError::BadRequest` → `StatusCode::UNPROCESSABLE_ENTITY`,
код `"bad_request"`, тело `{"error": {"code", "message"}}`; подробный текст («ожидается целое в
-1080..=1080, получено …») в ответ не попадает и уходит только в журнал — ровно как у
`reminderOffsetMin` (`src/http/routes/me.rs:126-149`, рядом с `validate_offset`). Сходится с
испытаниями `put_validates_tz_offset_and_updates_partially` (422 + `code == "bad_request"` +
значение не записано) и `tz_offset_validation_bounds`.

### Разбор дат

`src/voice/confirm.rs:665` строит `DateParser::new(Utc::now(), tz_offset_minutes)`, значение берёт
`user_tz_offset_minutes` (`confirm.rs:682`) из `users.tz_offset_minutes` (`repo.rs:215`,
`SELECT tz_offset_minutes … WHERE id = $1` — bind), фоллбек на `DEFAULT_TZ_OFFSET_MINUTES = 180`
только при отсутствии строки/сбое чтения. Оба входа пайплайна закрыты: `run_voice_job`
(`confirm.rs:826`) и `apply_edit` (`confirm.rs:573`) — в том числе пересчёт после правки
формулировки. Разный сдвиг даёт разный UTC: `same_phrase_different_offsets_give_different_utc`
(+180 → 06:00Z, +600 → 23:00Z) и `phrase_due_at_reflects_parser_tz_offset` (через LLM-слой).

### Инварианты репозитория

- SQL — только статические литералы и bind-параметры; сборки запросов строкой в диффе нет
  (`format!` рядом с SQL отсутствует), значения через `.bind(...)`.
- Секретов в коде нет; новых журнальных строк — одна (`tracing::warn!` со сбоем чтения настройки),
  PII в неё не попадает.
- `#[ignore]`, `--no-verify`, отключение линтов — не встречаются (совпадения — только упоминания в
  комментариях «запрещено»).
- `update_settings(...)` сохранён обёрткой над `update_settings_with_tz(...)` — существующие вызовы
  бота не сломаны (`notify_enabled`-запросы бота сдвиг не читают и не пишут).

## Находки

1. **Посторонний файл в `migrations/` — обязательная правка перед мержем** ·
   `migrations/.hermes-tmp.phuT9S:1` (0 байт). Добавлен коммитом `26548b2` («сторож коммитов
   t_abac04e8: WIP…», `1 file changed, 0 insertions`), то есть в `origin/main` его нет
   (`git ls-tree -r origin/main | grep -c hermes-tmp` → 0), а в ветке карты — есть. Почему важно:
   он приедет в `main` вместе с мержем и попадёт в контекст сборки образа (`Dockerfile` копирует
   `migrations/`); `AGENTS.md` запрещает держать пробы и черновики в дереве исходников, а этот файл
   — ровно тот самый след сторожа. Функционально сейчас безвреден: sqlx-core 0.8.6 молча
   пропускает имена, не подходящие под `<VERSION>_<DESC>.sql`
   (`~/.cargo/registry/src/…/sqlx-core-0.8.6/src/migrate/source.rs:97-102`), поэтому гейты зелёные и
   ложных миграций не появляется. Что сделать: удалить файл отдельным коммитом в ветке карты (или не
   переносить его при мерже) и поправить формулировку в сводке исполнителя — «pre-existing and out of
   scope» неверно: относительно `origin/main` это добавление именно этой ветки.

2. **Низкая: не покрыта связка «настройка из БД → парсер»** · `src/voice/confirm.rs:682-690`.
   Критерий 5 подтверждён чтением кода и испытаниями `DateParser`/LLM-слоя, но ни одно испытание не
   утверждает, что сдвиг пришёл из `users`: `grep -rn "run_voice_job\|extract_fields\|user_tz_offset_minutes" tests/`
   даёт пусто, e2e-поток (`tests/voice_e2e.rs`) через функцию проходит, но значение не проверяет.
   Почему важно: регрессия «вернули константу в `extract_fields`» не покраснеет ни на одном гейте.
   Что сделать (не блокирует): испытание, где `PUT /me` ставит `+600`, а срок фразы отличается от
   `+180` (в `tests/voice_e2e.rs` или `tests/users_api.rs`), либо вынести выбор сдвига в чистую
   функцию и покрыть её.

3. **Низкая: `expect` на внешних данных + устаревший комментарий** ·
   `src/voice/extract/dates.rs:50-54`. Строки «`tz_offset_minutes * 60` всегда в ±18 часов …,
   поэтому `expect` — константа» были верны, пока сдвиг был константой P4-T4; теперь значение
   приходит из БД и из `PUT /me`. Паника через приложение недостижима (CHECK `-1080..=1080` в БД +
   422 в `me.rs`; пробовал — БД отклоняет 1081 и −1081), но `DateParser::new` публичен и диапазон не
   проверяет, то есть `expect` стоит на внешних данных (прямой запрет `AGENTS.md`), а
   `self.tz_offset_minutes * 60` на `i32::MAX` переполняется. Что сделать (не блокирует): либо
   заменить `expect` на безопасный фоллбек (`east_opt(...).unwrap_or_else(|| FixedOffset::east_opt(0)…)`),
   либо переписать комментарий под реальный инвариант (CHECK в БД + проверка в `PUT`), а не
   «константа».

4. **Информационно: числа в отчётах и сводках разной базы сравнения** ·
   `docs/tasks/P4-T4b.md:13-25` («11 файлов, +436/−32 к `26548b2`») против фактических 13 файлов,
   +593/−32 к `origin/main` (добавляются сам отчёт и файл из находки 1). Сводка исполнителя в
   `metadata` говорит «cargo test --workspace: 202 passed» — это только lib-набор, полный прогон
   даёт **461** (мой прогон совпал с отчётом). Что сделать: при докладе координатору называть 461 и
   базу сравнения, иначе цифры не сойдутся с приёмкой.

5. **Информационно: выход за список файлов, считаю обоснованным** · `src/bot/handlers/start.rs:167`,
   `src/http/routes/confirmations.rs:326`, `src/bot/handlers/settings.rs:194` — по одной строке
   `tz_offset_minutes: 180` в `#[cfg(test)]`-литералах `UserProfile`. Rust-литерал обязан перечислить
   все поля, поэтому без этих правок ветка не компилируется; изменена только тестовая фикстура,
   логика не затронута, в отчёте карты они названы честно (тот же след, что давал
   `cross_border_consent_at` в P8-T1). Претензий нет, отдельной карты не требуется.

6. **Информационно: хрупкость испытания бэкфилла** · `tests/db_schema.rs:288-333`
   (`users_tz_offset_migration_backfills_existing_rows`) снимает колонку с общей схемы `planner` и
   накатывает `raw_sql` файла миграции. Если прогон оборвётся между `DROP COLUMN` и накатом (или
   упадёт соединение), общая БД останется без `tz_offset_minutes`, и последующие прогоны наборов
   (`users_api`, `admin_access`) будут красными до ручного восстановления. Почему важно: это
   единственное испытание файла, которое ломает схему не через `fresh_pool`. Что сделать
   (не блокирует): выполнять DDL в транзакции с откатом (PostgreSQL поддерживает транзакционный DDL)
   или завести под пробу отдельную БД/схему.

## Чего не удалось проверить

- **Клиент Mini App.** В ветке `web/` не менялся; поле `tzOffsetMinutes` в ответе `/me` есть, но
  UI-настройка сдвига — вне карты (отчёт это честно фиксирует). Ревью клиентской части не делал.
- **Внешние сервисы.** Наборы, которым нужен CalDAV/STT-стенд или большие нагрузки, гейтом карты и не
  заявлены; в моём прогоне все 34 набора шли против живого локального стенда (PostgreSQL отвечает,
  Redis на 6379 открыт), поэтому «N passed; 0 ignored» — это полный прогон, а не частичный.
- **Соответствие §4 ТЗ и достаточность числового сдвига без IANA-имён** — вопрос координатора
  (карта это явно вынесла «вне объёма»); ревью технической части на него не отвечает.
- Долговременность поведения при смене сдвига у уже созданных задач (пересчёт сохранённых `due_at`)
  — вне объёма карты: сдвиг применяется в момент разбора фразы, сохранённые сроки не пересчитываются.
  Не дефект, но стоит держать в голове при появлении правки настроек «задним числом».
