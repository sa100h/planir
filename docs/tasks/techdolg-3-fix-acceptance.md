# Приёмка «Техдолг-3-fix-1» · `calendar.sync` при CRUD + снятие срока убирает событие

Карта приёмки: `t_ef6ae378` (роль — приёмщик). Судимый head: **`7de4567`** ветки
`planner/t_7d494f7b-3-calendar.sync-crud-api`; на `origin` та же вершина
(`git ls-remote origin planner/t_7d494f7b-3-calendar.sync-crud-api` →
`7de45677dd95872dd25be1425d034b9f64c8d9f8`). База диффа: `origin/main` =
`7a095bb`. Принимается работа карты `t_7d494f7b` (P5-T5c) вместе с правками по
ревью (`t_4904be10`) и решением владельца от 2026-10-17 («задача без срока =
бэклог без события»).

Сводкам карт не верил: ниже только мои прогоны. Исполнителю `t_7d494f7b`,
ревьюеру `t_b8ed5735` и ревьюеру правок `t_5a41fd19` на слово не верил.

## Вердикт

**ПРИНЯТО.** Все пять критериев карты воспроизведены моим прогоном на HEAD
`7de4567`:

1. CRUD через API **и** бота при активном подключении → ровно одна строка
   `jobs kind='calendar.sync'` на окно дебаунса; повтор в окне — та же строка;
   без активного подключения (нет / `active=false`) — ноль; `GET` не ставит;
2. критерий 9 прошлого раза закрыт: в диффе есть `tests/*.rs` и отчёты
   `docs/tasks/t_7d494f7b.md`, `docs/tasks/t_4904be10.md`;
3. `PUT {"dueAt": null}` → наше событие уходит из календаря, строка привязки в
   `calendar_events` удаляется — воспроизведено на **живом CalDAV** (Radicale),
   причём на событии, которого локальная правка не касалась (совпавший `ETag`
   замерен отдельным прогоном); чужое событие остаётся;
4. сценарий со снятием срока доведён **штатным воркером `bin/jobs`**: строка
   очереди `done`, событие в календаре `404`, привязок `0`;
5. гейты на HEAD дословно (`cargo fmt --check`, `cargo clippy --all-targets -- -D
   warnings`, `cargo test --workspace`) — зелёные: 0 / 0 / **35 наборов, 482
   passed, 0 failed, 0 «[пропуск]»**.

Незакрытых пунктов по критериям нет. Ниже — находки **вне** критериев, ни одна
из них не блокирует (влияния на поведение не измерено / его нет) и все три —
в категории «документация и наблюдаемость».

## Таблица: критерий → метод → вывод → итог

| # | Что проверял | Метод (мой) | Вывод (дословно из прогона) | Итог |
|---|---|---|---|---|
| 1а | CRUD через API: ровно одна строка на окно дебаунса | своё испытание `zz_accept_t7d_fix::accept_c1_api_crud_one_job_per_window`: настоящий роутер `plannir::http::router` на эфемерном порту + живой PostgreSQL (своя база `acc_t7d_fix`), счёт строк по **своему** подключению (`payload->>'connection_id'`) | `API-1 POST: строка 35, pending, запуск 2026-10-17 16:20:00.841215 UTC`; `API-2 GET списка и задачи: строк 0`; `API-3 PUT {"dueAt":null}: строк 1`; `API-4 DELETE: строк 1`; `test result: ok. 3 passed` | выполнен |
| 1б | Повтор операции в окне — та же строка (`PUT`, затем `PATCH /status`) | там же: `id` строки сверяется между шагами | после `POST` строк 1 (`job_id`), после `PUT` — 1 и тот же `id`, после `PATCH /status` — 1 и тот же `id`; `scheduled_at` = конец окна (`...:5974178` → `2026-10-17T16:15:00Z`, то есть окно `[16:10, 16:15)` при 300 с) | выполнен |
| 1в | Без активного подключения — ноль | там же, `accept_c1_without_active_connection_zero`: пользователь без подключения (POST+PUT+PATCH+DELETE) и отдельно подключение `active=false` | `NO-CONN: POST+PUT+PATCH+DELETE → строк 0`; `ACTIVE=FALSE: POST → строк 0` | выполнен |
| 1г | `GET` не ставит | там же: очередь подключения очищена (`DELETE FROM jobs …`), затем `GET /api/v1/tasks?limit=10` и `GET /api/v1/tasks/{id}` | `API-2 GET списка и задачи: строк 0` (при очищенном окне любая новая строка была бы видна) | выполнен |
| 1д | CRUD **через бота** (инлайн-кнопки) | там же, `accept_c1_bot_status_and_delete_one_job_per_window`: `Dispatcher` на mock Bot API (`httpmock`) + живой PostgreSQL, апдейты `tk:s:<uuid>:doing` и `tk:d:<uuid>` через тот же конвейер, что webhook | `BOT-1 статус: строка 43`; `BOT-2 удаление: строк 1` (та же строка — окно одно); подтверждено `answerCallbackQuery`/`editMessageText` по одному разу каждый | выполнен |
| 2 | Критерий 9: в диффе есть испытания и отчёты | `git diff --name-status 7a095bb 7de4567` | `A docs/tasks/t_4904be10.md`, `A docs/tasks/t_7d494f7b.md`, `M src/bot/handlers/tasks.rs`, `M src/calendar/sync.rs`, `M src/http/routes/tasks.rs`, `A tests/due_at_trigger.rs`, `M tests/sync_conflicts.rs`; `7 files changed, 828 insertions(+), 11 deletions(-)` | выполнен |
| 3 | `PUT {"dueAt": null}` убирает событие из календаря и привязку, чужое не трогает | своё испытание `accept_c3_live_caldav_clearing_due_at_removes_event` на **живом** Radicale (`deploy/compose.yaml`, `127.0.0.1:5233`) через настоящий `CalDavProvider` + настоящий API для снятия срока | `sync-1: событий 1, …, чужих 1, отправлено 1` (событие создано, чужое пропущено); `sync-3 (срок снят): событий 2, …, удалено 1, чужих 1, пропущено 1`; `provider.pull(uid)` → `None`; `calendar_events` → 0 строк; чужое событие на месте | выполнен |
| 3доп | Событие, которого касались **только** снятием срока (`ETag` не менялся), тоже уходит | там же: прогон без локальных правок между созданием и снятием срока | `sync-2 (без правок): событий 2, без изменений 1, …, удалено 0` — версия совпала с сохранённой (то есть старый порядок проверок вернул бы `Unchanged` и событие осталось бы «призраком»), и следующий `sync-3` его всё равно удалил; `ETag до снятия срока Some("\"641a6725cee0…\"")` | выполнен |
| 4 | Сценарий со снятием срока доводит **штатный** `bin/jobs` | `accept_c4_worker_seed_due_at_cleared` сеет состояние (задача со сроком → событие в Radicale + привязка; затем `PUT {"dueAt": null}` через настоящий API), затем `$CARGO_TARGET_DIR/debug/jobs` (бинарь от HEAD `7de4567`), 40 с | до: `id 2 | pending | 0 | 2026-10-17 16:15:00.47161+00`, привязка с `e_tag`, `EVENT_HTTP=200`; после: `calendar.sync | done | 1`, `bindings 0`, `EVENT_HTTP=404`, в логе `calendar.sync: у задачи нет срока — событие удалено из календаря` и `jobs: задача выполнена` | выполнен |
| 5 | Гейты | `bash gates.sh` (fmt, clippy `-j2`, `cargo test --workspace -j2 -- --test-threads=2`), база `acc_t7d_ws`, `REDIS_URL=redis://127.0.0.1:6379`, дерево чистое перед прогоном | `FMT_EXIT=0`; `CLIPPY_EXIT=0`; `TEST_EXIT=0`; 35 наборов `ok`, суммарно 482 passed, 0 failed, строк «[пропуск]» — 0 | выполнен |

Строка очереди из критерия 1 — именно **по подключению испытания**, а не по
абсолютному числу строк в общей таблице `jobs` (AGENTS.md): счёт идёт по
`payload->>'connection_id'` (`jobs_for_user` — по `payload->>'user_id'`), у
каждого испытания своё подключение и свой пользователь, очередь перед
сценариями очищается.

## Гейты (критерий 5), мой прогон на `7de4567`

Дерево гейтов — свежий `git worktree add --detach /tmp/acc-7d494f7b 7de4567`;
перед прогоном `git status --porcelain` → **0 строк** (файл пробы скопирован в
дерево уже **после** гейтов). Лог: `/home/dev/acc/t7d494f7b-fix/gates.log`.

```
### HEAD 7de45677dd95872dd25be1425d034b9f64c8d9f8
### git status --porcelain: 0 строк
### start 16:02:09
### GATE fmt
FMT_EXIT=0
### GATE clippy
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 21.05s
warning: the following packages contain code that will be rejected by a future version of Rust: proc-macro-error2 v2.0.1
CLIPPY_EXIT=0
### GATE test --workspace
TEST_EXIT=0
### end 16:04:21
### GATES DONE
```

Точные числа (посчитаны по `gates.log`): `grep -c "^test result: ok"` → **35**;
сумма `passed` → **482**; строк `failed; [1-9]`/`FAILED` → **0**; строк
`[пропуск]` → **0**. Это ровно те же числа, что заявил ревьюер правок
(`t_5a41fd19`: «35 наборов / 482 passed»), и совпадает с числами отчёта задачи —
но получены моим прогоном, не из сводок.

Условия хоста: 4 vCPU / 7.8 ГБ, сборка шла с `-j2` (на хосте параллельно
работал выпускающий билд CI-раннера, load average ~4), кэш сборки — дисковый
`/home/dev/.cache/target-t7d494f7b` (tmpfs `/tmp` переполняется: в прошлых
картах это давало `os error 122`).

## Находки вне критериев (не блокируют)

1. **Шапка `src/http/routes/tasks.rs` противоречит сама себе.** Добавленный
   абзац (строки 13–18) правильно говорит: «Снятие срока (`"dueAt": null`) тоже
   ставит синхронизацию», а оставшийся пункт «Ограничения и отложенные решения»
   (строки 36–39) по-прежнему утверждает: «`POST`, `PUT`, `PATCH /status` и
   `DELETE` **при наличии срока** ставят задачу `calendar.sync`» и содержит
   опечатку «со участьем». Условия «при наличии срока» в коде нет (измерено:
   `API-3 PUT {"dueAt":null}: строк 1`, `BOT-1` — задача без срока тоже ставит).
   Это документационная неточность: она не меняет поведение, но ревьюер правок
   (`t_5a41fd19`) закрыл находку F4 («шапка называет и бота, и снятие срока»)
   как выполненную — по факту она закрыта **частично**: тот же файл ниже
   утверждает обратное. Правка — одна строка; поведение не страдает.
2. **Диагностика push-фазы вводит в заблуждение.** В прогоне воркера сразу
   после успешного удаления события в логе идёт `warn`:
   `calendar.sync: событие из задачи не построить — push пропущен`
   (`у задачи … нет срока: событие календаря не строится`), рядом —
   `stats: … удалено 1, …, пропущено 1`. Это документированное ограничение
   (отчёт `docs/tasks/t_7d494f7b.md`, п. 3: задачи без срока в push-фазе
   пропускаются) и оно **не мешает главному**: событие удалено, строка очереди
   `done`, повторов нет. Но последовательность «удалил, потом предупредил, что
   строить не из чего» читается как отказ; стоит либо понизить до `debug`, либо
   добавить `task_id` в один из двух выходов. Наблюдаемость, не поведение.
3. **Лишний `SELECT` при удалении (поведение не изменилось).**
   `DELETE /api/v1/tasks/{id}` теперь читает задачу **до** удаления
   (`repo::get` → при отсутствии `404`), то есть на удаление стало на один
   запрос больше. Коды ответов я проверил измерением, а не только чтением:
   `DELETE: несуществующая → 404, чужая → 404, чужая задача не тронута`
   (испытание `accept_extra_delete_codes_unchanged`), при этом до правок та же
   пара случаев давала `404` (`!repo::delete(...) → AppError::NotFound` в
   `origin/main:src/http/routes/tasks.rs`) — то есть наблюдаемого изменения
   нет, есть один лишний `SELECT` на удаление.

## Что я не проверял (честные границы)

* **Живой iCloud / внешний CalDAV.** Критерий 3 и 4 закрыты на локальном
  Radicale из `deploy/compose.yaml` (тот же транспорт `CalDavProvider`, реальные
  `PROPFIND`/`REPORT`/`PUT`/`DELETE` с `If-Match`), но не на боевом календаре.
* **Настоящий Telegram.** Бот проверен через mock Bot API (как это делает
  `tests/bot_commands.rs`); вебхук и Mini App на живом стенде не поднимал.
* **CI проекта** не гонял (self-hosted раннер требует ручного `./run.sh`); мой
  прогон гейтов на судимом HEAD заменяет его для целей приёмки.
* **Волна суточного `realign`** (страховка «сутки без синхронизации») и
  восстановление удалённых в календаре событий на задачах без срока — вне
  критериев, отдельно не гонял.

## Воспроизведение

```bash
cd /home/dev/projects/planner
git worktree add --detach /tmp/acc-7d494f7b 7de4567

# гейты (критерий 5)
bash /home/dev/acc/t7d494f7b-fix/gates.sh > /home/dev/acc/t7d494f7b-fix/gates.log 2>&1

# критерии 1 и 3: своё испытание в дереве судимого head (в ветку не коммитится)
cp /home/dev/acc/t7d494f7b-fix/zz_accept_t7d_fix.rs /tmp/acc-7d494f7b/tests/
export CARGO_TARGET_DIR=/home/dev/.cache/target-t7d494f7b
DATABASE_URL='postgres:///acc_t7d_fix?host=/var/run/postgresql&user=planner' \
  cargo test --test zz_accept_t7d_fix accept_c1 -- --test-threads=1 --nocapture
DATABASE_URL='postgres:///acc_t7d_fix?host=/var/run/postgresql&user=planner' \
  cargo test --test zz_accept_t7d_fix accept_c3 -- --nocapture
DATABASE_URL='postgres:///acc_t7d_fix?host=/var/run/postgresql&user=planner' \
  cargo test --test zz_accept_t7d_fix accept_extra_delete_codes_unchanged -- --nocapture

# критерий 4: сценарий со снятием срока и штатный воркер bin/jobs
podman-compose -f deploy/compose.yaml up -d caldav          # живой Radicale :5233
cargo build --bin jobs -j2                                   # бинарь от 7de4567
bash /home/dev/acc/t7d494f7b-fix/run-worker.sh > /home/dev/acc/t7d494f7b-fix/worker-script.log 2>&1
```

Испытание `accept_c1` прогнано дважды (второй прогон: `API-1 … 16:20:00.841215
UTC`, `BOT-1 статус: строка 43`, `строк 0` без подключения — `ok`), `accept_c3` —
тоже дважды (`ok` оба раза).

Долговечная копия доказательств (не в `$TMPDIR`, который чистится по возрасту):
`/home/dev/acc/t7d494f7b-fix/` —
`zz_accept_t7d_fix.rs` (проба), `gates.sh` + `gates.log` (гейты),
`run-worker.sh` + `worker-seed.log` + `worker-script.log` + `worker-run.log`
(сценарий воркера). Базы прогонов: `acc_t7d_fix` (критерии 1–3), `acc_t7d_ws`
(гейты), `acc_t7d_worker3` (сценарий воркера; отдельные базы — изоляция общего
ресурса по AGENTS.md).
