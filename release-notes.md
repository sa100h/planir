# Планир 0.3.11 — кнопка «+»: зелёная в покое, красная при записи/фиксации

0.3.11 — релиз поверх v0.3.10: **кнопка «+» в нижней панели** — зелёный фон в покое
(idle), красный фон при записи (`recording`) и при фиксации (`locked`).

## Что вошло (сборка из `v0.3.10..HEAD`)

**0.3.0-11 · Кнопка «+»: зелёная в покое, красная при записи/фиксации (t_15b94352)**
- `web/src/styles.css` (+13/-1):
  - `:root` (тёмная тема): `--success: #2f9e44`, `--success-text: #ffffff`;
    `body.theme-light`: `--success: #1e7e34`, `--success-text: #ffffff`.
  - `.sq-btn.sq-add` (idle): фон `var(--success)`, прозрачная рамка, иконка `var(--success-text)`;
    `:active` — лёгкий затемнение (`filter: brightness(0.92)`). Работает в обеих темах.
  - `.sq-btn.recording`: фон `#2f8f3d` → `var(--danger)` (раньше запись красит кнопку в зелёное).
  - `.sq-btn.locked`: оставлена красной (`var(--danger)`), белая иконка; пульс в `recording` — JS (scale), не трогался.
- `web/test/add-gesture.test.js`: +4 теста (idle/recording/locked/отмена/остановка) — всего 288.
- `web/src/components/add-gesture.js` — БЕЗ изменений логики (`restoreButton()` и пульс не трогались).
- `docs/tasks/0.3.11.md` — отчёт карты.

Изменено 3 файла (+153/-1).

## Проверка

- `main` @ fd72aea (merge `task/0.3.11-fab-color`): `CI` и `Security` — **success**
  (`fmt`, `clippy`, `web`, `audit`, `deny`, `test`, `build-release`, `stand`;
  Security: Секреты и ПДн, Скан образа и живость бинарника — OK; скип «Стенд/k6/restore» — ожидаемый).
- По приёмке карты (CI): `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test --workspace` 540/540, `cargo deny check` ok, `npm test` 288/288, `npm run build` exit 0.

## Раскатка

Образ публикуется автоматически по тегу (`release.yml` → `publish-image`) в
`ghcr.io/sa100h/planir`; прод обновляется вручную. Откат — предыдущий тег (v0.3.10).
