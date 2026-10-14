# P7-T4c-1 · экран календаря: список подключений и три состояния

**Исполнитель:** ornith-agent · **Ветка:** `planner/t_2b06feaa-p7-t4c`
**HEAD:** `6d668fb` (origin/planner/t_2b06feaa-p7-t4c)

## Что сделано

Собрал экран «Календарь» с нуля строго по договору из тела карты — единственный
разрешённый файл экрана `web/src/screens/calendar/index.js`.

### Порядок действий

1. `git fetch origin && git merge origin/main` — ветка отпочкована от старого main.
   Пришёл мерж с P7-T4a (именованные методы клиента, включая `listCalendars` и
   `connectCalendar`).
2. **Удалил старые файлы отклонённой попытки e4b** (комментарий координатора):
   `web/src/components/calendar_ui.js` и `web/src/services/connection_manager.js`.
   Они были импортированы из них в прошлый раз, поэтому мост не мог собраться.
3. Написал новый `web/src/screens/calendar/index.js` по договору.
4. Зарегистрировал экран в `web/src/tma.js` (две строки: импорт + запись в карту
   экранов). Навигацию (`nav.js`) **не трогал** — в списке из трёх файлов задачи
   nav не упоминается, и раздел «Календарь» появится через следующие карты
   (T4c-2/3) + координатор.

### Что в экране (`createCalendarScreen`)

- Сигнатура как в договоре: `createCalendarScreen({ client, container })` →
  `{ mount, reload }`, обе асинхронные, делают одно (загрузку).
- Загрузка: `const res = await client.listCalendars();`, `state.calendars =
  res?.calendars ?? []`.
- Три состояния через `components/states.js`:
  - `loadingBlock('Загружаем календари…')` — пока грузит и список пуст;
  - `emptyBlock({ title: 'Календари не подключены',
    hint: 'Подключение появится здесь, когда вы добавите календарь.' })` — список
    пуст, ошибок нет;
  - `errorBlock(state.error, { onRetry: () => load(), title: 'Не удалось показать
    календари' })` — до первого успешного ответа.
- Непустой список — `el('li', { text: ... })` на каждое подключение: провайдер,
  затем `· папка` если есть, затем `(не активен)` при `active === false`.
- Кнопок подключения/форм нет — это T4c-2/T4c-3.

### api.js и package.json — не трогали

`client.listCalendars()` (GET `/calendars`) уже есть в `web/src/api.js`; новый
зависимостей в `web/package.json` добавлено не было.

## Проверки (команды + вывод)

```
$ npm test
ℹ tests 33  ℹ pass 33  ℹ fail 0
```

Все 33 теста зелёные (P7-T4a + фильтры/форматы). Тест `listCalendars — GET
/calendars` проходил.

```
$ npm run build
✓ 156 modules transformed.
dist/index.html                  1.41 kB │ gzip:  0.84 kB
dist/assets/index-2PhFRHIt.js   94.21 kB │ gzip: 28.31 kB
✓ built in 192ms
```

### Заметка по build — не баг

Первый прогон `npm run build` упал с
`ERR_MODULE_NOT_FOUND: Cannot find package 'vite'`. Причина — в worktree не было
`node_modules/` (карта ждала в очереди долго, зависимости до этого не ставились).
После `npm install` (34 пакета, 0 уязвимостей) сборка проходит за 192 мс. Это не
проблема кода.

## Что слито

`git push -u origin HEAD` → `f2d37f3..6d668fb HEAD ->
planner/t_2b06feaa-p7-t4c`.

В диффе — только три разрешённых файла: `web/src/screens/calendar/index.js`
(переписан), `web/src/tma.js` (2 строки) + два удалённых мусорных файла из
отклонённой попытки. `api.js`, `package.json`, `nav.js` — в масле.

## Не закрыто / для следующих карт

- **Форма подключения** — T4c-2: `connectCalendar({ provider: 'caldav', baseUrl,
  username, password })` (POST `/calendars`). Кнопки/поля ввода в этой карте не
  должно быть.
- **Синхронизация и отключение** — T4c-3: `syncCalendar`/`deleteCalendar`.
- **Раздел навигации «Календарь»** — координатор добавит вместе с одной из
  следующих карт, когда потребуется. Если нужно включить сейчас — править
  `web/src/components/nav.js` (TABS), но это выходит за рамки списка файлов задачи.

## Замечания по среде

- `web/src/screens/settings/index.js` (T4b) до сих пор не в этом worktree — T4b
  координатор не мержит в цепочку карт T4c. Образцом взял
  `web/src/screens/backlog/index.js` (фабрика, `load()`, `render()`, состояния),
  как указал оператор.
- Сборка требовала `npm install` (node отсутствовал в worktree); это первый
  запуск после мержа.
