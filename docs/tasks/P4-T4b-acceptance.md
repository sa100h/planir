# P4-T4b · приёмка работы (приёмщик) — отчёт

**ВЕРДИКТ: ПРИНЯТО** — с одной обязательной правкой перед мержем, уже названной ревьюером
(удалить `migrations/.hermes-tmp.phuT9S`). Критерии приёмки карты закрыты: 6/6 воспроизведены
своим прогоном, находки ревьюера подтверждаются 6/6.

Роль — приёмщик (третья из трёх ролей карты `t_8fba3333`). Ни исполнителю (`t_abac04e8`), ни
ревьюеру (`t_ca1240da`) не верил: собрал **свой** worktree, прогнал **свои** команды, накатил
**свою** пробу миграции на двух отдельных БД и поднял **свой** живой сервер, чтобы походить в
`/api/v1/me` клиентом со своей (независимо посчитанной) подписью `initData`. Код не правил.

- Судимая ветка: `planner/t_abac04e8-p4-t4b-me` (origin), единственный head по шаблону
  `planner/t_abac04e8-*`.
- **Принятый HEAD:** `be8baf87d01a14088f328e4a481202251352b465` (`be8baf8`).
- База сравнения: `origin/main` = `e819d6c781db25783348aea79638088598cee053`.
- Четыре коммита карты поверх `26548b2`: `eee8aeb`, `9404ed1`, `45bd132`, `be8baf8`.
- Площадка суда: `git worktree add --detach /tmp/acc-p4t4b be8baf8` (не чекаут координатора, не
  площадка исполнителя). Сборка — из этого worktree: `sqlx::migrate!` встраивает `migrations/`
  относительно `CARGO_MANIFEST_DIR`, поэтому сборка из чекаута координатора подмешала бы чужие
  миграции (это и была причина `VersionMissing(20261014000000)` у исполнителя).

## Критерии приёмки: критерий → команда → вывод → итог

| # | критерий карты | команда (моя) | вывод | итог |
| - | --- | --- | --- | --- |
| 1 | `cargo fmt --check` зелёный | `cd /tmp/acc-p4t4b && cargo fmt --check > /tmp/acc-p4t4b-fmt.log` | `FMT_EXIT=0`, размер лога `0` байт | ✅ |
| 2 | `cargo clippy --all-targets -- -D warnings` зелёный | `cargo clippy --all-targets -- -D warnings` | `CLIPPY_EXIT=0`; `Checking plannir v0.1.0 (/tmp/acc-p4t4b)` → `Finished dev profile in 11.15s`; единственный warning — future-incompat `proc-macro-error2 v2.0.1` (не наш код) | ✅ |
| 3 | `cargo test --workspace` зелёный | `cargo test --workspace > /tmp/acc-p4t4b-test.log` | `TEST_EXIT=0`; **34 набора, 461 passed / 0 failed / 0 ignored**; строк `FAILED` — 0; пропусков стенда (`пропуск`) — 0 | ✅ |
| 4 | миграция накатывается на **чистую** БД | `probe.sh` A: `createdb acc_p4t4b_clean`, затем `psql -f` всех 5 файлов по порядку | все 5 файлов `exit 0`; `tz_offset_minutes \| integer \| NO \| 180`; новый пользователь → `180` | ✅ |
| 5 | миграция накатывается на БД **с существующими пользователями** | `probe.sh` B: БД `acc_p4t4b_exist`, все миграции **кроме** новой, 2 пользователя, затем ровно файл карты | до наката колонки нет (`tz_col_before = 0`), после — обе существующие строки `(-920001, -920002)` получили `180`; `users_before = 2`; новый `-920003` → `180`; `null_tz = 0` | ✅ |
| 6 | определение колонки и её CHECK — именно как в теле карты (`integer NOT NULL DEFAULT 180`, CHECK в `-1080..=1080`) | `probe.sh` A2/A3/B3: `information_schema.columns`, `pg_constraint` | `column_name=tz_offset_minutes, data_type=integer, is_nullable=NO, column_default=180`; `users_tz_offset_minutes_not_null \| NOT NULL tz_offset_minutes`; `users_tz_offset_minutes_check \| CHECK (((tz_offset_minutes >= '-1080'::integer) AND (tz_offset_minutes <= 1080)))`; `UPDATE … = 1080` → `exit 0`, `= -1080` → `exit 0`, `= 1081` / `= -1081` → `ERROR: new row … violates check constraint "users_tz_offset_minutes_check"`, `exit 1` | ✅ |
| 7 | `/me`: GET отдаёт `tzOffsetMinutes`, PUT принимает частично | **свой** сервер `target/debug/server --bind-addr 127.0.0.1:18099` + `http_probe.py` (подпись `initData` посчитана мной вне кода проекта) | `GET` → `200 …"tzOffsetMinutes":180,"reminderOffsetMin":60`; `PUT {"tzOffsetMinutes":600}` → `200 …"tzOffsetMinutes":600`; `PUT {"reminderOffsetMin":120}` → `200 …"reminderOffsetMin":120,"tzOffsetMinutes":600` (сдвиг не сброшен); `GET` после — `"tzOffsetMinutes":-1080` (последнее записанное) | ✅ |
| 8 | вне диапазона → **422 в общей обёртке** `{"error":{…}}` | тот же живой сервер | `PUT {"tzOffsetMinutes":1081}` → `422` тело `{"error":{"code":"bad_request","message":"запрос отклонён валидацией"}}`; `PUT {"tzOffsetMinutes":-1081}` → то же; в БД после отказов осталось прежнее значение (`-1080`) — отклонённое не пишется | ✅ |
| 9 | границы принимаются | тот же живой сервер | `PUT {"tzOffsetMinutes":1080}` → `200 …"tzOffsetMinutes":1080`; `PUT {"tzOffsetMinutes":-1080}` → `200 …"tzOffsetMinutes":-1080` | ✅ |
| 10 | тест: «завтра в 9» даёт **разный UTC** при `+180` и `+600` | `grep same_phrase_different_offsets_give_different_utc /tmp/acc-p4t4b-test.log` | `voice::extract::dates::tests::same_phrase_different_offsets_give_different_utc ... ok`; рядом `voice::extract::llm::tests::phrase_due_at_reflects_parser_tz_offset ... ok` | ✅ |
| 11 | прежние тесты дат зелёные | тот же `cargo test --workspace` | набор `extraction_golden` и все `voice::extract::dates::tests::*` — `ok`, `failed` по набору 0 | ✅ |
| 12 | `Cargo.lock` не изменился, новых зависимостей нет | `git diff --stat origin/main...HEAD -- Cargo.lock Cargo.toml` | вывод пуст (файлы в диапазоне не тронуты); `grep -c chrono-tz Cargo.toml Cargo.lock` → `0` и `0` | ✅ |

Все 12 строк таблицы — мой прогон; ни одна цифра не взята из отчётов исполнителя и ревьюера.

## Артефакты и их имена

| артефакт | что внутри |
| --- | --- |
| `docs/tasks/P4-T4b-acceptance.md` | этот отчёт (относительный путь — в моём worktree `t_8fba3333`) |
| `/tmp/acc-p4t4b-fmt.log` | вывод `cargo fmt --check` (0 байт = чисто) |
| `/tmp/acc-p4t4b-clippy.log` | вывод `cargo clippy --all-targets -- -D warnings` |
| `/tmp/acc-p4t4b-test.log` | полный вывод `cargo test --workspace` (34 набора, 461 passed) |
| `/tmp/acc-p4t4b-probe/probe.sh` + `probe.log` | проба миграции на двух отдельных БД (`acc_p4t4b_clean`, `acc_p4t4b_exist`) |
| `/tmp/acc-p4t4b-probe/http_probe.py` + `http_probe.log` | живой HTTP-прогон `/api/v1/me` со своей подписью `initData` (10/10) |
| `/tmp/acc-p4t4b-probe/server.log` | журнал поднятого мной сервера (предупреждения S3/статики — не по карте) |

Самодостаточен из них только этот отчёт; логи в `/tmp` — след прогона, их вывод дословно приведён
в таблице выше.

## Находки ревьюера: подтверждаются или нет (6/6 подтверждены)

| # | находка ревьюера | моя проверка | вердикт |
| - | --- | --- | --- |
| 1 | `migrations/.hermes-tmp.phuT9S` — 0 байт, добавлен коммитом `26548b2`, в `origin/main` отсутствует, приедет в `main` при мерже | `ls -la /tmp/acc-p4t4b/migrations/.hermes-tmp.phuT9S` → `0 байт`; `git ls-tree -r origin/main \| grep -c hermes-tmp` → `0`; в `git diff --stat origin/main...HEAD` файл есть | **подтверждена**, обязательная правка перед мержем (см. ниже) |
| 2 | связка «настройка из БД → парсер» не покрыта испытанием | `grep -rn 'user_tz_offset_minutes\|run_voice_job' tests/` → пусто | **подтверждена** (низкая; регрессия «вернули константу» ни один гейт не покраснит) |
| 3 | `expect` на внешних данных + устаревший комментарий «константа» | `src/voice/extract/dates.rs:50-54`: `FixedOffset::east_opt(self.tz_offset_minutes * 60).expect("сдвиг таймзоны в ±18 ч")` под комментарием «`tz_offset_minutes * 60` всегда в ±18 часов … поэтому `expect` — константа» | **подтверждена** (низкая; через приложение недостижимо — CHECK в БД + 422 в `PUT`, но `DateParser::new` публичен) |
| 4 | числа в отчётах разной базы сравнения (11 файлов/+436 против 13/+593) | `git diff --stat origin/main...HEAD` → `13 files changed, 593 insertions(+), 32 deletions(-)` | **подтверждена** (информационно; в отчёте `docs/tasks/P4-T4b.md:13` действительно «11 файлов, +436/−32 к `26548b2`») |
| 5 | выход за список файлов — 3 тестовые фикстуры `UserProfile` по +1 строке, обоснован | `git diff --stat` содержит `src/bot/handlers/start.rs`, `src/http/routes/confirmations.rs`, `src/bot/handlers/settings.rs` по +1; Rust-литерал обязан перечислить все поля | **подтверждена**, претензий нет |
| 6 | хрупкость испытания бэкфилла: `DROP COLUMN` на общей схеме `planner` вне транзакции | `tests/db_schema.rs:317-337`: `schema_lock`, `fresh_pool`, затем `ALTER TABLE users DROP COLUMN tz_offset_minutes` и `sqlx::raw_sql(include_str!(…))` | **подтверждена** (информационно; обрыв прогона между DROP и накатом оставит общую БД без колонки до ручного восстановления) |

## Расхождения с отчётами

- **Сводка исполнителя в `metadata`:** «cargo test --workspace: 202 passed» — это только lib-набор.
  Полный прогон даёт **461 passed** (мой прогон: 461; у ревьюера 461). Расхождение подтверждаю,
  на вердикт не влияет.
- **Отчёт карты `docs/tasks/P4-T4b.md`:** «11 файлов, +436/−32 к `26548b2`» против фактических
  **13 файлов, +593/−32 к `origin/main`** — расхождение объяснимо (база сравнения и сам отчёт в
  диффе), но числа в отчёте приведены не к той базе.
- **Сводка исполнителя «stray `migrations/.hermes-tmp.phuT9S` … pre-existing and out of scope»** —
  неверно: относительно `origin/main` файл добавлен именно этой веткой (коммит `26548b2`).
  Подтверждаю формулировку ревьюера.
- В остальном мой прогон сошёлся с отчётом карты и с ревью: гейты зелёные, миграция бэкфиллит
  существующие строки в `180`, `422` приходит общей обёрткой, `Cargo.lock` не тронут, `chrono-tz`
  нет ни в `Cargo.toml`, ни в `Cargo.lock`.

## Обязательная правка перед мержем (единственная)

Удалить `migrations/.hermes-tmp.phuT9S` отдельным коммитом в ветке карты (или не переносить его при
мерже). Файл 0 байт, функционально безвреден (`sqlx-core 0.8.6` пропускает имена не по шаблону
`<VERSION>_<DESC>.sql`), но это след сторожа коммитов в дереве исходников, и он попадёт в `main`, а
`Dockerfile` копирует `migrations/`. Правку делает исполнитель/координатор — приёмщику править код
карта запрещает; на вердикт приёмки она не влияет (все критерии воспроизведены на `be8baf8`).

## Чего не смог проверить

- **Клиент Mini App.** В ветке `web/` не менялся; UI-настройки сдвига нет — карта это честно
  фиксирует («вне объёма»). Как и ревьюер, клиентскую часть не судил.
- **Связка «настройка из БД → парсер» end-to-end** (находка 2) — подтверждаю отсутствие такого
  испытания; сам проверить её извне не смог без правки кода (запрещено телом карты).
- **Разбор фразы с чужим сдвигом через живой сервер** — не гонял: голосовой путь требует S3/STT/
  LLM-провайдера (`EXTRACT_PROVIDER`, `S3_*` не сконфигурированы, в журнале предупреждения), а
  подпись и стенд под него вне объёма приёмки. Влияние сдвига на `due_at` подтверждено испытаниями
  `dates::same_phrase_different_offsets_give_different_utc` и `llm::phrase_due_at_reflects_parser_tz_offset`
  в моём прогоне.
- **Внешние сервисы CalDAV/STT и нагрузочные наборы** — гейтами карты не заявлены.
- **Поведение при смене сдвига у уже созданных задач** (пересчёт сохранённых `due_at`) — вне объёма
  карты: сдвиг применяется в момент разбора фразы.
- Независимость подтверждается тем, что пробу миграции я вела на **отдельных** БД
  (`acc_p4t4b_clean`, `acc_p4t4b_exist`), а HTTP — на **своём** сервере и **своей** подписью; в
  общей БД `planner` мой прогон оставил только трёх тестовых пользователей (`-9_000_000_001/2` из
  испытаний и `-930…` из HTTP-пробы) — как и штатные испытания карты.
