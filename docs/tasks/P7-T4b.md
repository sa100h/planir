# P7-T4b · экран «Настройки» и навигация

Карта: `t_5d90ca34`, ветка `planner/t_5d90ca34-p7-t4b`.
Роль исполнителя карту не закрыла: два прогона по 30 минут (модель `gemma-4-…`/Ornith на
ноде macstudio) ушли в таймаут (`elapsed 1822s > limit 1800s` и `1823s > 1800s`), оба раза без
коммита с рабочей реализацией. Карту доделал координатор в том же worktree, на той же ветке.

## Что сделано

`web/src/screens/settings/index.js` — экран настроек (272 строки), переписан с нуля. Прежнее
содержимое файла было заглушкой от отклонённой попытки на лёгкой модели:

- импорты, которых нет в репозитории, — `import { client } from '../../api'` и
  `import { settingsPage } from '../../settings/page.js'`;
- вызовы выдуманного API — `client.patch('/settings/reminder', …)` и `client.del('/me')`
  (в клиенте есть `updateMe` → `PUT /me` и `deleteMe` → `DELETE /me`);
- функция `render()` вызывалась, но не была определена; отрисовки экрана не было вовсе.

Новая реализация:

- контракт карты соблюдён: `export function createSettingsScreen({ client, container })`
  возвращает `{ mount, reload }`;
- загрузка — `client.getMe()`: `reminderOffsetMin` и `notifyEnabled`;
- сохранение — `client.updateMe({ reminderOffsetMin, notifyEnabled })`;
- сдвиг проверяется до отправки (`parseReminderOffset`, диапазон 0…10080 минут);
  при отказе значения в полях не сбрасываются, а текст отказа показывается рядом;
- ответ 422 и любой другой отказ показываются текстом (`error.userMessage ?? error.message`),
  введённое не теряется;
- ссылка на политику — публичный URL `./privacy.html` (не текст внутри экрана);
- удаление — два действия: кнопка открывает `confirmAction` с прямым текстом о
  необратимости, `client.deleteMe()` вызывается только после подтверждения; после успеха
  экран переходит в состояние «данных нет» (`emptyBlock`);
- состояния loading / error с кнопкой повтора — через `components/states.js`, как в экране задач.

`web/src/tma.js` — экран подключён к оболочке: импорт (строка 32) и запись в карте экранов
(`settings: createSettingsScreen({ client, container: body })`, строка 248).

`web/src/components/nav.js` — оба раздела в `TABS`: `{ id: 'settings', label: 'Настройки' }`
и `{ id: 'calendar', label: 'Календарь' }`.

`web/test/settings.test.js` — 5 испытаний чистой функции `parseReminderOffset` (границы,
пробелы, не-целое, отрицательное, больше недели).

## Команды и вывод

```
$ node --test test/          # в ветке после подтягивания main
ℹ tests 38
ℹ pass 38
ℹ fail 0

$ npm run build
dist/assets/index-D4yTp_71.js   97.10 kB │ gzip: 29.06 kB
✓ built in 107ms
```

Базлайн до правок этой карты — 33 испытания (они пришли из main с картой P7-T4a); добавлено 5.

Установка зависимостей в worktree не была сделана ни одним прогоном исполнителя:
`npm ci --prefer-offline --no-fund --no-audit` → `added 34 packages in 1s`.

## Доказательство «удаление в два действия»

Испытаний экрана в проекте быть не может: `node --test` запускается без DOM, а экран
рисует через `document.createElement`. Поэтому доказательство — по коду и по инварианту:

1. Кнопка «Удалить все данные» (`data-role="delete"`) вызывает только `removeAll()`.
2. `removeAll()` первым делом спрашивает `confirmAction({ title: 'Удалить все данные?', … })`
   и при `!confirmed` делает `return` — до `client.deleteMe()` управление не доходит.
3. `client.deleteMe()` вызывается единственный раз — после подтверждения; состояние
   `state.deleting` защищает от повторного нажатия.
4. После успеха `state.deleted = true`, и `render()` рисует `emptyBlock` («Данных нет»).

Проверка на живом экране (браузер Mini App) не выполнялась: стенд не поднимался в этом worktree.

## Открытые пункты

1. **В ветке остаются два файла вне списка карты, удалить их пока нельзя** — команда удаления
   ждала подтверждения владельца и не была выполнена:
   - `web/src/settings/index.js` (76 строк) — дубль `createSettingsScreen` из отклонённой
     попытки на модели e4b, попал в коммит сторожа `9d6b568`;
   - `web/src/screens/calendar/index.js` (494 строки) — экран календаря, он принадлежит
     карте P7-T4c и написан против другого договора
     (`connectCalendar({ type, url, username, password, syncOffset })` вместо
     `connectCalendar({ provider: 'caldav', baseUrl, username, password })`).
   Пока файлы в ветке, критерий «в диффе нет `web/src/screens/calendar/index.js`» не выполнен.
2. **Регистрация экрана календаря в `tma.js` отложена на карту P7-T4c.** Ветки связаны
   цепочкой (T4b → T4c), и на момент T4b модуля `screens/calendar/index.js` в main ещё нет:
   импорт сломал бы сборку. `show()` в `tma.js` при отсутствии экрана падает на `backlog`,
   поэтому раздел «Календарь» до T4c ведёт на список. Карта T4c должна добавить свою строку
   регистрации вместе со своим модулем.
3. Ветка слита с main (`merge(main)`) — иначе в `web/src/api.js` этой ветки не было бы
   именованных методов `getMe`/`updateMe`/`deleteMe`, на которые опирается экран.
