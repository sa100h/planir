# t_edb9b9f1 · Приоритеты = оси, часть 1: ядро priority из осей

Ветка: `planner/t_edb9b9f1-1-priority-rust-web-lib-logic` @ 01411d3 (база 55b3b60).

## Что сделано

### Бэкенд (`src/`)

- `src/tasks/domain.rs` — `priority_from_axis_values(a, b) -> i32` (0:(T,T), 1:(F,T), 2:(T,F), 3:(F,F)) и `axis_values_from_priority(priority) -> Option<(bool,bool)>` (неизвестное → None) + юнит-тесты на все комбинации.
- `src/tasks/repo.rs`:
  - `axis_priority(pool, user_id, values)` — позиции категорий из `user_priorities` (позиция 0 → ось A, позиция 1 → ось B); категория вне карты/не принадлежит пользователю → `false`; пустой список значений → `None`.
  - `sync_axes_from_priority(pool, user_id, task_id, priority)` — синк `task_priority_values` по legacy-маппингу (ON CONFLICT DO UPDATE).
  - `insert_with_id`: если `task.priorities` не пуст — `priority` вычисляется из осей (оси перекрывают переданный `priority`); иначе — переданный `priority`.
  - `update` (PATCH): если `patch.priorities` задан — `priority` пересчитывается из осей (пустой список → fallback 3, ¬A+¬B); если `priorities` нет, а `priority` есть — записать `priority` и синхронизировать `task_priority_values` по legacy-маппингу.
- Публичный контракт API не изменён: `priority` 0..3, `priorities: [{categoryId, isSet}]`, `PRIORITY_MIN/MAX` не тронуты.

### Фронтенд-ядро (без UI)

- `web/src/lib/user-priorities.js` — `normalizeCategory` сохраняет `cat.id`; добавлены чистые `priorityFromAxes(axis)` (`{a,b}` или `{0,1}`; неизвестное → null) и `axesFromPriority(priority)`.
- `web/src/screens/backlog/logic.js` — `taskPriority(task, priorities)` (0..3 из `taskAxisValues`; legacy `task.priority` — только фолбэк) и `taskPriorityTitle(task, priorities)` (заголовок квадранта из `matrixQuadrants(priorities)`; фолбэк — `priorityLabel`).

## Проверки (вывод команд)

```
$ cargo check --offline
    Finished `dev` profile [unoptimized] target(s) in 1.90s

$ cargo fmt --check
(чисто)

$ cargo clippy --all-targets --offline -- -D warnings
    Finished `dev` profile [unoptimized] target(s) in 11.90s
(без ошибок; только future-incompat-warning proc-macro-error2 — вне задачи)

$ env -u TELEGRAM_BOT_TOKEN DATABASE_URL='postgres:///planner_check?host=/var/run/postgresql&user=<user>' REDIS_URL='redis://127.0.0.1:6379' cargo test --workspace
4 тест-файла ok, 273 lib-теста ok, все тест-цели без failures
(тесты с живой БД — tasks_api: 44 passed; голосовые/остальные — ok)

$ python3 scripts/privacy-guard.py
privacy-guard: OK (620 файлов проверено)

$ cd web && npm test
ℹ pass 520
ℹ fail 0

$ cd web && npm run build
✓ built in 173ms
[pwa] sw.js: 8 ассетов, версия 4787c682ba75233c

$ cd web && npm run test:e2e
E2E: 23/23 проверок прошло
```

## Тесты

- `src/tasks/domain.rs` (юнит, in-module): 4 комбинации для `priority_from_axis_values`, обратное отображение, неизвестное → None.
- `web/test/axis-priority.test.js` (новый): `priorityFromAxes` (4 комбинации, ключи 0/1, невалидные → null), `axesFromPriority`, roundtrip, `validatePriorities` сохраняет `id`, `taskPriority` (оси > legacy, 4 комбинации, фолбэк), `taskPriorityTitle` (квадрант, пользовательские категории, фолбэк `priorityLabel`), `matrixQuadrants`.
- `tests/tasks_api.rs` (3 интеграционных теста, живая БД):
  - `create_with_priorities_sets_priority_from_axes` — POST с 4 комбинациями осей → priority 0..3 + оси сохранены в ответе.
  - `patch_priorities_recomputes_priority` — PATCH priorities → priority пересчитан (2, затем 1).
  - `patch_priority_only_syncs_axes_with_legacy_mapping` — PATCH только priority=2 → `task_priority_values` синхронизированы (A=true, B=false).

## Ограничения / незакрытые пункты

- UI-часть (экран «Свои приоритеты» / matrix в Mini App) — отдельная карта, встаёт на эту ветку; не делалась.
- `npm run test:kit` — скрипта нет (stale в тексте задачи); `test:e2e` прогнан вместо него.
- В CI: ветка зелёная не проверена локально (CI на self-hosted раннере; `git push` выполнено, статус проверки — координатору).
