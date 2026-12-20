# Security: npm audit в CI + актуализировать deploy/accepted-risk.md

Дата: 2026-12-20. Карта `t_c7ab137c`.

## Что изменено

1. **`.github/workflows/ci.yml`** (джоба `web`): после шага `npm ci` добавлен шаг
   **npm audit (порог high)** — `npm audit --audit-level=high`. Гейт валит прогон
   при любом high/critical в npm-зависимостях Mini App (в т.ч. при регрессии,
   как `vite` GHSA-p4f5-76q4-ffq7, которую этот гейт теперь ловит до мержа).
2. **`deploy/accepted-risk.md`** (секция «Принятый риск по скану образа»):
   актуализирован скан образа `ghcr.io/sa100h/planir:0.7.0` (Trivy 0.75.0, дата
   2026-12-20): **50 строк = 15 уникальных HIGH-CVE, 0 CRITICAL** (было: 43 строки,
   8 уникальных, база от 2026-10-12). В таблицу добавлены 6 CVE в `libsqlite3-0`
   (CVE-2026-119373/119374/119379/119586/154739/154740, версия 3.46.1-7+deb13u2) и
   новый dpkg CVE-2026-91094 (dpkg 1.22.22). Для всех 15 fixed-версий в репозитории
   Debian **отсутствуют** (`FixedVersion` пуст у всех) — зафиксировано в тексте.
   Дата пересмотра обновлена: 2027-01-20 или при изменении `Dockerfile`.

## Проверки (локально, в worktree)

- `cd web && npm audit --audit-level=high` → `found 0 vulnerabilities`, exit 0.
- `python3 scripts/privacy-guard.py` → OK (591 файлов).
- `cargo audit` / `cargo deny check` — не затронуты: Rust-зависимости не
  менялись.

## Скан образа (Trivy)

`trivy image --severity CRITICAL,HIGH --no-progress ghcr.io/sa100h/planir:0.7.0`
→ Total: 50 (HIGH: 50, CRITICAL: 0); уникальных CVE — 15 (см. таблицу в
`deploy/accepted-risk.md`).

## Не сделано / ограничения

- Fixed-версии в Debian для 15 HIGH-CVE отсутствуют — риск принят и зафиксирован,
  закрытие через обновление базового образа `debian:trixie-slim`.
- `npm audit` проверяет только npm-дерево Mini App (`web/`), не Rust-зависимости —
  для них гейт `cargo audit` (джоба `audit` в ci.yml) уже есть.

## CI

- main @ 971bffc (merge `--no-ff`, ветка `planner/t_c7ab137c-…` влита).
- CI run `50598049092` — **completed / success** (9/9: privacy, fmt, clippy, test, audit, deny, web, build-release, stand). Джоба `web` включает новый шаг `npm audit (порог high)`.
- Security run `50598049142` — **completed / success** (Секреты и ПДн, Скан образа и живость бинарника; load — skip по workflow_dispatch).
- Ветка после мержа остаётся на origin как историческая ветка задачи; мерж в `main` сделан прямым пушем `HEAD:main`.
