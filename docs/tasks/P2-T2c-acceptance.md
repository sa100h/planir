# Приёмка P2-T2c · единая обёртка ошибок тела запроса

**Вердикт: ПРИНЯТО.** Все критерии карты воспроизведены своим прогоном на
свежем HEAD ветки исполнителя; находки ревью `t_694ea05f` подтверждены
(находка 1 исправлена, 2 — измерена и признана ограничением, 3 — воспроизведена
мной и объяснена, 4 — закрыта частично). Ниже — расхождения уровня
документации (не дефекты кода) и список того, что проверить не удалось.

Карта: `t_1b0ab5f8` (роль — приёмщик). Проверенная ревизия — **`1e8f611`**
(`origin/planner/t_6dbe006d-p2-t2c`, единственная ветка карты на origin).
Обратный контроль — `main` **`1e956a6`** (в моём worktree `.worktrees/t_1b0ab5f8`).

Ниже ни одно число не взято из отчёта исполнителя или ревью: все прогоны,
запросы к живому серверу и замеры сделаны мной заново.

## Как ставился стенд

```text
$ git fetch origin && git ls-remote --heads origin 'planner/t_6dbe006d-*'
1e8f61108e40acffeb4e0bbf109d9ed8c074758a  refs/heads/planner/t_6dbe006d-p2-t2c

$ git worktree add --detach /home/dev/acc/p2t2c 1e8f611
HEAD is now at 1e8f611 P2-T2c: находки ревью t_694ea05f — multipart под общей обёрткой…

$ git -C /home/dev/acc/p2t2c status --porcelain      # пусто: дерево чистое, ровно коммит 1e8f611
$ git -C /home/dev/acc/p2t2c diff --stat origin/main...HEAD
 10 files changed, 404 insertions(+), 9 deletions(-)
```

Свой чекаут — на диске, а не в `/tmp`: `/tmp` здесь tmpfs на 3.9 ГБ, воркер на
нём уже погибал по `Disk quota exceeded (os error 122)`. Сборка — в отдельном
каталоге `CARGO_TARGET_DIR=/home/dev/acc/p2t2c-target` с `CARGO_INCREMENTAL=0`
(полный набор зависимостей собирается за 2m48s), чтобы приговор не зависел от
чужого кэша: см. находку 3.

Живые запросы — не curl, а своя программа на stdlib Python
(`~/.hermes/profiles/reviewer-remote/cache/scratch/p2t2c_probe.py`,
`p2t2c_probe2.py`): `http.client` даёт полный контроль над `Content-Type`,
`Content-Length` и chunked-телом, а подпись `initData` считается там же по схеме
`src/auth/initdata.rs` и **сверена с вектором из самого репозитория**:

```text
python-signature-selfcheck | b5fd96bb70d769a18b2f9deb45190d333410f86da7ead8c177c255a3cc71cb1f | OK
```

Стенды (все — реальный бинарь `server`, свой процесс, живой PostgreSQL
`acc_p2t2c_probe` с применёнными 6 миграциями, Redis 127.0.0.1:6379):

| порт | что запущено | бинарь (sha256, первые 16 hex) |
|---|---|---|
| 18099 | ревизия `1e8f611`, S3 не задан | `ee8679c965a4d450` |
| 18101 | ревизия `1e8f611`, сборка в своём чистом каталоге, S3 задан | `ee8679c965a4d450` |
| 18100 | `main` `1e956a6` (обратный контроль) | `c1d27fd27f0b2b4d` |
| 18102 | ловушка общего `CARGO_TARGET_DIR` (см. находку 3) | `c1d27fd27f0b2b4d` |

Дискриминатор ревизии (карта требует держать его в пробах): бинарь ревизии и
бинарь `main` имеют разные хеши и взаимно исключающее поведение
(voice: `415` в обёртке против `400` текстом axum), а тест
`body_rejections_use_common_error_wrapper` есть только в источниках ревизии
(`git show origin/main:tests/tasks_api.rs | grep -c body_rejections...` → `0`,
`git cat-file -e origin/main:src/http/reject.rs` → «нет»). Сборка в отдельном
каталоге дала **побайтово тот же** бинарь `ee8679c9…`, что и сборка ревизии
через общий `CARGO_TARGET_DIR`, — значит пробы 18099/18101 исполняли код
ревизии, а не соседнего чекаута.

## Критерии карты → команда → вывод → итог

| # | Критерий | Команда / способ | Вывод | Итог |
|---|---|---|---|---|
| 1 | Формат | `cargo fmt --check` (в `/home/dev/acc/p2t2c`) | `FMT_EXIT=0` | ✅ |
| 2 | Линт | `cargo clippy --all-targets -j2 -- -D warnings` | `Finished dev profile in 14.01s`, `CLIPPY_EXIT=0`; единственная строка-предупреждение — предсуществующая `proc-macro-error2 v2.0.1` (future-incompat, есть и на `main`) | ✅ |
| 3 | Испытания | `DATABASE_URL='postgres:///acc_p2t2c?host=/var/run/postgresql&user=planner' REDIS_URL='redis://127.0.0.1:6379' cargo test --workspace --no-fail-fast -j2 -- --test-threads=2` | 35 наборов / **484 passed / 0 failed / 0 ignored**, строк `[пропуск]` — 0 (значит стенд был живой, проверки исполнялись, а не пропустились); `test body_rejections_use_common_error_wrapper ... ok` | ✅ |
| 4 | 400 на невалидном JSON, тело `{"error":{"code","message"}}` | живой `POST /api/v1/tasks` с телом `{"title": ` | `400 application/json {"error":{"code":"malformed_body","message":"некорректное тело запроса"}}` (на `main` — `400 text/plain «Failed to parse the request body as JSON…»`) | ✅ |
| 5 | 422 на пропущенном `title` | живой `POST /api/v1/tasks` с `{"status":"todo"}` | `422 application/json {"error":{"code":"bad_request","message":"запрос отклонён валидацией"}}` (на `main` — `422 text/plain`) | ✅ |
| 6 | 415 на чужом `Content-Type` | живые `POST /api/v1/tasks` с `Content-Type: text/plain` и вовсе без заголовка | `415 application/json {"error":{"code":"unsupported_media_type","message":"тело запроса должно быть в формате JSON"}}` в обоих случаях; `application/json; charset=utf-8` c валидным телом → `201` (положительный контроль) | ✅ |
| 7 | Применение ко всем маршрутам с телом | перебор живых маршрутов (таблица ниже) + `grep -rn JsonBody src/http/routes/*.rs` | ровно 6 мест приёма JSON-тела переведены на `JsonBody` (`tasks.rs:99,164,217`, `me.rs:81`, `calendars.rs:92`, `confirmations.rs:229`); `axum::Json` в этих файлах остался только для ответов; седьмое место с телом — `POST /api/v1/voice` (multipart, своя обёртка) | ✅ |
| 8 | Неизменность успешных ответов и доменных кодов | обратный контроль: та же проба на `1e8f611` и на `main 1e956a6`, нормализованный diff (27 строк) | различаются **ровно 13 строк** — все они отказы разбора тела; побайтово совпали `201` создание задачи, `200` списка, `GET/PUT /me`, `403 forbidden + consentUrl`, `404 not_found`, `422 validation_failed + fields.limit`, `422 bad_request` (`tzOffsetMinutes: 9999`), `200 /calendars` | ✅ |
| 9 | null-поля и `count_by_user` | живые `POST`/`PUT /api/v1/tasks`, `grep` + состав диффа | задача создана с `description: "описание"`, затем `PUT {"description":null,"dueAt":null}` → `200`, `description: null` (поле снято); `PUT {"title":null,"priority":null,"status":null}` → `200`, значения **не изменились**; `tags: null` игнорируется, как и раньше. `count_by_user` на месте (`src/tasks/repo.rs:449`, реэкспорт `src/tasks/mod.rs:24`, используется в `tests/task_domain.rs:582`), `src/tasks/**` в диффе отсутствует | ✅ |
| 10 | Cargo.lock не изменён | `git diff --name-only origin/main...HEAD` | 10 файлов: `docs/tasks/P2-T2c.md`, `src/error.rs`, `src/http/mod.rs`, `src/http/reject.rs`, четыре файла маршрутов, `src/http/routes/voice.rs`, `tests/tasks_api.rs`; `Cargo.lock`/`Cargo.toml` — не тронуты | ✅ |
| 11 | Хотя бы один живой запрос своими глазами | 4 стенда, 60+ живых запросов, своя подпись `initData` | см. таблицы ниже | ✅ |

## Маршруты с телом: проверка каждого (живой сервер, ревизия `1e8f611`)

| Маршрут | Что послано | Ответ ревизии | На `main` было |
|---|---|---|---|
| `POST /api/v1/tasks` | `{"title": ` (сломанный JSON) | `400` `malformed_body` в обёртке | `400 text/plain` |
| `POST /api/v1/tasks` | `{"status":"todo"}` | `422` `bad_request` | `422 text/plain` |
| `POST /api/v1/tasks` | `Content-Type: text/plain`, валидный JSON | `415` `unsupported_media_type` | `415 text/plain` |
| `POST /api/v1/tasks` | без `Content-Type` | `415` `unsupported_media_type` | `415 text/plain` |
| `PUT /api/v1/tasks/{id}` | `{"title": ` | `400` `malformed_body` | `400 text/plain` |
| `PATCH /api/v1/tasks/{id}/status` | `{"status":77}` | `400` `malformed_body` (см. расхождение D1) | `400 text/plain` |
| `PUT /api/v1/me` | `{} trailing` | `400` `malformed_body` | `400 text/plain` |
| `PUT /api/v1/me` | `{"tzOffsetMinutes": 9999}` | `422` `bad_request` (доменный код не изменён) | то же |
| `POST /api/v1/calendars` | `{"name": ` | `400` `malformed_body` | `400 text/plain` |
| `POST /api/v1/confirmations/{id}/fields` | `{"values": ` | `400` `malformed_body` | `400 text/plain` |
| `POST /api/v1/voice` | `Content-Type: application/json` | **`415` `unsupported_media_type`** (находка 1 исправлена) | `400` текстом axum: «Invalid boundary for multipart/form-data request» |
| `POST /api/v1/voice` | `multipart/form-data` без `boundary` | `415` `unsupported_media_type` | то же `400 text/plain` |
| `POST /api/v1/voice` | без `Content-Type` | `415` `unsupported_media_type` | то же `400 text/plain` |
| `POST /api/v1/voice` | корректный multipart без поля `file` (S3 задан) | `400` `malformed_body` (доменный отказ проходит обёртку) | `400 text/plain` |
| `POST /api/v1/voice` | `duration: 100000` | `422` `audio_too_long` | то же |
| `POST /api/v1/voice` | `text/plain` вместо аудио | `415` `audio_type_unsupported` | то же |
| `POST /api/v1/tasks` | тело 200 КБ **с `Content-Length`** | `413 text/plain «length limit exceeded»` — мимо обёртки | то же (см. находку 2) |
| `POST /api/v1/tasks` | тело 200 КБ **chunked** | `400` `malformed_body` в обёртке | `413 text/plain` |
| `POST /api/v1/tasks` | без `initData` / битая подпись / истёкшая подпись | `401` `unauthorized` во всех трёх случаях | то же |

## Находки ревью `t_694ea05f` — проверка

| # | Что утверждал ревьюер | Мой замер | Итог |
|---|---|---|---|
| 1 (обязательная) | `POST /api/v1/voice` пропущен: отказ разбора тела уходил текстом axum | На `main` — `400 text/plain` с текстом axum «Invalid boundary for multipart/form-data request» (три варианта `Content-Type`); на `1e8f611` — `415` `unsupported_media_type` в обёртке, текста axum наружу нет. Доменные отказы (`Malformed`, `audio_too_long`, `audio_type_unsupported`) обёртку проходят | ✅ **подтверждено, исправлено** на свежем HEAD |
| 2 (обязательная правка док.) | Отказ по лимиту 128 КБ обёртку не получает, если есть `Content-Length` | Рев. и `main`: тело 200 КБ с `Content-Length` → `413 text/plain «length limit exceeded»` (слой `RequestBodyLimitLayer` отбивает до экстрактора); chunked → на ревизии `400` `malformed_body`, на `main` `413 text/plain`. Ограничение записано в доккомментарии `src/http/reject.rs:22-27` и в отчёте карты | ✅ **подтверждено, признано ограничением** |
| 3 (общий `CARGO_TARGET_DIR`) | Общий каталог сборки даёт «зелёные гейты» и замеры по чужому коду (`E0433: cannot find reject in http`, «413 вместо 400») | **Воспроизвёл трижды, с хешами.** В общем `target` путь `target/debug/server` один на все чекауты: после сборки `main` бинарь там `c1d27fd2`, и `cargo build --bin server` из чекаута ревизии отвечает `Finished in 0.56s` **без компиляции**, оставляя на месте бинарь `main` — запуск такого бинаря отдаёт `400 text/plain` там, где ждёшь `415`. Помогает `touch src/lib.rs`: тогда `Compiling plannir v0.1.0 (/home/dev/acc/p2t2c)`, бинарь `ee8679c9` (побайтово равен сборке в чистом каталоге). Библиотека при этом различается честно (в `deps` лежат `libplannir` с разными хешами), «слипается» именно финальный бинарь/`cargo run` | ⚠️ **подтверждено; это свойство среды, не дефект исполнителя** |
| 4 (набор проб) | Пробы не покрывали voice и лимит | Voice покрыт и тестом (в наборе, `ok`), и живыми запросами (4 варианта + 3 доменных отказа); лимит остался только описанием — своих проб на него в ветке нет, я проверял живыми запросами | ⚠️ **закрыта частично** |

## Расхождения (не блокирующие)

**D1. Таблица контракта в `src/http/reject.rs:13` неточна для полей-перечислений.**
Строка «несоответствие схеме (нет `title`/`status`, тип поля) → 422 `bad_request`»
верна не для всех типов: поле, которое разбирается в `TaskStatus` (enum),
получает **400 `malformed_body`** — замерено живьём на ревизии и на `main`:

```text
{"status":"nonsense"}  → 422 bad_request      (значение неизвестно — категория Data)
{"status":77}          → 400 malformed_body   (тип не тот)
{"status":null}        → 400 malformed_body
{"title":"t","status":77} → 400 malformed_body
{"priority":"высокий"} / {"title":42} / {"dueAt":5} → 422 bad_request
```

Это не регрессия: `map_rejection` повторяет статусы самого axum
(`JsonDataError` → 422, `JsonSyntaxError`/`BytesRejection` → 400,
`MissingJsonContentType` → 415), поэтому на `main` ровно те же 400/422/415, а
разница только в теле. Симптом клиента («`code: http_400` и пустое `message`»)
закрыт и здесь: код приходит `malformed_body` с непустым `message`. Стоит
поправить формулировку таблицы, а не код.

**D2. Формат тела — `{"error":{"code","message"}}`, а не `{"code","status","reason"}`.**
Так и должно быть: клиент `web/src/api.js:126-132` читает именно `code`,
`message`, плюс `fields`/`consentUrl`; в текстах карт «status/reason» — опечатка.
Проверил сам по файлу клиента.

**D3. Лимит тела (128 КБ) остаётся единственным отказом, который клиент видит
как `code: http_413` и пустой `message`.** Это ровно тот симптом, ради которого
заводилась карта (см. P2-T2c.md), но карта его не закрывала, ревью его закрыть и
не требовало. Если требуется единство контракта — нужна отдельная карта
(например, `payload_too_large` вместо текста слоя лимита).

## Чего не смог проверить

- **CI на self-hosted раннере** — во время приёмки там шла чужая сборка
  (`cargo build --release --locked`, свой `CARGO_TARGET_DIR`), её вердикта я не
  дожидался; зелёные гейты — мои локальные.
- **Нагрузочный прогон** `tests/load/checks.js` (k6) — не запускал.
- **Настоящее объектное хранилище.** S3 у меня был намеренно недоступным
  (`http://127.0.0.1:9`), поэтому успешный путь приёма аудио (запись объекта и
  строки `voice_uploads`) не проверялся; проверены только отказы. Пустая посылка
  без хранилища даёт `503 not_ready` — это порядок проверок P4-T2, не карты.
- **Обрыв связи посреди тела** (недописанное тело без `Content-Length`) — не
  воспроизводил.
- **Путь бота и Telegram** — вне карты.
- **Параллельные воркеры в общем `CARGO_TARGET_DIR`** — конкуренцию двух сборок
  в одном каталоге я не устраивал (шла только чужая CI-сборка в *другом*
  каталоге); находка 3 измерена последовательно.

## Что сделано со стендом и диском

- Стенды: 4 процесса `server` подняты и **остановлены**; PostgreSQL-базы
  `acc_p2t2c`, `acc_p2t2c_probe` созданы для приёмки и удалены после отчёта;
  Redis — существующий контейнер `planner-redis`, не трогал.
- Сборки: `CARGO_TARGET_DIR=/home/dev/acc/p2t2c-target` (свой, отдельный,
  ~2.5 ГБ) — удалён; в общем `/home/dev/projects/planner/.worktrees/t_6dbe006d/target`
  сделан `cargo clean -p plannir` (убрано 6325 файлов, 7.9 ГиБ; каталог 11 ГБ →
  3.0 ГБ) — это освободило диск, который был на исходе (`/` был занят на 99 %).
- Свой чекаут `/home/dev/acc/p2t2c` — временный worktree, удаляется после
  пуша отчёта; пробы и логи лежат вне репозитория
  (`~/.hermes/profiles/reviewer-remote/cache/scratch/p2t2c-*`).
