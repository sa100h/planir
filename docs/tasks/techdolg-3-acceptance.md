# Приёмка техдолг-3 · `calendar.sync` при CRUD задач

Карта приёмки: `t_601515bc` (роль — приёмщик, третья из трёх ролей карты
техдолг-3). Судимый head: `d2726a4` ветки
`planner/t_7d494f7b-3-calendar.sync-crud-api` (тот же sha на `origin`). База
диффа: `origin/main` = `7a095bb`. Дерево приёмки — свежий worktree от ветки
карты: `/tmp/acc-techdolg3` (создан `git worktree add --detach /tmp/acc-techdolg3
d2726a4`, перед гейтами дерево чистое: `git status --porcelain` → 0 строк).

Ревьюеру (`t_b8ed5735`, HEAD `bee668f`, судил тот же `d2726a4`) и исполнителю
(`t_7d494f7b`) на слово не верил: всё ниже — мой прогон.

## Вердикт

**ПРИНЯТО по существу кода.** Блокирующих дефектов нет: критерии 2–7 карты
воспроизведены мной заново, своей сквозной пробой на живом PostgreSQL через
настоящий роутер приложения (`plannir::http::router` на эфемерном порту), с
проверкой **своей** строки в `jobs` по `payload->>'connection_id'`, а не
абсолютных чисел в общей таблице (AGENTS.md). Критерий 1 (дефект был и закрыт)
подтверждён по git; критерий 8 (гейты) — свой прогон ниже.

**Карта зачёта по критериям не получает: не выполнена позиция 9** — в диффе
ветки нет ни одного `tests/*.rs` и нет отчёта карты `docs/tasks/t_7d494f7b.md`;
сверх того сводка исполнителя приписывает правку `src/calendar/sync.rs`,
которой в диффе нет (`enqueue_sync` в `main` с `5b6125d`). Это подтверждение
находки F3 ревьюера, а не мой вывод «на веру».

Отдельно, вне критериев этой карты: находка F1 ревьюера **подтверждается**
(снятие срока `PUT {dueAt: null}` не ставит синхронизацию — измерено), и это
настоящий поведенческий зазор: событие-«призрак» остаётся в календаре. Правка
живёт в фазе `pull` (`src/calendar/sync.rs`, `Outcome::Skipped`) — она вне
запретов и состава диффа этой карты, нужна отдельная карта. Рекомендация
координатору ниже.

## Таблица: критерий → метод/команда → вывод → итог

| # | Что проверял | Метод / команда | Вывод (дословно из прогона) | Итог |
|---|---|---|---|---|
| 1 | Дефект был и закрыт, точки вызова стоят **после** успешной записи | `git show origin/main:src/http/routes/tasks.rs \| grep -c enqueue_sync` и то же для `src/bot/handlers/tasks.rs`; чтение точек в `d2726a4` | `main` → `0` и `0`; в `d2726a4` точек 6: `routes/tasks.rs:119` (после `tasks create`+напоминаний, перед `StatusCode::CREATED`), `:195` (после update, перед `Ok(Json(task))`), `:232` (после `change_status`), `:269` (после `repo::delete` + `reminders::cancel_logged`), `bot/handlers/tasks.rs:288` (после обновления статуса) и `:358` (после `repo::delete`, задача прочитана **до** удаления) | выполнен |
| 2 | Своя сквозная проба: пользователь с активным подключением, `POST /api/v1/tasks`, затем `SELECT id, kind, status, payload FROM jobs ORDER BY id DESC LIMIT 3;` | своё испытание `zz_accept_techdolg3` (настоящий роутер + живой PostgreSQL, своя БД `acc_t3_main`), прогон `cargo test --test zz_accept_techdolg3 -- --test-threads=1 --nocapture` | `КРИТЕРИЙ 2: POST /api/v1/tasks → 201 Created`; `jobs` → ровно одна строка `(10, "pending", {"job_id":"calendar.sync:85d426b0-…:5974006","task_id":"02302115-…","user_id":"a68cbc39-…","connection_id":"85d426b0-…"})` | выполнен |
| 3 | Дебаунс: второй/третий триггер в окне 300 с второй строки не даёт | то же испытание: `PUT /api/v1/tasks/{id}` + два `PATCH …/status` в том же окне, затем тот же `SELECT` | `КРИТЕРИЙ 3: после PUT + двух PATCH в том же окне строк = 1` (тот же `jobs.id`); ключ окна `uidemp = calendar.sync:<подключение>:5974006`, `5974006 = now/300` — окно действительно по подключению и номеру 300-секундного интервала | выполнен |
| 4 | Без активного подключения синхронизация не ставится | то же испытание (пользователь без подключения: POST+PUT+PATCH+DELETE; и отдельно подключение `active=false`) | `КРИТЕРИЙ 4: без подключения строк calendar.sync 0 → 0`; `КРИТЕРИЙ 4 (доп.): подключение active=false → строк 0` | выполнен |
| 5 | Удаление: строка очереди не остаётся навсегда `pending` (посмотреть `status`/`last_error` после прогона воркера) | `DELETE /api/v1/tasks/{id}` → строка очереди; затем **штатный воркер** — локальный `cargo run --bin jobs`, т.е. уже собранный бинарь `bin/jobs` от `d2726a4` (`target/debug/jobs`, `$CARGO_TARGET_DIR` приёмочного дерева), 35 с, затем `SELECT id, status, attempts, max_attempts, last_error` | до воркера: `27 \| pending \| 0 \| \| task_id=d2d6e373-…`; после: `27 \| failed \| 1 \| 3 \| постоянный отказ обработчика: config подключения не разобран: нет base_url`; в логе воркера `jobs: задача не выполнена permanent=true`, `jobs: задача выполнена` для `retention.sweep`; по базе: `failed 6 / pending 0` — ни одна строка не зависла в `pending`, `last_error` записан | выполнен |
| 6 | Отказ очереди не даёт 5xx на успешном CRUD | то же испытание в **отдельной БД** (`ACC_DOWN_DB_URL=acc_t3_down`), в ней `DROP TABLE jobs`, затем POST/PUT/PATCH/DELETE | `POST при DROP TABLE jobs → 201 Created`, `PUT → 200 OK`, `PATCH /status → 200 OK`, `DELETE → 204 No Content` — все четыре `ok` | выполнен |
| 7 | GET-маршруты синхронизацию не ставят | то же испытание: окно очищено (`DELETE FROM jobs WHERE kind='calendar.sync' AND payload->>'connection_id'=…`), затем `GET /api/v1/tasks?limit=10` и `GET /api/v1/tasks/{id}` | `КРИТЕРИЙ 7: после GET списка и GET задачи (окно очищено) строк = 0` | выполнен |
| 8 | Гейты | см. раздел «Гейты» | см. там же | см. там же |
| 9 | Состав диффа | `git diff --name-status 7a095bb d2726a4`; `git show --stat d2726a4` | дифф — ровно 2 файла: `src/bot/handlers/tasks.rs`, `src/http/routes/tasks.rs`, `+58 −3`. `src/calendar/sync.rs` в диффе нет (функция пришла из `main`), `tests/*.rs` нет, отчёта карты `docs/tasks/t_7d494f7b.md` нет | **не выполнен** (по отсутствию испытаний и отчёта) |
| 10 | Находки ревьюера | по каждой ниже | F1 подтверждена (измерено), F2 подтверждена (измерено чтением всех 6 точек), F3 подтверждена (git), F4 подтверждена (чтение шапки), F5 **не подтверждается** как дефект: отображение статуса есть в коде | 5/5 разобраны, из них 4 подтверждены, 1 снята |

### Дополнительно измеренное (сверх критериев)

* **Задача без срока синхронизацию не ставит** (окно очищено): `КРИТЕРИЙ 2
  (доп.): POST без срока → строк = 0`; `КРИТЕРИЙ 5 (доп.): DELETE задачи без
  срока → строк 0`.
* **Снятие срока (`PUT {dueAt:null}`), окно очищено заранее** — видна именно
  постановка, а не дебаунс: ответ `200 OK`, `dueAt: null` в теле, `due_at` в БД
  → `None`, `строк calendar.sync после снятия срока = 0`. Это F1 ревьюера,
  воспроизведённая на моём стенде.

## Гейты (критерий 8), свой прогон на `d2726a4`

Дерево для гейтов — то же приёмочное (`/tmp/acc-techdolg3`), перед прогоном
убрал из него свои пробные файлы (`git status --porcelain` → 0 строк), чтобы
судить ровно содержимое `d2726a4`. Команды — из `docs`/AGENTS.md, `DATABASE_URL`
на отдельную БД `acc_t3_ws`, `REDIS_URL=redis://127.0.0.1:6379`. Лог:
`$TMPDIR/acc-techdolg3-probe/gates.sh` → `/tmp/acc-techdolg3/gates.log`.

```
### GATE fmt
FMT_EXIT=0
### GATE clippy
CLIPPY_EXIT=0
### GATE test --workspace
TEST_EXIT=0
### GATE test напоминания/API (reminders, tasks_api, calendars_api, sync_conflicts)
FOCUSED_EXIT=0
### GATE deny
advisories ok, bans ok, licenses ok, sources ok
DENY_EXIT=0
### GATE audit
warning: 1 allowed warning found
AUDIT_EXIT=0
### GATES DONE
```

Точные числа (посчитаны по `gates.log`, а не по памяти):

* `cargo test --workspace` — **477 passed / 0 failed / 0 ignored, 0 «[пропуск]»**
  (38 наборов, включая 522−45=477; строка `TEST_EXIT=0`);
* отдельно `--test reminders --test tasks_api --test calendars_api
  --test sync_conflicts` — **45 passed / 0 failed** (9 + 8 + 15 + 13,
  `FOCUSED_EXIT=0`), регрессий нет;
* `cargo clippy --all-targets -- -D warnings` — `Finished` без замечаний,
  `CLIPPY_EXIT=0`;
* `cargo fmt --check` — `FMT_EXIT=0`;
* `cargo deny check` — `advisories ok, bans ok, licenses ok, sources ok`,
  `DENY_EXIT=0` (в логе — предупреждение о неиспользуемой записи
  `RUSTSEC-2026-0173` в `deny.toml:63`, оно не валит гейт);
* `cargo audit` — `warning: 1 allowed warning found` (RUSTSEC-2026-0173,
  unmaintained `proc-macro-error2`, разрешено политикой репозитория),
  `AUDIT_EXIT=0`.

## Находки ревьюера: подтверждение по каждой

| # | Находка ревьюера | Мой результат | Чем проверено |
|---|---|---|---|
| F1 | Guard `if task.due_at.is_some()` глушит триггер при снятии срока; pull помечает такое событие `Skipped` и не удаляет → событие-призрак | **подтверждается** в части постановки: при очищенном окне `PUT {dueAt:null}` → `200 OK`, `due_at=None` в БД, строк `calendar.sync` **0**. Кодовая часть — `Outcome::Skipped` («Наше, но задачу нельзя перестроить (нет срока)», `src/calendar/sync.rs:411`) в дереве есть; **сам** эффект «призрака» на живом календаре я не воспроизводил (нужен провайдер — вне бюджета карты) | my probe + чтение `sync.rs:395-412` |
| F2 | Нет обёртки `enqueue_sync_logged`, все вызовы `let _ =`, отказ очереди не виден в логах | **подтверждается**: `grep -n enqueue_sync` по `d2726a4` — все 6 точек вида `let _ = sync::enqueue_sync(...)`; в критерии 6 это дало 2xx (плюс), но в логах приложения отказа нет | чтение всех 6 точек, критерий 6 |
| F3 | В диффе нет `tests/*.rs` и отчёта карты; сводка приписывает правку `sync.rs`, которой нет | **подтверждается**: `git diff --name-status 7a095bb d2726a4` → 2 файла без `tests/` и без `docs/tasks/`; `enqueue_sync` в `main` до карты (в `origin/main:src/…` вызовов 0, сама функция — из более раннего `5b6125d`) | git |
| F4 | Шапка `routes/tasks.rs` перечисляет только HTTP-точки, не упоминая бота | **подтверждается как неточность документации**: шапка `src/http/routes/tasks.rs:29-33` говорит про `POST`, `PUT`, `PATCH /status`, `DELETE` и «при наличии срока»; синхронизацию ставит и бот (`src/bot/handlers/tasks.rs`), в шапке модуля HTTP это не упомянуто. Коду не противоречит | чтение шапки |
| F5 | Комментарий «смена статуса влияет на событие (`CANCELLED`/`CONFIRMED`)» обещает больше, чем подтверждено картой | **снимаю как дефект**: отображение есть в коде — `src/calendar/ics.rs:221-235` (`отменённая — CANCELLED, остальные — CONFIRMED`), т.е. комментарий фактически верен; не воспроизведён на живом календаре только его эффект (фаза pull) | чтение `ics.rs` |

## Расхождения

1. **Критерий 9 против факта диффа** — главное: ветка не несёт ни испытаний, ни
   отчёта карты, а сводка исполнителя описывает правки, которых в диффе нет.
   Само поведение при этом верное (критерии 2–7 воспроизведены), поэтому
   расхождение — о доказательствах, а не о коде.
2. **Отчёта карты нет вовсе** (`docs/tasks/t_7d494f7b.md` в диффе отсутствует) —
   по AGENTS.md «отчёт без вывода команд не считается доказательством»; здесь
   нет и отчёта. Моя проба закрывает поведенческие критерии, но не снимает
   обязанность исполнителя.
3. **F1 остаётся открытым поведенческим зазором** вне этой карты: снятие срока
   не ставит синхронизацию, а pull такое событие помечает `Skipped` и не
   удаляет. Ревьюер сам отметил, что правка `pull` выходит за запреты карты.
4. **F2 — недоработка против исходной карты P5-T5c** (пункт про видимость отказа
   очереди в логах): в этой карте приёмки критерия на неё нет, поведение CRUD
   корректно, но отказ очереди приложения не виден — рекомендация ниже.

## Чего не смог проверить

* **Фазу pull на живом календаре** (в том числе «призрак» из F1): нужен рабочий
  провайдер (`base_url`, зашифрованный `config`). Подключения в пробе —
  фикстуры с `config '{}'`, воркер их штатно завершает `failed` с
  `last_error = config подключения не разобран: нет base_url` (это и требовалось
  критерием 5 — «не завис в `pending`»). Стеновые радикале (`127.0.0.1:5233`) и
  whisper/seaweedfs подняты, но собирать шифрованный конверт `config` и
  прогонять реальный CalDAV-синк в окне приёмки не стал.
* **Бота** (инлайн-кнопки `src/bot/handlers/tasks.rs`): их точки вызова проверены
  чтением диффа (`:288`, `:358`) и по `grep`, но живого прогона через Telegram
  не было — вебхук/Mini App в пробе не поднимались. Критерии 2–7 сформулированы
  для HTTP-пути, он закрыт.
* **CI проекта** не гонял (self-hosted раннер после перезагрузки хоста не
  поднимается сам) — свой прогон гейтов заменяет его для судимого head.
* **Полной идемпотентности `realign_connections`** (побочно видно в логе
  воркера): она ставит строку на подключение раз в сутки, ключ
  `realign:сутки`; отдельно не проверял — вне критериев карты.

## Рекомендация (для координатора)

1. **Слить ветку можно** (`d2726a4`): поведение критериев 2–7 воспроизведено,
   гейты зелёные; критерий 9 закрывается не кодом, а приложением к карте —
   испытаний в ветке нет, и это стоит решить отдельно (завести карту на
   `tests/*.rs` для триггера либо официально снять критерий).
2. **Завести карту на F1** (фаза pull: событие с маркером, у которого задача
   потеряла срок, сейчас `Skipped` — не удаляется). Моё измерение: при
   очищенном окне `PUT {dueAt:null}` не ставит синхронизацию, значит
   «призрак» не будет убран и следующим тиком.
3. **Завести карту на F2** (`enqueue_sync_logged`): сейчас все вызовы — `let _ =`,
   отказ очереди в логах приложения не виден; критерий 6 от этого не страдает,
   видимость — да.

## Воспроизведение

```bash
cd /home/dev/projects/planner
git fetch origin
git worktree add --detach /tmp/acc-techdolg3 d2726a4
cd /tmp/acc-techdolg3
export CARGO_TARGET_DIR=$TMPDIR/acc-techdolg2/target      # кэш зависимостей прошлой приёмки
$TMPDIR/acc-techdolg3-probe/gates.sh                       # гейты, лог в /tmp/acc-techdolg3/gates.log

# своя сквозная проба (файл лежит вне репозитория, чтобы дерево судимого head осталось чистым)
cp $TMPDIR/acc-techdolg3-probe/zz_accept_techdolg3.rs tests/
psql -h /var/run/postgresql -U dev -d postgres -c "CREATE DATABASE acc_t3_main;" -c "CREATE DATABASE acc_t3_down;"
DATABASE_URL='postgres:///acc_t3_main?host=/var/run/postgresql&user=planner' \
ACC_DOWN_DB_URL='postgres:///acc_t3_down?host=/var/run/postgresql&user=planner' \
  cargo test --test zz_accept_techdolg3 -- --test-threads=1 --nocapture   # 5 passed

# прогон штатного воркера по строке, поставленной DELETE-триггером
DATABASE_URL='postgres:///acc_t3_main?host=/var/run/postgresql&user=planner' \
  cargo test --test zz_accept_techdolg3 zz_leave_delete_triggered_row -- --nocapture
$CARGO_TARGET_DIR/debug/jobs &        # SHIPPED bin/jobs от d2726a4, REDIS_URL/TELEGRAM_BOT_TOKEN/S3_* — стендовые заглушки
sleep 35; kill -TERM %1
psql -h /var/run/postgresql -U dev -d acc_t3_main \
  -c "select id,status,attempts,last_error,payload->>'task_id' from jobs where kind='calendar.sync';"
```

`$TMPDIR` = `/home/dev/.hermes/profiles/reviewer-remote/cache/scratch`. Файлы
пробы (`zz_accept_techdolg3.rs`, `gates.sh`, `run-worker*.sh`) лежат вне
репозитория — дерево `d2726a4` осталось чистым.

Долговечная копия доказательств (не в `$TMPDIR`, который чистится по возрасту):
`/home/dev/acc/techdolg3/` — `zz_accept_techdolg3.rs` (проба),
`gates.sh` + `gates.log` (гейты), `run-worker.sh`/`run-worker2.sh` +
`worker-run*.log` (прогоны штатного воркера).
