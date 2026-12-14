# Планир 0.4.1 — волна 0.4.0 целиком в `main`

0.4.1 — это `v0.4.0` плюс все карты волны, которые приёмка закрыла, но ветки которых не были
влиты в `rc-0.4.0`/`main`. Код и отчёты сохранились на ветках в `origin`, поэтому 0.4.1 собирает
их вместе; поведение 0.4.0 не меняется.

## Что вошло (по сравнению с 0.4.0)

**0.4.0-1 · sqlx 0.8 → 0.9, RUSTSEC-2026-0459** — уже был в 0.4.0 (`sqlx 0.9.1`).
**0.4.0-2 · chrono-проверка** — уже был в 0.4.0 (риск зафиксирован).

Новые в 0.4.1:

- **0.4.0-3 · хост-хардненинг**: `deploy/hardening/apply.sh`, `nftables.conf`,
  `planner-hardening.conf`, README — эмпирически проверенный порядок применения.
- **0.4.0-4 · STT GigaAM**: отчёт живой приёмки против `gigaam-rnnt` на macstudio
  (кода в репозитории нет — провайдер внешний).
- **0.4.0-5 · staging-вебхук**: `deploy/staging/webhook-check.sh`
  (`setWebhook`/`getWebhookInfo`/`deleteWebhook`, `--dry-run`) + README.
- **0.4.0-6 · MinIO round-trip**: `deploy/staging/s3-roundtrip.sh` — put/get/delete,
  проверка `Content-Type`/размера и 403 на анонимный GET.
- **0.4.0-7 · живой extract**: 14 фикстур `deploy/fixtures/extract/P01…P14.json`,
  `deploy/staging/extract-eval.py`, `examples/extract_eval.rs`.
- **0.4.0-8 · очистка кэша**: `deploy/hardening/cache-clean.sh` +
  `planner-cache-clean.service`/`.timer` (user-юниты, без root).
- **0.4.0-9 · сертификаты Минцифры**: бандл НУЦ в `deploy/certs/`, установка в образ на этапе
  сборки (`update-ca-certificates`), документация по обновлению.
- **0.4.0-10 · требования Mini App**: CSP-middleware в `src/http/static_files.rs`, контрактный
  тест `tests/static_headers.rs`, `deploy/staging/miniapp-smoke.py`,
  `docs/ops/miniapp-requirements.md`.

## Проверка

- `cargo fmt --check` — exit 0.
- `cargo clippy --all-targets -- -D warnings` — exit 0.
- `cargo test --workspace` — зелёный (в CI, с живыми PostgreSQL 18 и Redis).
- `cargo deny check` — advisories/bans/licenses/sources ok.
- `web`: `npm test` 288/288, `npm run build` — exit 0.

## Раскатка

Образ публикуется по тегу в `ghcr.io/sa100h/planir` (`release.yml`), прод обновляется
`podman auto-update`. Откат — тег `v0.4.0`.
