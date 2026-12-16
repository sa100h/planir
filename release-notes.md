# Планир 0.4.8 — запрет масштабирования Mini App

0.4.8 — запрет масштабирования страницы Mini App: зум пальцами и двойным тапом отключены,
заодно устранены «прыжки» и горизонтальная перегрузка макета на узких экранах.

## Что вошло (`v0.4.7..HEAD`)

- **`web/index.html`** — `<meta name="viewport">`: добавлены `maximum-scale=1, minimum-scale=1,
  user-scalable=no` (остались `width=device-width, initial-scale=1, viewport-fit=cover`).
- **`web/src/styles.css`** — новый блок «Запрет масштабирования и «прыжков»»:
  `html, body { width: 100%; max-width: 100vw; overflow-x: hidden; }` + `@supports (overflow: clip)`
  с `overflow-x: clip`; `touch-action: manipulation` у корневых интерактивных элементов
  (`button, a, [role="button"], .task-item, .q-item, .cal-day, .cal-nav, .chip-ico, .sq-btn, .v-btn,
  .gantt-bar, .drag-zone, .pop-row, .cancel-btn, .icon-search-btn, .sheet-tag, .sheet-segment,
  .seg-3-btn`) — inline `touch-action: pan-y` у карточек и `none` у записи остаются приоритетными;
  `max-width: 100%` у `main, .shell, .shell-body, .matrix, .cal, .gantt-body, .task-list, .q-list, .sheet`;
  `overflow-wrap: anywhere` у заголовков/описаний/чипов/мета-строк.
- **`web/test/viewport.test.js`** (новый): статический тест (node --test) — meta-viewport,
  overflow-x, touch-action-правило, отсутствие жёстких px-ширин, fallback `@supports (overflow: clip)`.
- **`web/e2e/smoke.mjs`** — check 8 (no zoom / no horizontal overflow): meta-viewport вживую,
  `touch-action: manipulation` у button, `scrollWidth <= clientWidth + 1`.
- **`docs/tasks/0.4.8-mini-app-no-zoom.md`** — отчёт приёмки.

## Проверка

- Локально: `npm test` — **323/323** (318 + 5 viewport); `npm run build` — ✓ 118 ms;
  `npm run test:e2e` — **8/8** проверок (включая check 8).
- CI @ fb23e9d: 8/8 job — **success** (`CI` 49760528133), Security — success (49760528241).

## Ограничения

- Настоящая iOS-клавиатура и реальные Telegram-iOS/Android не проверялись (нет устройств);
  на iOS `user-scalable=no` может игнорироваться — зум блокируется и meta, и `touch-action`.
