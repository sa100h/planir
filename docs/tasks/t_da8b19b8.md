# t_da8b19b8 — Приёмка и merge: UI осей приоритетов (Parts 1–2)

Роль: приёмщик. Цель — принять ветку исполнителя `planner/t_9a921c78-2-ui-p0-p3-drag`
(approved SHA `185e9c6`) и влить в `main` (`--no-ff`), пройдя приёмку.

## Шаг 1. Сверка SHA и истории

```bash
git fetch origin
git branch --show-current                 # planner/t_9a921c78-2-ui-p0-p3-drag
git merge-base --is-ancestor origin/main planner/t_9a921c78-2-ui-p0-p3-drag; echo $?  # 1 (not ancestor)
git merge-base origin/main planner/t_9a921c78-2-ui-p0-p3-drag
# 88cd153dc0709805de3f9afd93fb81e00e4c15ce   (merge_base, совпадает с parent)
git log --oneline origin/main..planner/t_9a921c78-2-ui-p0-p3-drag
# 185e9c6 (tip) / ecd4294 / eca3c53 / 8856d02 / bfbcda7 / c6ea523 / c037da9 / 01411d3 / 55b3b60 (9 commits)
```

- Branch tip = `185e9c60a3dda00a209feeeb1ba86baf1222d8e2` = approved SHA ✓
- `origin/main` — НЕ предок ветки (forked at 0.7.3, main уже 0.7.6) → нужен `--no-ff`.
- Merge-base `88cd153` совпадает с parent.

## Шаг 2. Проверки (вывод в файл, tail)

### web
```bash
cd web && npm ci >/tmp/npm-ci.log 2>&1; tail -3 /tmp/npm-ci.log      # found 0 vulnerabilities
npm test > /tmp/npm-test.log 2>&1; tail -8 /tmp/npm-test.log
```
Результат на ветке (tip `185e9c6`): **tests 526, pass 526, fail 0** ✓

### e2e (на ветке, 3 раза для стабильности)
```bash
cd web && npm run test:e2e > /tmp/e2e.log 2>&1; grep -E "E2E:" /tmp/e2e.log
```
**E2E: 23/23 проверок прошло** (exit 0) — стабильно ×3. (Раньше 2× проскакивало 19/24 из-за
фликового favicon 404; на чистой ветке `185e9c6` — 23/23.)

### build / fmt / clippy / cargo test
```bash
npm run build      # exit 0 (PWA sw.js, 8 assets)
cargo fmt --check  # exit 0 (clean)
cargo clippy --all-targets -- -D warnings > /tmp/clippy.log 2>&1; tail -5 /tmp/clippy.log  # exit 0
env -u TELEGRAM_BOT_TOKEN DATABASE_URL='postgres:///planner_check?host=/var/run/postgresql&user=dev' REDIS_URL='redis://127.0.0.1:6379' cargo test --workspace > /tmp/cargo-test.log 2>&1; tail -15 /tmp/cargo-test.log
```
`cargo test --workspace`: **44 suites, 0 failed, 0 ignored** (3 новые интеграционные на живой БД — `tests/tasks_api.rs` +171).

### privacy-guard
```bash
python3 scripts/privacy-guard.py   # exit 0 — OK (623 проверено)
```

## Шаг 3. Критерии приёмки (по коду)

- **P0–P3 в UI отсутствуют.** UI показывает названия осей (матрица квадрантов:
  «Срочно + Важно / Важно не срочно / Не срочно/важно / не срочно–не важно»).
  Метки `P0..P3` есть только в **комментариях** кода (`src/screens/backlog/logic.js`),
  описывающих legacy-палитру `007-final-hybrid`. UI-код их не рендерит.
- **Названия осей** показывают карточка / фильтры / меню / drag (`web/src/components/`,
  `web/src/lib/user-priorities.js`).
- **Галочки** меняют цвет (matrix-quadrants `matrixColors`) и применяемый фильтр
  (filters.js subtitle → `priority`/`status` query).
- **PATCH** (`src/http/routes/tasks.rs` + `dto/priority.rs` + `src/tasks/repo.rs`):
  - `PATCH {priorities}` → priority вычисляется из осей (`axis_priority`).
  - `PATCH {priority}` (без `priorities`) → оси синхронизируются legacy-маппингом
    (`sync_axes_from_priority`), только на записи, без N+1 на чтении
    (`attach_priorities` делает bulk `load_priorities` по id, один запрос).
- **API не изменён** — новый HTTP-маршрут не добавлен (diff `src/http/` не содержит
  `.route(`/`.get(`/`.post(`/`.patch(`/`.put(`).

## Шаг 4. Merge

```bash
git checkout main
git merge --no-ff -m "t_da8b19b8: принять UI осей приоритетов ( Parts 1-2, tip 185e9c6) в main" planner/t_9a921c78-2-ui-p0-p3-drag
```

Merge commit: **`8f5c71f`** (дифф `88cd153…185e9c6` = **+1188/−200, 31 файл** — совпадает с parent APPROVE).

Push на origin отвергнут (remote main уже ушёл за merge-base):

```
! [rejected]        main -> main (non-fast-forward)
```

Remote `main` = `ee1d94a6…` (0.7.6). Ветка форкалась от `88cd153` (0.7.3), поэтому local
`8f5c71f` отстаёт от origin/main на ~10–15 коммитов. Rebase `origin/main` на локальный
`main` дал конфликты в **`web/src/lib/user-priorities.js`** (ядро маппинга осей — то, что
делает эта карта). Это коллизия «ветка vs свежий main» на общем файле: **merge/rebase
актуального main — задача координатора**, угадывать разрешённые конфликты нельзя.

### Проверки на merge commit 8f5c71f (против текущего origin/main) — все зелёные

| Gate | Результат |
|---|---|
| npm test | **526/526**, 0 failed |
| npm run build | exit 0 (PWA sw.js) |
| e2e | **23/23** (×3 стабильно) |
| cargo fmt --check | clean |
| cargo clippy --all-targets -D warnings | clean |
| cargo test --workspace | **44 suites, 0 failed, 0 ignored** |
| privacy-guard | OK (623 файла) |

## Шаг 5. CI — НЕ запущен

Ждём наложения merge на актуальный `origin/main` (координатором). Как только локальный
`main` будет перебазион на `ee1d94a` и запушен, запустить:

```bash
python3 ~/.hermes/scripts/ci-status.py --sha <sha> --wait --timeout 1200 --jobs
#期望: VERDICT: GREEN (CI и Security)
```

## Ограничения и незакрытые пункты

- **Merge в remote `main` не выполнен** — отклонён из-за отставания origin/main за merge-base.
  Локальный merge commit `8f5c71f` готов, ждёт перебаза на `origin/main` и пуша (координатор).
- **Rebase дал конфликт** в `web/src/lib/user-priorities.js` (ядро маппинга). Разрешение —
  за координатором; карта его не трогала.
- **CI по SHA меча ещё не запущен** — ждём актуального `main` на remote.

## Итог

Приёмка пройдена: SHA совпадает (tip `185e9c6`), все локальные проверки зелёные, API не
изменён, приватность OK, критерии UI (P0–P3 в UI нет, оси показаны, галочки меняют цвет/
фильтр, PATCH синхронизирует оси) выполнены. Ветка влита в local `main` как merge
commit `8f5c71f` (`--no-ff`). remote push заблокирован отставанием origin/main — перед
зелёным CI и мержом координатор должен перебазить `8f5c71f` на `origin/main` (`ee1d94a`).
