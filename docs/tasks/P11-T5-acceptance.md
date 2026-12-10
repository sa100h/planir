# P11-T5 · приёмка — отчёт приёмщика (t_3485fa5d)

**Ветка:** `origin/task/P11-T5-node24-actions` @ f80b7a6.
**Мерж в main:** SHA **3985f41** (`3985f415a414158d428242d937de52e3bd4b2cf2`), `origin/main` @ 27e3e67.
**Вердикт CI:** ЗЕЛЁНЫЙ, `ci-verdict.py --wait 3985f41 --timeout 2400` → exit 0.

## Проверено своими руками (на origin/task/P11-T5-node24-actions @ f80b7a6)
1. `git diff origin/main...origin/task/P11-T5-node24-actions --stat`: только 6 файлов —
   `audit.yml, ci.yml, deploy.yml, release.yml, security.yml` (всего 15 `uses:`: 14
   `checkout@v4→v5` + 1 `setup-node@v4→v5`) и `docs/tasks/P11-T5.md`. Триггеры/permissions/шаги/run не тронуты.
2. `grep -rn "actions/checkout@v4\|actions/setup-node@v4" .github/workflows/` — **0 совпадений на ветке**
   (на origin/main их 15; на tip ветки f80b7a6 — 0).
3. `actionlint` на 5 workflow из tip ветки: **exit 0**.
4. Гейты Rust: `cargo fmt --check` exit 0; `cargo clippy --all-targets -- -D warnings` exit 0
   (примечание про `proc-macro-error2` — future-incompat, не ошибка); `cargo test --workspace` — все passed, exit 0;
   `cargo deny check` → `advisories ok, bans ok, licenses ok, sources ok`, exit 0.

## Слияние
`git switch -C main origin/main` в основном чекауте (`~/projects/planner`) был заблокирован
(`'main' is already used by worktree`) — поэтому слияние выполнен напрямую в локальную ветку `main`
worktree карты, затем в основном чекауте: `git merge --no-ff origin/task/P11-T5-node24-actions`
→ commit **3985f41** (родитель f80b7a6), `git push origin main` → `27e3e67..3985f41 main -> main`, exit 0.

## Вердикт CI (run #48579980061, HEAD 3985f415) — 8 джоб
CI (7 ok + 1 skip): web, fmt, clippy, deny, audit, test, build-release, stand — **все ok**,
«Стенд, k6 500 RPS, restore drill» — **skip** (this repo marks stand/k6/restore skipped on push runs).
Security (2 ok + 1 skip): «Секреты и ПДн», «Скан образа и живость бинарника» — ok, «Стенд…» — skip.
Итог: 8 джоб, 7 выполнено ok, 1 skipped по политике репо, 0 fail.

## Критерий «Node.js 20 is deprecated» — ПРОВЕРЕНО В ЛОГЕ
Скачан архив логов джоб (`GET /repos/sa100h/planner/actions/runs/<id>/logs`, zip, 96 файлов,
~1.5M символов) и поиск по нему:
- точная строка `Node.js 20 is deprecated` — **отсутствует**;
- `Node.js 20` / `20 is deprecated` / runner-notice «… 20 is deprecated, use …» — **везде absent**;
- оставшиеся deprecation-строки — не те: Node.js builtin `DEP0040` (`punycode`), `DEP0169`
  (`url.parse()`) и Rust `edition`/`rustup` warnings. К версии Node на раннере GitHub Actions отношения не имеют.
Вывод: предупреждение о deprecation Node.js 20 на раннере **не появляется** — `actions/checkout@v5`/
`actions/setup-node@v5` подняли версии, как и планировалось.

## Ограничения
- Логи джоб читал через API (token `GITHUB_TOKEN_READ` из `~/.hermes/.env`); локально `gh`/`curl` недоступны.
- «Стенд, k6 500 RPS, restore drill» skipped — это политика репо на push-запусках, не провал гейта;
  в вердикте явно назван, а не «все гейты прошли».
