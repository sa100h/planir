# Планир 0.4.7 — long-press перетаскивание по зонам + E2E smoke в браузере

0.4.7 — перетаскивание задачи по зонам матрицы (long-press) и E2E smoke в реальном
браузере. Карточка (список и матрица) при длительном нажатии (350 мс без движения
> 12 px) поднимается: оверлей с призрачной копией следит за пальцем, зоны P0–P3 +
«Удалить» подсвечиваются по координатам pointer-события (вкл. touch через capture),
отпускание над зоной — смена приоритета, над «Удалить» — удаление с подтверждением
(confirmAction). Свайпы 0.4.3/0.4.4 без регресса (таймер отменяется при движении > 12 px).

## Что вошло (`v0.4.6..HEAD`)

- **`web/src/components/drag-overlay.js`** (новый): long-press 350ms, отмена по движению
  > 12px, оверлей с 4 зонами P0–P3 + «Удалить», ghost-копия с заголовком, вибрация
  10ms при захвате, `isDragging`/`wasDrag`/`consumeSuppress`/`cancel`.
- **`web/src/components/task-item.js`**: `attachTaskDrag` (long-press), опциональный `onDragAction`.
- **`web/src/screens/backlog/index.js`**: `onDragAction` → `setTaskPriority(...)` (число) /
  `removeTask` с confirmAction для `delete`; отмена — no-op.
- **`web/src/screens/backlog/matrix-view.js`**: тот же overlay для `q-item` в матрице
  (`touch-action: pan-y` для скролла).
- **`web/src/styles.css`**: стили оверлея/зон/ghost.
- **`web/test/drag-overlay.test.js`** (новый): 10 сценариев + тест на ненулевой rect
  (TDZ-фикс: setGhostPosition/setZone объявлены до первого использования).
- **Web E2E smoke** (`web/e2e/smoke.mjs`, 225 строк): headless Chromium, 7 проверок
  (открытие/клики видов/меню+тема/редактирование/создание+регресс 0.4.3/0.4.4, нулевые
  console.error/pageerror), скрипт `npm run test:e2e`, шаг E2E в CI-джобе `web`.
- **`docs/v0.4.5-drag-tz.md`**, **`docs/tasks/0.4.5.md`**, **`docs/tasks/web-e2e-smoke.md`**: ТЗ,
  приёмка и отчёт (merge bd36c82).

## Проверка

- `web`: `npm test` — **318/318 pass**; `npm run build` — exit 0 (175 модулей, bundle
  146.79 kB / gzip 43.86 kB); `npm run test:e2e` — **7/7** в headless Chromium.
- `cargo fmt --check` — ok.
- `main` `b320ed1`: CI run #49747410979 — success (все 8 джобов: audit, deny, web, fmt,
  clippy, test, build-release, stand); Security run #49747411074 — success.
- Контрасты/test-численность long-press — см. `docs/tasks/0.4.5.md` (318/318, 7/7, CI green).

## Раскатка

Образ публикуется по тегу в `ghcr.io/sa100h/planir` (`release.yml`), прод обновляется
`podman auto-update`. Откат — тег `v0.4.6`.
