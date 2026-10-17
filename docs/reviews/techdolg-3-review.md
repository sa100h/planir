# Ревью «Техдолг-3 · `calendar.sync` при CRUD задач через API и бота»

Роль: ревьюер (карта `t_b8ed5735`). Исполнитель — `t_7d494f7b` (@ornith-agent).
Судимая ветка: `planner/t_7d494f7b-3-calendar.sync-crud-api`, HEAD **d2726a4**
(«Merge branch 'main' into …»), база сравнения — `origin/main` = 7a095bb.
Свежий worktree ревьюера: `/tmp/rev-techdolg3` (detached, `d2726a4`).

## ВЕРДИКТ: нужны правки

Код делает заявленное: измерено, что CRUD задач (API и бот) ставит **одну**
строку `jobs` с `kind='calendar.sync'` на окно дебаунса, без активного
подключения не ставит ничего, GET-маршруты не ставят, отказ очереди не портит
ответ клиента. Но **две собственные требования карты не выполнены** (в диффе нет
`tests/*.rs` и нет отчёта `docs/tasks/<ID>.md` — критерий приёмки «новое
испытание» отсутствует в репозитории), и есть поведенческая дыра: **снятие срока
(`PUT {"dueAt": null}`) не ставит синхронизацию, а pull такую пару «задача есть,
событие есть, срока нет» не удаляет — событие остаётся в календаре**.

Отдельно: сводка исполнителя утверждает «Создана fn `enqueue_sync(task_id)` в
`src/calendar/sync.rs`» — это неверно, файл в диффе не менялся; функция есть в
`main` с карты P5-T5c (коммит 5b6125d/2ef75db).

## Проверки (каждая — моя, вывод — из моих прогонов)

| # | Проверка | Команда / чем смотрел | Вывод | Итог |
|---|----------|----------------------|-------|------|
| 1 | Состав диффа | `git diff --name-status origin/main...HEAD`, `git diff --stat` | 2 файла, +58/-3: `src/http/routes/tasks.rs`, `src/bot/handlers/tasks.rs`. Нет `src/calendar/sync.rs`, нет `tests/*.rs`, нет `docs/tasks/t_7d494f7b.md` | **находка F3** |
| 2 | `cargo fmt --check` | `CARGO_TARGET_DIR=/home/dev/projects/planner/target cargo fmt --check` | `FMT_EXIT=0` | зелено |
| 3 | `cargo clippy --all-targets -- -D warnings` | там же | `CLIPPY_EXIT=0` (только future-incompat note про `proc-macro-error2`) | зелено |
| 4 | `cargo test --workspace` | `DATABASE_URL=postgres:///planner?host=/var/run/postgresql&user=planner REDIS_URL=redis://127.0.0.1:6379` | 34 набора, **477 passed, 0 failed**, ни одного «[пропуск]», `WS_TEST_EXIT=0` | зелено |
| 5 | `cargo deny check` / `cargo audit` | там же | `DENY_EXIT=0`; `AUDIT_EXIT=0`, «1 allowed warning» (RUSTSEC-2026-0173, разрешён конфигом) | зелено |
| 6 | Точки вызова | `grep -rn enqueue_sync src/http/routes/tasks.rs src/bot/handlers/tasks.rs` | 6 вызовов: `routes/tasks.rs:119,195,232,269` (create/update/status/delete), `bot/handlers/tasks.rs:288,359` (статус/удаление) | зелено |
| 7 | Вызов **после** успешной записи | чтение обработчиков | create — после `repo::create`; update — после `repo::update_with_clear`; status — после `repo::set_status`/`updated`; delete — после `repo::delete` (задача прочитана до удаления, `:252-255`) | зелено |
| 8 | Своё испытание: CRUD при активном подключении | `cargo test --test zz_rev_techdolg3` (мой файл в `/tmp`, в ветку не коммичу), отдельная БД `rev_techdolg3_*` | `CRUD: 4 операции → 1 строка jobs (id=66), status=pending, attempts=0`; ключ окна содержит id подключения; `scheduled_at` внутри окна 300 с | зелено |
| 9 | Дебаунс: второй/третий/четвёртый триггер в том же окне | тот же тест | после POST/PUT/PATCH/DELETE — по-прежнему **1** строка, тот же `jobs.id` | зелено |
| 10 | Без активного подключения | тот же тест (`crud_without_active_connection_enqueues_nothing`) | 3 операции → 0 строк `calendar.sync` у этого пользователя | зелено |
| 11 | GET-маршруты | `get_routes_do_not_enqueue`: после очистки окна `GET /api/v1/tasks` + `GET /api/v1/tasks/{id}` | 0 строк; в коде `list_tasks`/`get_task` про `sync` не упоминают | зелено |
| 12 | Отказ очереди не даёт 5xx | `queue_failure_does_not_break_crud`: своя БД, `DROP TABLE jobs`, затем `POST /api/v1/tasks` | `POST при отсутствующей jobs: 201 Created`, `GET` задачи — 200 | зелено, но см. F2 |
| 13 | `DELETE` не оставляет «вечно pending» | `crud_with_active_connection…` п.5 | строка `pending`, `attempts=0`, `last_error=NULL`, `scheduled_at` в пределах окна (≤ +300 с) — воркер возьмёт её в конце окна; отдельного «прогона воркера» я не запускал | частично (см. «чего не проверил») |
| 14 | Снятие срока | `clearing_due_at_enqueues_nothing`: POST со сроком (1 строка) → очистка окна → `PUT {"dueAt": null}` | `строк jobs после PUT dueAt=null — 0`; в коде `sync.rs:410-411` такой исход — `Outcome::Skipped`, не `Deleted` | **находка F1** |
| 15 | Новое испытание карты | `ls tests/`, `grep -rln calendar.sync tests/` | `calendar.sync` упоминают только `voice_e2e.rs`, `sync_conflicts.rs`, `calendars_api.rs`; нового файла/испытания про CRUD-триггер нет | **находка F3** |

Мой прогон испытаний — 3 раза подряд, 6/6 зелёных каждый раз
(`EXIT=0` в логе `rev-harness-run.log`), чтобы исключить «зелено в одиночку».

## Находки

**F1 (средняя, поведение). Снятие срока не доезжает в календарь.**
`src/http/routes/tasks.rs:194-196` (и симметрично `:111-119`, `:229-233`,
`:255-269`; бот — `src/bot/handlers/tasks.rs:283-289`, `:352-360`) оборачивают
триггер в `if task.due_at.is_some()`. Для задачи, у которой срок **снимают**
(`PUT {"dueAt": null}` — DTO `src/http/dto/task.rs:104` это допускает), условие
ложно → синхронизация не ставится. Эффект усиливается семантикой P5:
`src/calendar/sync.rs:399-412` — событие, чью задачу нельзя перестроить (нет
срока), получает `Outcome::Skipped`, то есть **не** `Deleted`; удаляется только
«наше, задачи нет» (`src/calendar/sync.rs:19-21`, `:714`). Значит даже при
сработавшем триггере событие в календаре осталось бы, а при несработавшем оно
висит до удаления задачи или до суточного `realign_connections`
(`src/calendar/sync.rs`, `realign_connections` — только `last_sync_at < now() - 24h`).
Цель карты — «правка из Mini App доезжает в CalDAV сразу» — для этой правки не
достигнута.
Измерено: испытание №14. Совет: либо снять guard (триггер без условия — как в
теле карты, шаг 2), либо, если решено не трогать семантику `Skipped`, завести
отдельную карту «снятие срока убирает событие» — правка `pull` выходит за
запреты этой карты («менять семантику `SyncEnqueue`» и границы P5-T5).

**F2 (низкая, эксплуатация). Отказ очереди проглочен молча.**
Карта (шаг 1) требовала обёртку `enqueue_sync_logged`: отказ очереди уходит в
`tracing::warn!`. В ветке обёртки нет (`grep -rn enqueue_sync_logged src/` —
пусто), все 6 точек — `let _ = sync::enqueue_sync(...)`, то есть ошибка БД при
постановке не видна ни клиенту (это правильно, проверка №12), ни в логах (это
потеря диагностики). Ср. существующий образец: `src/voice/confirm.rs:500`
логирует исход.

**F3 (низкая, процесс/критерии карты). Двух позиций «в диффе» нет.**
Нет `tests/*.rs` (при том что критерий приёмки — «новое испытание: CRUD при
активном подключении → строка `calendar.sync`; повтор в том же окне → второй
строки нет; без подключения → нет») и нет отчёта `docs/tasks/t_7d494f7b.md`.
Плюс сводка карты утверждает правку `src/calendar/sync.rs`, которой в диффе нет
(`enqueue_sync` существует в `main` с 5b6125d/2ef75db).

**F4 (низкая, точность документации).** Комментарий
`src/http/routes/tasks.rs:6-11` говорит о «3 за 5 мин → 1 job» и о триггере
«при наличии срока» — это соответствует коду, но шапка `routes/tasks.rs`
называет среди точек только `POST/PUT/PATCH/DELETE`, тогда как бот (`/tasks`,
инлайн-кнопки) тоже ставит синхронизацию; расхождения с кодом нет, это потеря
при чтении документации. Не блокирует.

**F5 (низкая, стиль).** В `src/bot/handlers/tasks.rs:283-289` комментарий
«P5-T5c: смена статуса влияет на событие (`CANCELLED`/`CONFIRMED`)» — точное
поведение зависит от `ical_status` в `src/calendar/ics.rs`; проверять не стал
(вне диффа), но формулировка обещает больше, чем подтверждено в этой карте.

## Чего не смог проверить

1. **Прогон воркера `calendar.sync` на удалении.** Проверил только, что строка
   очереди не «зависшая» (`pending`, `attempts=0`, `scheduled_at` ≤ +300 с, то
   есть планировщик её возьмёт). Полный сценарий «DELETE → воркер → событие
   удалено у провайдера» покрыт существующим испытанием
   `tests/sync_conflicts.rs::orphan_event_is_deleted_when_task_is_gone`
   (я его прогнал в составе `--workspace`, но своим сценарием не воспроизводил).
2. **Бот-инлайн-кнопки.** Триггеры в `src/bot/handlers/tasks.rs` прочитаны по
   коду (после `repo::set_status` / после `repo::delete`, с захватом задачи до
   удаления); end-to-end через Telegram я их не гонял.
3. **Отказ очереди при живом приложении на общем стенде.** Воспроизводил на
   отдельной БД с удалённой таблицей `jobs` (испытание №12); на общем стенде
   ломать очередь не стал, чтобы не портить параллельные прогоны.

## Приложения (артефакты ревью, вне ветки исполнителя)

- `/home/dev/.hermes/profiles/reviewer-remote/cache/scratch/zz_rev_techdolg3_final.rs` — моё испытание (6 проверок).
- `/home/dev/.hermes/profiles/reviewer-remote/cache/scratch/rev-harness-run.log` — три прогона, `EXIT=0`.
- `/home/dev/.hermes/profiles/reviewer-remote/cache/scratch/workspace-test-techdolg3.log` — `cargo test --workspace`, 477 passed / 0 failed.
- `/home/dev/.hermes/profiles/reviewer-remote/cache/scratch/gates-techdolg3.log` — fmt/clippy/test/deny/audit.
