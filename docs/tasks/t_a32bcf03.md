# Релиз 0.4.0 — отчёт (t_a32bcf03)

**Статус:** незавершён — тег v0.4.0 НЕ поставлен. Ожидает зелёного CI на `main`
(координатор подтверждает; воркер его не видит: нет gh, нет workflow-run tool).

## Что сделано

Шаг 0 (чистота): `git fetch --prune origin`, `git worktree prune`, `rm -rf target`,
`podman image prune -f` (3 образа). `df -h /` → Avail 26 ГБ ≥ 10 ГБ ✓.

Шаг 1: `origin/main` (89e652e, релиз 0.3.12) **полностью содержится** в `origin/rc-0.4.0`
(76d8c3a): `git merge --no-ff origin/main` → «Already up to date», конфликтов нет.
Важно: ветка `rc-0.4.0` занята основным чекаутом (`/home/junai/projects/planner`) —
switch невозможен, работа велась на локальной ветке `release-prep` (отпочкована от
`origin/rc-0.4.0`, те же 5 коммитов над main). Контент `rc-0.4.0` в этих работах
не менялся.

Шаг 2 (гейты, rc-0.4.0 + origin/main):
- `cargo fmt --check` — exit 0
- `cargo clippy --all-targets -- -D warnings` — exit 0 (один future-incompat warning про
  `proc-macro-error2` — предупреждение, не ошибка)
- `cargo test --workspace` — все пакеты ok, 0 failed
- `cargo deny check` — advisories ok, bans ok, licenses ok, sources ok
- `cd web && npm test` — 288/288 pass (сначала 1 fail: `npm ci` не был запущен — `@tma.js/sdk`
  не найден; после `npm ci` — зелёные)
- `cd web && npm run build` — exit 0 (dist/index.html 1.35 kB, JS 139.92 kB, CSS 21.42 kB)

Шаг 3: версия поднята 0.3.12 → 0.4.0 (`Cargo.toml` + `Cargo.lock`), `release-notes.md`
переписан под 0.4.0 (список карт волны + числа гейтов). Закоммичено в `release-prep`
(771fe36, ce3675a).

Шаг 4: `release-prep` слита в `main` (merge --no-ff e720609). `main` запушен в origin
(89e652e..e720609). CI на push в `main` запущен, результат воркеру не виден (нет gh;
workflow-run tool отсутствует в MCP GitHub). **Тег v0.4.0 не стоит** — ждёт зелёного CI.

Шаг 5 (тег): НЕ ВЫПОЛНЕН — без зелёного CI по правилам карты.

## Что не сделано и почему

- Тегирование v0.4.0 — требует зелёного CI на `main`. Статус CI не наблюдаем из воркера.
- Ветка `rc-0.4.0` в main-чекout НЕ получила версии/заметок/тега — её блокирует основная
  рабочая копия. Актёр (приёмщик) видит rc-0.4.0 БЕЗ версии 0.4.0 и заметок релиза.
  Решение/подтверждение — координатору.
- Карты волны 0.4.0, не слитые в `rc-0.4.0` (0.4.0-3 хост-хардненинг, 0.4.0-4 GigaAM STT,
  0.4.0-5 staging webhook check, 0.4.0-6 minio S3 round-trip, 0.4.0-7, 0.4.0-8 очистка кэша
  и таймер, 0.4.0-10 Mini App host reqs, P10-T3 сертификаты Минцифры), в этот релиз НЕ
  ВОШЛИ — их ветки не слиты, и карта не приказывает их сливать. См. комментарий.
