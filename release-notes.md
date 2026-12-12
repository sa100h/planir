# Планир 0.3.10 — быстрые свайпы на задачах

0.3.10 — релиз поверх v0.3.9: **быстрые свайпы на карточке задачи** в списке (вправо →
выполнить, влево → меню действий).

## Что вошло (сборка из `v0.3.9..HEAD`)

**0.3.0-10 · Быстрые свайпы на задачах (вправо=выполнить, влево=меню действий) (t_5a67af7c)**
- `web/src/components/task-swipe.js` (новый) — чистый модуль переходов свайпа (порог 48px, ось X):
  сдвиг вправо ≥ порога → `done`, влево ≥ порога → `menu`, иначе `none`.
- `web/src/components/task-item.js` — карточка стала свайпабельной (pointer-события, `touch-action: pan-y`,
  визуальные индикаторы, тап без сдвига → `onOpen`, сдвиг ниже порога подавляет клик).
- `web/src/components/task-menu-sheet.js` (новый) — bottom-sheet меню действий: Редактировать /
  Приоритет P0–P3 / Удалить (с подтверждением на стороне вызывающего), клик по маске закрывает.
- `web/src/screens/backlog/flow.js` — `doneTask` (оптимистично, `PATCH /tasks/{id}/status=done`, вибро, откат
  при ошибке), `setTaskPriority` (`PATCH /tasks/{id}`), `removeTask` (`confirmAction`, `DELETE /tasks/{id}`).
- `web/src/screens/backlog/index.js` + `logic.js` — свайпы подключены через `onDone`/`onMenu`, `menuTask` в state.
- `web/src/styles.css` — индикаторы свайпа и стили меню-листа (тёмная и светлая тема).
- Тесты: `task-swipe.test.js` (14) + `task-menu-sheet.test.js` (7).
- `docs/tasks/0.3.10.md` — отчёт карты.

Изменено 10 файлов (~1035 вставок, 8 удалений).

## Проверка

- `main` @ f2c2289 (merge 0.3.0-10): `CI` и `Security` — **success** (прогоны 07:40:28 по голове main,
  id 48948184739 / 48948184788).
- По приёмке карты (CI): `cargo deny` ok, `npm test` 284/0, `npm run build` exit 0, `cargo fmt --check`,
  `cargo clippy --all-targets -- -D warnings` exit 0, `cargo test --workspace` 0 failed.

## Раскатка

Образ публикуется автоматически по тегу (`release.yml` → `publish-image`) в
`ghcr.io/sa100h/planir`; прод обновляется вручную. Откат — предыдущий тег (v0.3.9).
