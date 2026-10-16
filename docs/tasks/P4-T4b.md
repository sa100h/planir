# P4-T4b · users-time-zone — отчёт

**Статус:** выполнена. Ветка `planner/t_abac04e8-p4-t4b-me`, площадка
`/home/dev/projects/planner/.worktrees/t_abac04e8`, база — WIP-коммит `26548b2`.
Первый (кодовый) коммит — `eee8aeb`; отчёт зафиксирован следующим коммитом.

**Что закрывает карта.** Закрывает «незакрытое» из отчёта P4-T4: там было честно
записано «колонки таймзоны в БД нет — парсер работает с `tz_offset_minutes`
(дефолт +180)». Здесь колонка появляется, `/me` ею управляет, а разбор сроков
берёт её из настроек пользователя. IANA-имена и летнее время (крейт
`chrono-tz`) — **вне карты**, числовой сдвиг остаётся.

## Изменённые файлы (11 файлов, +436 / −32 к `26548b2`)

| файл | что |
| --- | --- |
| `migrations/20261014000000_users_time_zone.sql` | **новый**: `users.tz_offset_minutes INT NOT NULL DEFAULT 180 CHECK (-1080..=1080)` |
| `src/users/repo.rs` | поле `tz_offset_minutes` в `UserProfile`, во всех `SELECT`/`RETURNING`; границы `MIN/MAX_TZ_OFFSET_MINUTES`; `update_settings_with_tz` (частичное, `COALESCE`); `get_tz_offset_minutes` |
| `src/http/routes/me.rs` | `PUT /api/v1/me` принимает `tzOffsetMinutes` частично; вне диапазона → 422; `GET` отдаёт поле (через `UserProfile`) |
| `src/voice/extract/dates.rs` | `DEFAULT_TZ_OFFSET_MINUTES = 180` + `DateParser::new(now, tz_offset_minutes)` |
| `src/voice/confirm.rs` | `extract_fields` принимает сдвиг; `user_tz_offset_minutes` читает настройку, фоллбек — дефолт; зовут `run_voice_job` и `apply_edit` |
| `src/voice/extract/llm.rs` | тест-хелперы на `DateParser::new`; тест сквозного влияния сдвига на `due_at` |
| `tests/db_schema.rs` | миграция на чистой БД и на БД с пользователями |
| `tests/users_api.rs` | дефолт `+180` в `/me`; `PUT` с невалидным сдвигом → 422; частичное обновление |
| `src/bot/handlers/start.rs`, `src/http/routes/confirmations.rs`, `src/bot/handlers/settings.rs` | **вынужденно**: по 1 строке в тестовых литералах `UserProfile` (см. ниже) |

`Cargo.toml`/`Cargo.lock` **не менялись** — новых зависимостей нет.

## Что сделано по шагам ТЗ

1. **Миграция.** `ALTER TABLE users ADD COLUMN tz_offset_minutes INT NOT NULL
   DEFAULT 180 CHECK (tz_offset_minutes BETWEEN -1080 AND 1080)`. `-1080..=1080`
   минут = −18:00..=+18:00 — мировой диапазон поясов и ровно диапазон
   `FixedOffset::east_opt` (парсер вне него не выйдет). `NOT NULL DEFAULT 180`
   — существующие строки получают MSK, NULL парсеру разбирать не нужно.
2. **`repo.rs`.** `UserProfile` расширен полем `tz_offset_minutes` (camelCase
   `tzOffsetMinutes`), поле добавлено во все `SELECT`/`RETURNING`. Значения — только
   bind-параметры, сборки SQL строкой нет. Существующие вызовы не сломаны:
   `update_settings(...)` сохранён как обёртка над новым
   `update_settings_with_tz(..., tz_offset_minutes)` (ею пользуется бот настроек,
   которому сдвиг не нужен). Добавлен `get_tz_offset_minutes(pool, user_id) ->
   Option<i32>` (штатно `Some`, `None` — фоллбек).
3. **`me.rs`.** `GET /api/v1/me` отдаёт `tzOffsetMinutes` (поле `UserProfile`);
   `PUT` принимает его частично (`Option<i32>`, `COALESCE`), значение вне
   −1080..=1080 → 422 в общей обёртке `{"error": {"code": "bad_request", ...}}` —
   ровно как `reminderOffsetMin` (`validate_tz_offset` рядом с `validate_offset`).
4. **`dates.rs` / `confirm.rs` / `llm.rs`.** Сдвиг берётся из настроек
   пользователя: `confirm::user_tz_offset_minutes` читает
   `users.tz_offset_minutes` и передаёт в `extract_fields`, тот ставит
   `DateParser::new(Utc::now(), tz_offset_minutes)`. Константа
   `DEFAULT_TZ_OFFSET_MINUTES` (180) осталась дефолтом — теперь определена рядом
   с парсером и переизлучена из `confirm` (`pub use`), чтобы прежний путь имени
   сохранился; на неё падает разбор, если настройки нет или её не удалось
   прочитать (сбой виден в журнале, фраза всё равно разбирается). `llm.rs` —
   вызывающий: тест-хелперы на `DateParser::new`, модель по-прежнему дат не
   переопределяет.
5. **Тесты** — см. ниже.
6. **Вне карты.** IANA-имена и летнее время (крейт `chrono-tz`) не добавлялись;
   `chrono-tz` в `Cargo.toml` не вносился.

## Команды приёмки и их вывод (дословно)

```bash
export CARGO_TARGET_DIR=/home/dev/projects/planner/target
export DATABASE_URL='postgres:///planner?host=/var/run/postgresql&user=planner'
export REDIS_URL='redis://127.0.0.1:6379'

cargo fmt --check
# FMT_EXIT=0 (вывод пуст)

cargo clippy --all-targets -- -D warnings
# CLIPPY_EXIT=0

cargo clippy --all-targets --all-features -- -D warnings
# CLIPPY_EXIT=0  (и с --all-features)

cargo test --workspace
# весь вывод — /tmp/p4t4b-final-test.log
# 461 passed; 0 failed; 0 ignored; 0 filtered out   ← суммарно по всем бинарям
# пропусков стенда: 0  (grep -c '\[пропуск\]' = 0)
```

Числа по значимым бинарям:

| бинарь | результат |
| --- | --- |
| lib (unittests) | `ok. 202 passed; 0 failed` |
| `tests/db_schema.rs` | `ok. 5 passed; 0 failed` (в т.ч. 2 новых) |
| `tests/users_api.rs` | `ok. 8 passed; 0 failed` (в т.ч. 1 новый) |
| `tests/extraction_golden.rs` | `ok. 12 passed; 0 failed` (прежние тесты дат зелёные) |

Живой стенд был доступен: PostgreSQL — `pg_isready` отвечает
(`/var/run/postgresql:5432 accepting connections`), Redis — `PING`/`+PONG` на
`127.0.0.1:6379`. Поэтому пропусков `[пропуск]` в прогоне нет.

## Добавленные тесты и их имена

Требование 5 покрыто так:

| требование | тест |
| --- | --- |
| миграция на чистую БД | `tests/db_schema.rs::users_tz_offset_column_defaults_and_check` |
| миграция на БД с существующими пользователями | `tests/db_schema.rs::users_tz_offset_migration_backfills_existing_rows` |
| `PUT` с невалидным сдвигом → 422 | `tests/users_api.rs::put_validates_tz_offset_and_updates_partially` |
| «завтра в 9» даёт разный UTC при +180 и +600 | `src/voice/extract/dates.rs::same_phrase_different_offsets_give_different_utc` |
| дефолт 180 и связка через конструктор | `src/voice/extract/dates.rs::default_offset_is_msk_and_constructor_wires_it` |
| сдвиг доходит до `due_at` через LLM-слой | `src/voice/extract/llm.rs::phrase_due_at_reflects_parser_tz_offset` |
| границы 422 без БД | `src/http/routes/me.rs::tz_offset_validation_bounds` |
| границы константы ±1080 | `src/users/repo.rs::tz_offset_bounds_cover_world_range` |

Расширены существующие: `me::partial_body_deserializes_camel_case`
(`tzOffsetMinutes`), `repo::profile_is_serialized_in_camel_case` (ключ
`tzOffsetMinutes`), `users_api::me_returns_profile_after_consent` (дефолт `+180`).

`users_tz_offset_migration_backfills_existing_rows` устроен так: схема уже
накатана, в `users` кладётся строка, колонка `tz_offset_minutes` снимается и
накатывается ровно файл миграции карты (`include_str!`) на **непустую** таблицу;
проверяется, что существующая строка получила `+180`, а CHECK восстановился.
Это тот самый накат на БД с данными (миграция `ADD COLUMN ... NOT NULL DEFAULT`
бэкфиллит строки дефолтом).

## Вынужденные правки вне списка файлов карты (честно)

Карта запрещала правки вне `migrations/…users_time_zone.sql`, `src/users/repo.rs`,
`src/http/routes/me.rs`, `src/voice/extract/dates.rs`, `src/voice/confirm.rs`,
`src/voice/extract/llm.rs`, `tests/*`, `docs/tasks/P4-T4b.md`.

Добавление публичного поля в `UserProfile` **невозможно** без правки мест, где
структура собирается литералом: в Rust литерал обязан перечислить все поля.
Кроме `repo.rs` (в списке) и `me.rs` (в списке) такие литералы нашлись в трёх
**тестовых** фикстурах вне списка:

- `src/bot/handlers/start.rs` (в `mod tests`),
- `src/http/routes/confirmations.rs` (в `mod tests`),
- `src/bot/handlers/settings.rs` (в `mod tests`).

В каждую добавлена одна строка `tz_offset_minutes: 180,` (тесты компилируются
только с ней). Это тот же вынужденный след от нового поля, что задокументировал
отчёт P8-T1 (там добавление `cross_border_consent_at` тоже трогало конструкторы в
`me.rs`, `start.rs`, `settings.rs`, `confirmations.rs`). Логика этих файлов не
менялась — правки только в `#[cfg(test)]`.

## Что честно не закрыто

- **IANA-имена и летнее время** (`chrono-tz`) не заведены — по ТЗ карты это
  «вне карты». Сдвиг фиксированный (`-1080..=1080` минут), переход на летнее
  время пользователь задаёт сменой числа сам.
- **`PUT /api/v1/me` не принимает IANA-имя** (`Europe/Moscow`) — только число
  минут, как `tzOffsetMinutes`.
- **Отдельного «профиля под сдвиг» в боте нет**: настройка доступна через
  Mini App (`PUT /api/v1/me`); текстовый бот её не выставляет.
- **Правки трёх тестовых фикстур вне списка файлов карты** — см. раздел выше;
  это вынуждено (компиляция) и вынесено координатору на решение.
- Поведение самого парсера для относительных дат при больших положительных
  сдвигах не менялось: «завтра» при `+600` и `now=09:00Z` даёт `2026-10-11T23:00Z`
  (проверено тестом) — это **достижение** UTC-момента по местному календарю, а не
  новая логика карты.
