# R3 · Frontend: шапка с поиском, 6 иконок-фильтров и цветной список с датами

Карта t_dfbcaa8e · ветка `task/R3-backlog-list` (origin) · база `rc-0.2.0`
(origin/redesign не существует на remote — подтверждено при приёмке R2).

## Сделано

**Шапка** (`web/src/screens/backlog/index.js`): заголовок «Планир» слева,
кнопка `🔍` справа (`.icon-search-btn`, `aria-expanded`); по тапу раскрывается
строка поиска `.search-drawer` с вводом `.search-input`; фокус на вводе при
раскрытии. Новая функция `searchDrawer(state, {onSearchInput})`, `headerView`
с `.head-row`.

**Фильтры-иконки** (`web/src/components/filters.js`): 6 кнопок **без текста**
с счётчиком в правом верхнем углу (`.chip-ico .b`):
`📋` невыполненные (по умолчанию, `data-f="all"`), `🔥` P0 (`data-f="0"`),
`⚡` P1 (`data-f="1"`), `↑` P2 (`data-f="2"`, зелёный), `⏳` P3 (`data-f="3"`),
`✓` выполненные (`data-f="done"`).
- `📋` скрывает выполненные; `✓` показывает только выполненные.
- Поиск (`filterTasks`) — по заголовку и тегам, на клиенте; серверу уходит
  только `status=done` (✓) или `priority` (🔥/⚡/↑/⏳). `filterCounts` —
  счётчики (невыполненные по приоритетам и суммарно; выполненные — только в ✓).
- При смене иконки список перезагружается (`loadPage reset`), при наборе в
  поиске перерисовывается только `.list-tail` (инпут сохраняет фокус).

**Список** (`task-item.js`, `dom.js`):
- Цветные кнопки по категории: `task-item-p0`…`task-item-p3` (P0–P3),
  выполненные — `task-item-done` (серые, зачёркивание, `.chip` серый).
- Формат дат (`formatDue(iso, now)`): сегодня — `HH:MM сегодня`; не сегодня —
  `10 дек., 11:00` (с временем) и `10 дек., чт` (полночь). Файл `dom.js`
  мажора: `weekdayFormatter` добавлен, `timeFormatter` с `hour12: false`.

**Стили** (`styles.css`): новые переменные `--p0-bg/-bd/-tx` … `--done-*`
(тёмная/светлая тема), `.head-row`, `.icon-search-btn`, `.search-drawer`,
`.search-input`, `.chip-bar`, `.chip-ico` + `.b` (счётчик), активная иконка
— цветной фон категории; `.task-item-p0..p3`/`-done` (фон/рамка/заголовок/дата).
Убраны `.filters`/`.filters-row`/`.control`/`.control-search` (заменены
`.chip-ico`); `.screen-head` — колонок (заголовок + выпадающая панель).

**Тесты** (`web/test/`):
- `filters.test.js`: дефолт (📋), `buildQuery` (📋=пусто/✓+status=done/🔥⚡↑⏳+priority),
  `hasActiveFilters`, `filterTasks` (📋: без выполненных; ✓: только выполненные;
  приоритеты; поиск по заголовку/тегу, `#тег`, поиск соседствует с фильтром),
  `filterCounts` (невыполненные и по приоритетам, выполненные не считаются).
- `dom.test.js`: `formatDue` сегодня → `HH:MM сегодня`; не сегодня — `10 дек., 11:00`
  (с временем) и `10 дек., чт` (полночь); `formatFull`, `isOverdue` — прежнее.
- `backlog-logic.test.js`: `pageQuery` (📋=пусто на странице 1; ✓=status=done;
  иконки🔥/⚡/↑/⏳+priority; поиск не уходит на сервер), `listPlaceholder` (всё
  выполнено при 📋 → empty; поиск ничего не нашёл → empty), `emptyHint`
  (фильтр активен → про фильтры; задачи есть → «всё выполнено»).

## Команды и вывод (worktree `/home/dev/projects/planner/.worktrees/t_dfbcaa8e`)

```
cd web && npm ci --prefer-offline
  → 8 packages funding, found 0 vulnerabilities
npm test
  → tests 185 | pass 185 | fail 0
  → (dom.test.js: +7 новых; filters.test.js: переписан под новые фильтры;
     backlog-logic.test.js: +1 placeholder/+1 emptyHint)
npm run build
  → dist/index.html 1.41 kB (gzip 0.84 kB)
  → dist/assets/index-*.css 10.66 kB (gzip 2.78 kB)
  → dist/assets/index-*.js 109.64 kB (gzip 32.89 kB)
```

168→185 тестов: 185 pass, 0 fail. Build exit 0.

## Ограничения

- Поиск и счётчики клиентские (не серверные): список грузится с пагинацией,
  счётчики считаются по загруженной странице (max 50). Фильтр-иконка —
  отдельный запрос через `loadPage(reset: true)`, список перерисовывается целиком.
- `initialState` получил скрытое поле `searchOpen`; `listPlaceholder` снова
  использует `visibleTasks` (не сырьё) — пустое состояние при поиске/отфильтрованных
  выполненных корректно.
- Не было рендера в реальном браузере (только Node-модели DOM и сборка):
  визуальная проверка оставлена приёмщику/координатору.

## Не закрыто
- Ничего из R3-чеклиста не отложено. Push-ветка: `task/R3-backlog-list`
  (origin). Мерж в rc-0.2.0 — за приёмщиком после приёмки (не за исполнителем).
