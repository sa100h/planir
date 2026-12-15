# Планир 0.4.3 — свайп влево отменяет запись и НЕ создаёт задачу

0.4.3 — релиз исправления свайпа/«Отмены» в голосовом вводе. Свайп влево / «Отмена» /
`pointercancel` во время записи отменяют запись без создания задачи, без открытия экрана
создания и без отправки чего-либо. Регрессии зафиксированы в 4 тестах (4/4 — красные на
старом коде).

## Что вошло (по сравнению с v0.4.2, `git log v0.4.2..HEAD --oneline`)

- **t_c2887458 · 0.4.3 · Свайп/«Отмена»: НЕ открывать экран создания задачи**
  (`task/0.4.3-swipe-cancel-fix` → `main`, слияние `efe22b2`):
  - capture-слушатель `click` на предке кнопки «+» (`web/src/components/add-gesture.js`, +20) —
    нативный `click` после свайпа/отмены/`pointercancel` больше не доходит до dock;
    тап создаёт задачу только через `onText → show('create')`, дубль устранён одной фиксой.
  - `web/src/tma.js` (+4): удалено `onAdd: () => show('create')` из `createDock`.
  - `web/src/screens/voice/index.js` (+15): `confirm` и `recording` получают явные
    хендлеры (`onCancelConfirm` вместо `onCancel`), `elapsedTimer?.unref?.()` — Node завершается.
  - `web/test/voice-swipe-cancel.test.js` (+426): 4 регрессионных теста.
  - `docs/tasks/0.4.3-fix.md`: отчёт о находке, починке и регрессиях.

## Проверка

- `web`: `npm test` 294/294, `npm run build` — exit 0 (141.95 kB JS, 22.32 kB CSS).
- `cargo fmt --check` — exit 0.
- `cargo clippy --all-targets -- -D warnings` — exit 0.
- CI на `origin/main` @ `efe22b2`: 11 check-runs — 10 success, `stand` skipped (k6/restore-drill не запустился).

## Раскатка

Образ публикуется по тегу в `ghcr.io/sa100h/planir` (`release.yml`), прод обновляется
`podman auto-update`. Откат — тег `v0.4.2`.
