# Ревью матрицы: drag, drop, reorder, клавиатура (t_ff5431fa)

**Ветка исполнителя:** `planner/t_77c66e79-ui-0.7.11-open-ui` (tip `4ac5c8e`)
**База:** `origin/main` (`bede884`)
**Дата:** 2026-12-27
**Вердикт:** CHANGES REQUESTED — 2 major, 4 minor. Гейты зелёные, но undo приоритета не
работает, а оптимистичный перенос не двигает карточку, пока не вернётся сервер.

> В теле карты назван исполнитель `task/t_251c30b9` — это ветка отчёта (только
> `docs/tasks/t_251c30b9.md`); реальная реализация — `planner/t_77c66e79-ui-0.7.11-open-ui`
> (коммиты `6345443`, `da1e33e`, `b35f5c8`, `4ac5c8e`). Ревью выполнено против неё.

## Команды и вывод

```bash
git fetch origin --quiet
git log --oneline origin/main..origin/planner/t_77c66e79-ui-0.7.11-open-ui
# 4ac5c8e docs(tasks): t_77c66e79 — report for UI 0.7.11 implementation
# b35f5c8 feat(web): 0.7.11 task 3 — calendar month/week toggle, month picker title button, week view
# da1e33e feat(web): 0.7.11 task 2 — matrix drag quadrant highlight, undo toast, keyboard move button
# 6345443 feat(web): 0.7.11 task 1 — swipe undo toast, menu items 'tomorrow'/'done', collapse animation
# e365c07 t_77c66e79: WIP сторожа коммитов

git diff --stat origin/main..origin/planner/t_77c66e79-ui-0.7.11-open-ui
# 9 files changed, 692 insertions(+), 25 deletions(-) — тестовых файлов нет

# В свежем worktree (без node_modules): npm test → 529/545, 9 fail
# — все ERR_MODULE_NOT_FOUND '@tma.js/sdk' (standalone/tma-shell, sw) — артефакт среды.
# После npm ci:
cd web && npm ci && npm test
# ℹ tests 545 / ℹ pass 545 / ℹ fail 0
cd web && npm run build        # ✓ built in 171ms
cd web && npm run test:kit     # UI-KIT: 6/6 проверок прошло
cd web && npm run test:e2e     # E2E: 26/26 проверок прошло
python3 scripts/privacy-guard.py  # privacy-guard: OK (648 файлов проверено)
node --test test/drag-overlay.test.js test/matrix-view.test.js \
  test/matrix-quadrants.test.js test/task-menu-sheet.test.js test/axis-priority.test.js
# ℹ tests 45 / ℹ pass 45 / ℹ fail 0  (старый drag 0.4.5 и матрица не сломаны)
git diff --check origin/main..origin/planner/t_77c66e79-ui-0.7.11-open-ui
# trailing whitespace в docs/tasks/t_77c66e79.md:3-5 (косметика, minor ниже)
```

## Findings major

### M1. Undo переноса в квадрант — no-op (drag и меню)

`setTaskPriority` возвращает `{ task, prevPriority }`, где `task` — исходный объект
до переноса (optimisticUpdate не мутирует его, `flow.js:403,429`), а `prevPriority`
— его же `task.priority`. В `index.js:302` и `index.js:334` undo-тост вызывает
`undoTaskPriority(ctx, result.task, result.prevPriority)` → `setTaskPriority`
отклоняет вызов проверкой `value === task.priority` (`flow.js:402`) и возвращает
`null`. Кнопка «Вернуть» ничего не делает ни для drag, ни для меню приоритета.
Серверный PATCH осей (`src/tasks/repo.rs:689` `sync_axes_from_priority`) тут ни при
чём — клиент вообще не отправляет запрос. Нужно возвращать актуальную задачу
(из `state.tasks` после сохранения) либо передавать целевой приоритет и сравнивать
с текущим состоянием, а не со снимком до действия.

### M2. Оптимистичный перенос не двигает карточку и не обновляет счётчики

`setTaskPriority` оптимистично патчит только `priority` (`flow.js:408`), но
`groupMatrix`/`taskAxisValues` (`logic.js:236-262,381-393`) при непустом
`task.priorities` игнорируют legacy `priority`. После первого PATCH сервер
синхронизирует оси (`repo.rs:681-689`), и задача получает `priorities` в ответе
(`attach_priorities`). Дальше: карточка остаётся в старом квадранте, счётчики
(`matrix-view.js:95`) не меняются до ответа сервера; в офлайн-ветке outbox
(`flow.js:415-419`) тост «Перенесено в квадрант» показывается, а карточка
остаётся на месте до ресинка. Исправить: в оптимистичном патче пересчитывать
`task.priorities` из нового приоритета (таблица `LEGACY_AXIS` / `axis_values_from_priority`).

## Findings minor

- **m1. Подсветка цели без aria.** `data-drop-target` есть (`drag-overlay.js:113-121`,
  CSS `styles.css:.quad[data-drop-target]`), но нет класса/атрибута для скринридера
  и `aria-live` объявления цели; зона оверлея получает `drag-zone-active` (0.4.5).
  Оверлей `.drag-overlay` (inset: 0, затемнение 0.62) ложится поверх `.quad`, поэтому
  подсветка видна приглушённо. Плавающая плашка/тень — существующий `drag-ghost`
  (`styles.css:2200`), нового кода нет.
- **m2. Вложенный интерактив в `matrix-view.js:57-75`.** Кнопка «⇄» — `<span role=button>`
  внутри `<button class=q-item>` (невалидная вложенность); работает за счёт
  `stopPropagation`, но для AT вложенная кнопка хуже отдельной. Drag handle как
  отдельный элемент отсутствует — весь long-press на карточке (как и в 0.4.5).
- **m3. Нет тестов на новые поведения.** В диффе 9 файлов, ни одного `web/test/*`:
  `data-drop-target`, `q-move-btn`, `showUndoToast`, `undoTaskPriority`, `onMoveTo`
  в тестах/e2e не упомянуты (`git grep` → NO HITS). Сломанный M1 так и прошёл.
- **m4. Текст тоста и мёртвый код.** `index.js:300` — «Перенесено в квадрант»
  без названия квадранта; `index.js:297` — неиспользуемая `const prevPriority`.
  `git diff --check` — trailing whitespace в `docs/tasks/t_77c66e79.md:3-5`.

## Ответ по каждому пункту

| Пункт | Вердикт | Основание |
|---|---|---|
| Перенос между квадрантами, плавающая плашка/тень | Частично | Drag 0.4.5 + `drag-ghost`/`q-item-dragging` работают; сервер синхронизирует оси; оптимистично карточка не двигается (M2) |
| Подсветка цели: `data-drop-target`/класс/aria | Частично | `data-drop-target` + CSS есть, снятие в cleanup; aria нет (m1) |
| Обновление счётчиков | Частично | `items.length` после render; при оптимистичном переносе — запаздывает (M2) |
| Undo с возвратом прежних осей/приоритета | **Нет** | M1: undo no-op для приоритета; undo статуса (`undoTaskStatus`) — корректен по механике |
| Перестановка внутри квадранта: линия/placeholder, сохранение порядка | Нет, оговорено | API поля `order` нет (`grep` по `src/tasks`, `logic.js` — пусто); отчёт исполнителя фиксирует ограничение — соответствует пункту |
| Клавиатурная/кнопочная альтернатива, drag handle | Частично | Кнопка «⇄» (Enter/Space) открывает меню с приоритетами; отдельная ручка drag нет (m2) |
| Старый drag 0.4.5 и тесты матрицы не сломаны | Да | 45/45 целевых тестов, 545/545 общий прогон после `npm ci`, e2e 26/26 |
| Сверка с `open-ui-references.md` (1827049989, 1950836914) | Частично | 1827049989: подсветка + undo (undo сломан); 1950836914: reorder не реализован, кнопок «выше/ниже» нет. Код/ассеты из 21ar/open-ui не скопированы (только идеи) |

## Что не проверялось

Живой E2E на устройстве (тач long-press в Telegram WebView) и серверный сценарий
с реальным PostgreSQL — вне стенда этого ревью; проверено по коду и unit/e2e-гейтами.
