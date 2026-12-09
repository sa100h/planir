# R5 · Frontend: «Гант», «Календарь», секция «Без даты» и поле `startAt`

**Карта:** `t_ecf42c76` · **Ветка:** `task/R5-gantt-cal` (из `origin/rc-0.2.0`)
**Дата:** 2026-12-09 · **База и цель мержа:** `origin/rc-0.2.0` (самому НЕ мержить — мерж делает приемщик).

## Что сделано

### 1. Поле `startAt` в форме создания (`web/src/screens/create/`)

- `rules.js`: `composeStartAt(startDate)` → ISO-строка или `null` (пропуск/пустые поля → `null`);
  `validateForm({ title, description, dueAt, remindAt, startAt })` — опциональное поле,
  валидация `startAt <= dueAt` (если оба заданы), ошибка `errors.startAt`
  («Начало не может быть позже конца» / «Дата начала не разобрана: укажите дату.»).
  `composeStartAt` парсит только дату-only `YYYY-MM-DD` как локальную полуночь
  (не UTC), приоритетный разбор: `Date`-объект → как есть → разделенные части → `new Date(y, m-1, d, 0,0,0,0)`.
- `logic.js`: импорт `composeStartAt`; `SERVER_FIELDS` теперь включает `start_at: 'startAt'`
  (в payload отправляется `start_at`); состояние `startDate: ''`;
  `startAt = composeStartAt(state.startDate)` проходит в `validateForm`.
- `views.js`: полноширинный блок поля «Дата начала (для Ганта, опц.)» (`<input type="date">`)
  с `onInput`, ошибкой `state.errors.startAt`.
- `index.js`: `ERROR_KEY_BY_FIELD` — маппинг `startDate → startAt`; при правке поля
  сбрасываются как сырое поле, так и логическая ошибка `startAt`.

### 2. Чистые функции расчёта (`web/src/screens/backlog/logic.js`)

- `toLocalDay(value)` → `'YYYY-MM-DD'` (локальную дату ISO/Date; мусор/пусто — `null`).
- `splitByDue(tasks)` → `{ dated, noDate }` — задачи с валидным `dueAt` vs остальные («Без даты»).
- `ganttBar(task)` → `{ start, end, day }` или `null`:
  - `start = startAt` (если валиден и `<= dueAt`), `end = day = dueAt`;
  - без `startAt` — полоса в день `dueAt` (`start == end == day`);
  - старт позже срока — полоса в день срока.
- `ganttDays(tasks)` → `{ minDay, maxDay, days }` или `null` (нет задач со сроком);
  диапазон = `[min startAt .. max dueAt]`, дни через `days` (все локальные дни диапазона).
- `daysInMonth(year, month0)` / `shiftMonth(year, month0, delta)` — месяца
  (`shiftMonth` корректно уходит через декабрь/январь).
- `calendarCells(year, month0)` → 42 ячейки `{ iso, day, inMonth }`, начинаются с понедельника;
  первые/последние ячейки — дни соседних месяцев (присуйные `inMonth=false`).
- `groupByDay(tasks)` → `{ 'YYYY-MM-DD': [tasks] }` — задачи по локальным дням `dueAt`.
- `monthLabel(year, month0)` → «Месяц ГГГГ». `dayLabelRu(iso)` → «Пн, 7 дек». `MONTHS_RU`/`WEEKDAYS_RU`.
- `visibleTasks(state)` — общий фильтр; уже существовала, не менялась.

### 3. Представления (DOM, `el()` + `textContent`, без innerHTML/DOMPurify)

- `gantt-view.js` — Гант. Шкала дней (grid-template-columns: `var(--gantt-label-width) 1fr`),
  «Сегодня» подсвечена (`gantt-day-today`); строки — `<button>`-полосы
  `gantt-bar + gantt-bar-pN/done`, старт/конец полосы по `startAt..dueAt`
  (`grid-column: startIndex / endIndex+1`), таймлайн через `gantt-track`/`gantt-row`;
  клик по полосе → `onOpen(task)`; заголовок задачи — как текст.
  Примечание (совместимо с R3): по умолчанию (фильтр «📋», дефолт) выполненные задачи скрыты,
  как и в списке; иконка «выполнен» применяется к задачам с `status === 'done'`
  (проверено smoke на `filter='done'`).
- `calendar-view.js` — Календарь. Шапка с «‹ Месяц ГГГГ ›» (`onMonthChange(±1)`),
  сетка ячеек `Пн…Вс` × 6 недель, сегодня подсвечена (`cal-day-today`),
  выбранный день — рамкой (`cal-day-selected`), соседние месяцы — бледные
  (`cal-day-other`); дни с задачами — точки (`cal-dot` / `cal-dot-done` / `cal-dot-p0..p3`);
  список задач выбранного дня (заголовок по `dayLabelRu` + `createTaskItem`);
  тап по дню → `onSelectDay(iso)`.
- `no-date-section.js` — общая секция «Без даты (N)» внизу обоих представлений
  (`<section data-section="no-date">` + заголовок + `task-list` через `createTaskItem`);
  `null`, если задач без срока нет.

### 4. Интеграция

- `backlog/index.js`: конструктор принимает `view` (`'list'|'gantt'|'cal'`,
  дефолт `list`; незнакомые ID → `list` — та же политика, что в `tma.js`),
  состояние `calYear/calMonth/calDay` (`calDay = toLocalDay(now())`),
  хендлеры `onSelectDay(iso)` / `onMonthChange(delta)`;
  рендер `list|gantt|cal` по `state.view`; экспортирует `setView(id)`.
- `tma.js`: экран backlog создаётся с `view: isValidView(savedView) ? savedView : 'list'`;
  на `onSelectView` вызывает `screens.backlog.setView?.(id)`.
- `styles.css`: новые секции «Гант» и «Календарь» (палитра `--gantt-h`, `--cal-*`,
  `cal-grid` 7 колонок, точки, `cal-day-today/selected/other`, `cal-day-list`,
  `cal-day-empty`, `gantt-*`, `no-date`) — вслед за R4-стилями.

## Проверка

```text
$ cd web && npm test
ℹ tests 204
ℹ pass 204
ℹ fail 0
```

(185 тестов baseline + 4 теста `startAt` в `create-logic.test.js` + 13 тестов чистых функций
`backlog-logic.test.js`; не использовалось внешних сервисов.)

```text
$ cd web && npm run build
✓ 169 modules transformed.
dist/index.html                   1.41 kB │ gzip:  0.84 kB
dist/assets/index-DoVXFU6_.css   14.19 kB │ gzip:  3.42 kB
dist/assets/index-CXhHF2Ja.js   117.11 kB │ gzip: 35.21 kB
✓ built in 169ms
```

Smoke-тест DOM (фейковый DOM, like R4): 24/24 checks ✔ —
шапки и сетки (42 ячейки, 31 день декабря, «Сегодня», «Выбрано»),
шкала Ганта (3 дня, «Сегодня», P0-полоса, grid-column от `startAt`, click → `onOpen`),
done-бар по `filter='done'`, XSS-заголовок как текст, "‹/›" → `onMonthChange(±1)`,
тап по дню → `onSelectDay(iso)`, список задач дня (1 задача на 10 дек),
«Без даты (1)» внизу обоих представлений.

Тестами (`create-logic.test.js`): `startAt` без `dueAt` → валидный payload; `startAt <= dueAt` → валидный;
`startAt > dueAt` → `errors.startAt` + payload null; невалидная дата → `errors.startAt`.

## Ограничения и незакрытые пункты

- Визуальная приёмка в реальном браузере на стенде — за координатором.
- `npm ci` нужен для `node_modules` (в worktree его не было; 9 пакетов, без уязвимостей).
- Самому НЕ мержить в `rc-0.2.0` — мерж делает приемщик после успешной приёмки.
