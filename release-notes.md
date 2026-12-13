# Планир 0.4.0 — релиз волны 0.4.0

0.4.0 — релиз поверх v0.3.12: волна 0.4.0 (sqlx 0.9 + chrono-проверка) + всё, что ушло в `main`
(релизы 0.3.8–0.3.12).

## Что вошло (сборка из `origin/rc-0.4.0` + `origin/main`)

**0.4.0-1 · sqlx 0.8 → 0.9, закрытие RUSTSEC-2026-0459 (t_0abd65b9 / t_7d883585)**
- Merge `task/0.4.0-sqlx-0-9` в `rc-0.4.0`: `sqlx` 0.9.1 (`sqlx-core`, `sqlx-postgres`, `sqlx-macros-core`).
- `cargo deny check` — advisories/bans/licenses/sources ок; `RUSTSEC-2026-0459` закрыт.

**0.4.0-2 · Проверка обновлений chrono — риск остаётся (t_4734ade1)**
- Merge `task/0.4.0-chrono-to-time` в `rc-0.4.0`: chrono-проверка, риск остаётся (зафиксировано).

Изменено в rc-0.4.0: 5 коммитов над `main` (0.3.12).

Из `main` (0.3.8–0.3.12): единый часовой пояс пользователя везде, кнопка «+», свайпы на задачах,
описание задачи дословный транскрипт, отчёт релиза 0.3.12.

> Примечание: карты волны 0.4.0, чей код НЕ слит в `rc-0.4.0` (0.4.0-3 хост-хардненинг,
> 0.4.0-4 STT GigaAM, 0.4.0-5 staging webhook check, 0.4.0-6 minio S3 round-trip, 0.4.0-7,
> 0.4.0-8 очистка кэша, 0.4.0-10 Mini App host reqs, P10-T3 сертификаты Минцифры),
> в этот релиз НЕ входят — их ветки не слиты в rc-0.4.0. См. отчёт карты и комментарий координатору.

## Проверка (rc-0.4.0 @ 76d8c3a + origin/main)

- `cargo fmt --check` — exit 0.
- `cargo clippy --all-targets -- -D warnings` — exit 0 (один future-incompat warning про proc-macro-error2,
  не ошибка).
- `cargo test --workspace` — все пакеты ok (0 failed).
- `cargo deny check` — advisories ok, bans ok, licenses ok, sources ok.
- `web`: `npm test` — 288/288 pass, `npm run build` — exit 0.

## Раскатка

Образ публикуется автоматически по тегу (`release.yml` → `publish-image`) в
`ghcr.io/sa100h/planir`; прод обновляется вручную. Откат — предыдущий тег (v0.3.12).
