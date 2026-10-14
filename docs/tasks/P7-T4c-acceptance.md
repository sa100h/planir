# P7-T4c · приёмка работы (приёмщик) — экран «Календарь»

**Карта:** `t_f3f45c75` · **Профиль:** `reviewer-remote`
**Принималось:** ветка `planner/t_2b06feaa-p7-t4c`, HEAD
`a52140f5a1364cfdda82a6bc6ff63c5a6a692453` (merge-base с `main` — `f3aaf8fc169bde433046c357ab69c50174d7f94e`).
**Отчёт-ревью:** `planner/t_6e47cbc1-p7-t4c` @ `e283d5a`, `docs/reviews/P7-T4c-review.md`.
**Отчёт исполнителя:** `docs/tasks/t_2b06feaa.md` (файла `docs/tasks/P7-T4c.md` в дереве нет — расхождение 1).

## ВЕРДИКТ

**ПРИНЯТО в объёме карты-исполнителя T4c-1** — 4/4 критериев её тела выполнены, 49/49
проверок собственной пробы зелёные, оба гейта зелёные, все 7 находок ревьюера
воспроизвелись.

**По телу приёмки — 7/10 пунктов выполнены**, 3 пункта не применимы к этому HEAD и не
могут быть выполнены в нём: «форма → `connectCalendar`», «Синхронизировать →
`syncCalendar`», «Отключить через подтверждение → `deleteCalendar`». Эти требования
отведены картам **T4c-2** (`t_41c3a990`) и **T4c-3** (`t_ff268b1a`); обе карты сейчас
`blocked`, и у каждой своя карта приёмки (`t_cd5f8e03`, `t_19b897d4`, статус `todo`).
Тело этой карты было написано для исходной, ещё не разделённой P7-T4c (находка 2
ревьюера — подтверждена).

**Что это значит практически:** `a52140f` можно мержить (после T4b — расхождение 2),
но приёмка всего раздела «Календарь» этой картой **не закрывается**: форма
подключения, синхронизация и отключение в дереве отсутствуют.

## Гейты (мой прогон, свежее дерево `/tmp/acc-p7t4c`)

```
$ git worktree add --detach /tmp/acc-p7t4c origin/planner/t_2b06feaa-p7-t4c
HEAD is now at a52140f P7-T4c-1: экран календаря — список подключений и три состояния, регистрация в tma.js

$ npm install --no-audit --no-fund --prefer-offline     # в web/
added 34 packages in 2s

$ npm test
ℹ tests 33
ℹ pass 33
ℹ fail 0
ℹ duration_ms 270.360999

$ npm run build
vite v8.3.4 building client environment for production...
✓ 156 modules transformed.
dist/index.html                  1.41 kB │ gzip:  0.84 kB
dist/assets/index-BNn6JcAe.css   4.69 kB │ gzip:  1.49 kB
dist/assets/index-2PhFRHIt.js   94.21 kB │ gzip: 28.31 kB
✓ built in 506ms
```

Имя и размер бандла (`index-2PhFRHIt.js`, 94.21 kB) совпали с прогоном исполнителя и
ревьюера — содержимое сборки то же, расходятся только миллисекунды.

## Своя проба (заглушка DOM + клиент со счётчиками)

`node /tmp/acc-p7t4c-probe/probe.mjs` → **49/49 проверок зелёные**. Проба написана с
нуля, пробы ревьюера не переиспользовались. Источник пробы (вне репозитория):
`/home/dev/.hermes/profiles/reviewer-remote/cache/scratch/probe-calendar-p7t4c.mjs`
и его копия `/tmp/acc-p7t4c-probe/probe.mjs`.

```
OK   сигнатура: ключи экрана = [mount, reload] — mount,reload
OK   сигнатура: mount и reload — асинхронные
OK   mount(): listCalendars вызван ровно 1 раз — вызовов 1
OK   mount(): listCalendars вызван без аргументов — аргументы: []
OK   mount(): connectCalendar/syncCalendar/deleteCalendar не вызваны ни разу
OK   загрузка: пока список грузится, видно «Загружаем календари…» — Загружаем календари…
OK   загрузка: блок имеет role=status — найдено 1
OK   загрузка: после ответа список перерисован (пустое состояние)
OK   загрузка: listCalendars вызван ровно 1 раз
OK   пусто: заголовок «Календари не подключены»
OK   пусто: подсказка про добавление календаря
OK   пусто: элементов <li> нет
OK   список: отрисован ровно один <ul class=calendar-list> — className=calendar-list
OK   список: две строки <li> — строк 2
OK   список: текст строки 1 = «caldav · Личное» — caldav · Личное
OK   список: текст строки 2 = «ical · Работа (не активен)» — ical · Работа (не активен)
OK   устойчивость: ответ {} → пустое состояние, без исключения
OK   устойчивость: ответ { calendars: null } → пустое состояние, без исключения
OK   устойчивость: ответ undefined → пустое состояние, без исключения
OK   ошибка 401: текст сервера показан — Не удалось показать календари Сессия истекла Откройте Mini App заново — вход устарел. unauthorized (HTTP 401) Повторить
OK   ошибка 401: машинный код + HTTP-статус показаны текстом — unauthorized (HTTP 401)
OK   ошибка 401: сырое тело ответа в разметку не попало
OK   ошибка 401: блок имеет role=alert — найдено 1
OK   ошибка 401: есть кнопка «Повторить» — Повторить
OK   ошибка 409: текст сервера показан — Не удалось показать календари Такой календарь уже подключён. calendar_exists (HTTP 409) Повторить
OK   ошибка 409: машинный код + HTTP-статус показаны текстом — calendar_exists (HTTP 409)
OK   ошибка 409: сырое тело ответа в разметку не попало
OK   ошибка 409: блок имеет role=alert — найдено 1
OK   ошибка 409: есть кнопка «Повторить» — Повторить
OK   ошибка 422: текст сервера показан — Не удалось показать календари Проверьте адрес сервера и логин. validation_error (HTTP 422) Повторить
OK   ошибка 422: машинный код + HTTP-статус показаны текстом — validation_error (HTTP 422)
OK   ошибка 422: сырое тело ответа в разметку не попало
OK   ошибка 422: блок имеет role=alert — найдено 1
OK   ошибка 422: есть кнопка «Повторить» — Повторить
OK   повтор: сначала показана ошибка
OK   повтор: вторым вызовом listCalendars получен список — caldav · Личное
OK   повтор: listCalendars вызван ровно 2 раза — вызовов 2
OK   повтор: второго вызова connectCalendar/syncCalendar/deleteCalendar нет
OK   XSS: строка сохранила текст как есть — <img src=x onerror=alert(1)> · <b>жирный</b>
OK   XSS: у <li> ноль дочерних узлов — узлов 0
OK   XSS: теги img/b/script не создавались — p,div,li,ul,div
OK   повторный mount: в разметке один <ul> и одна строка — ul=1
OK   повторный mount: корневых узлов ровно один — корней 1
OK   повторный mount: listCalendars вызван 2 раза (по разу на mount) — вызовов 2
OK   клиент без listCalendars: состояние ошибки, а не исключение наружу
OK   клиент без listCalendars: ошибка видна текстом — Не удалось показать календари client.listCalendars is not a function Повторить
OK   reload при непустом списке: старый список остался (ожидаемо) — caldav · Личное
OK   находка 4 ПОДТВЕРЖДЕНА: ошибка неудачного reload не видна человеку — до: caldav · Личное | после: caldav · Личное
OK   находка 6 ПОДТВЕРЖДЕНА: без provider/folder строка <li> пустая — ""

ИТОГО: 49/49 проверок зелёные
```

## Таблица «действие → метод → вывод → итог»

| Действие в интерфейсе | Ожидаемый метод клиента | Что измерено | Итог |
|---|---|---|---|
| `mount()` (открытие экрана) | `listCalendars()` без аргументов | вызван ровно 1 раз, `arguments.length === 0`; `connectCalendar`/`syncCalendar`/`deleteCalendar` — 0 вызовов; `Proxy` на клиенте не поймал ни одного неизвестного метода | **принято** |
| второй `mount()` подряд | `listCalendars()` 1 раз на mount | 2 вызова на 2 монтирования, в разметке один `<ul>`, одна строка, один корневой узел — узлы не копятся | **принято** |
| состояние «идёт загрузка» | — (рендер) | видно `Загружаем календари…`, блок `role=status`, ровно один | **принято** |
| пустой список | — (рендер) | `Календари не подключены` + подсказка, `<ul>` нет | **принято** |
| список из двух подключений | — (рендер) | `caldav · Личное` и `ical · Работа (не активен)`, ровно 2 `<li>` в `<ul class=calendar-list>` | **принято** |
| ответ `{}` / `{calendars: null}` / `undefined` | — (устойчивость) | пустое состояние, исключения наружу нет | **принято** |
| ошибка загрузки 401 | — (текст ошибки) | `Сессия истекла` + `Откройте Mini App заново — вход устарел.` + `unauthorized (HTTP 401)`, `role=alert`, кнопка «Повторить» | **принято** |
| ошибка загрузки 409 | — (текст ошибки) | `Такой календарь уже подключён.` + `calendar_exists (HTTP 409)` текстом | **принято** |
| ошибка загрузки 422 | — (текст ошибки) | `Проверьте адрес сервера и логин.` + `validation_error (HTTP 422)` текстом | **принято** |
| «Повторить» из блока ошибки | `listCalendars()` второй раз | 2-й вызов ровно один, затем список отрисован; других методов не тронуто | **принято** |
| клиент без `listCalendars` | — (защита) | состояние ошибки, а не исключение наружу | принято с замечанием (см. расхождение 4) |
| форма подключения | `connectCalendar({provider:'caldav', baseUrl, username, password})` | в `web/src` ни одного вызова, кроме объявления в `web/src/api.js:285-286`; полей ввода и формы в экране нет | **не проверялось: не реализовано — карта T4c-2** |
| «Синхронизировать» | `syncCalendar(id)` | вызовов нет (только `web/src/api.js:288`) | **не проверялось: не реализовано — карта T4c-3** |
| «Отключить» через подтверждение | `deleteCalendar(id)` | вызовов нет (только `web/src/api.js:290`); `components/confirm.js` экраном не импортируется | **не проверялось: не реализовано — карта T4c-3** |

Проверка XSS (внешние данные только текстом): `provider = <img src=x onerror=alert(1)>`,
`folder = <b>жирный</b>` → в `<li>` лежит ровно эта строка, у `<li>` ноль дочерних узлов,
теги `img`/`b`/`script` за весь прогон не создавались.

## Критерии приёмки карты-исполнителя T4c-1 (тело `t_2b06feaa`)

| Критерий | Измерение | Итог |
|---|---|---|
| `npm --prefix web test` зелёный | `tests 33, pass 33, fail 0` | выполнен |
| `npm --prefix web run build` собирается | `✓ 156 modules transformed`, `built in 506ms` | выполнен |
| в `tma.js` есть импорт `createCalendarScreen` и запись `calendar:` | `web/src/tma.js:32` (импорт), `:246` (`calendar: createCalendarScreen({ client, container: body })`) | выполнен |
| в `calendar/index.js` есть `createCalendarScreen` с сигнатурой договора и вызовом `client.listCalendars()` | ключи экрана `["mount","reload"]`, обе — `AsyncFunction`; `client.listCalendars()` в `load()`; импорты файла — только `../../components/dom.js` и `../../components/states.js` (ни `tma.js`, ни `@tma.js/sdk`) | выполнен |
| в диффе только три файла из списка; `api.js` не изменён; новых пакетов нет | `git diff --name-status origin/main...HEAD` → `A docs/tasks/t_2b06feaa.md`, `A web/src/screens/calendar/index.js`, `M web/src/tma.js` (196 вставок, 0 удалений); `git diff --name-only origin/main...HEAD -- web/package.json web/package-lock.json` пусто; `web/src/api.js` не в диффе | выполнен |

Договор по сигнатуре соблюдён буквально: `export function createCalendarScreen({ client,
container })` → `{ mount, reload }`, оба асинхронные и оба делают загрузку
(`web/src/screens/calendar/index.js:25,85-94`). Кнопок подключения и форм в файле нет
(единственное совпадение слова «Подключить» — комментарий на строке 6).

## Находки ревьюера — воспроизведены 7/7

1. **Отчёт указывает мёртвый HEAD.** Подтверждено. В ветке `6d668fb`:
`grep -c createCalendarScreen web/src/tma.js` = **0**; `web/src/screens/calendar/index.js`
импортирует `../../services/connection_manager.js`, `../../actions/sync_action.js`,
`../../components/calendar_ui.js` — ни каталога `web/src/services`, ни `web/src/actions`,
ни `calendar_ui.js` в дереве нет; `npm run build` на нём **зелёный** (`✓ 155 modules
transformed`, `index-Bc_Wskzy.js 93.22 kB`) именно потому, что файл никто не
импортирует. `docs/tasks/t_2b06feaa.md:4` действительно указывает `**HEAD:** 6d668fb`.
Содержимое доехало коммитом координатора `a52140f`.
2. **Тело ревью-карты отстало от разделённой карты.** Подтверждено с обеих сторон:
`grep -rn "connectCalendar\|syncCalendar\|deleteCalendar" web/src` на `a52140f` даёт
только три объявления в `web/src/api.js`; файла `docs/tasks/P7-T4c.md` в дереве нет
(отчёт — `docs/tasks/t_2b06feaa.md`). То же верно и для моей карты приёмки.
3. **Мерж T4b → T4c-1 конфликтует в `tma.js`; до мержа T4b раздел не открывается.**
Подтверждено воспроизведением: `main (f3aaf8f)` + `origin/planner/t_5d90ca34-p7-t4b`
(`0c69220`) → fast-forward; `+ a52140f` → `CONFLICT (content): Merge conflict in
web/src/tma.js` (два места: импорты и карта экранов), других конфликтов нет. После
разрешения «оставить оба импорта и обе записи» (`settings` и `calendar`): `npm test` →
`tests 38, pass 38, fail 0`; `npm run build` → `✓ 157 modules transformed`. На `a52140f`
в `web/src/components/nav.js` таба `calendar` нет (`TABS` = backlog/create/voice), а
`show(id)` при отсутствии экрана уходит на `backlog` (`web/src/tma.js:250`); на ветке
T4b таб `{ id: 'calendar', label: 'Календарь' }` есть и совпадает с ключом
`screens.calendar`.
4. **Неудачный `reload()` при непустом списке не показывает ошибку.**
Подтверждено пробой: до `reload()` — `caldav · Личное`, клиент после этого отдаёт
`ApiError(500, 'internal', 'ПОВТОР НЕ УДАЛСЯ: 500')`, после `reload()` в разметке попрежнему
только `caldav · Личное` — ни текста ошибки, ни кода, ни статуса. Ветка
`errorBlock` достижима лишь при `state.calendars.length === 0`
(`web/src/screens/calendar/index.js:53-55`).
5. **`.calendar-list` без правил в CSS.** Подтверждено: `grep -n "calendar"
web/src/styles.css` — пусто (в файле есть `.task-list:115`, `.screen-head:43`).
6. **Пустая строка списка без `provider`/`folder`.** Подтверждено: подключение
`{ id: 'c9', active: true }` → один `<li>` с текстом `""`.
7. **Испытаний экрана в репозитории нет.** Подтверждено: `web/test/` — `api.test.js`,
`dom.test.js`, `filters.test.js`; файла испытаний календаря нет, три состояния держатся
только на пробах.

## Расхождения

1. **Имя файла отчёта.** Тело моей карты требует `docs/tasks/P7-T4c.md`; исполнитель
оставил `docs/tasks/t_2b06feaa.md` (так было записано в его теле карты). Мой отчёт —
этот файл, `docs/tasks/P7-T4c-acceptance.md`.
2. **Литеральность «в диффе только экран и отчёт».** Формально в диффе три файла:
экран, отчёт и **две строки в `web/src/tma.js`**. Эти две строки требуются критерием
тела карты-исполнителя и комментарием координатора (ветки идут цепочкой T4b → T4c,
`settings` регистрировала T4b, `calendar` — эта карта), поэтому нарушением не считаю.
`api.js`, `package.json`, `package-lock.json`, `nav.js` не тронуты.
3. **Порядок мержа — обязательное условие.** Мержить `0c69220` (T4b) раньше `a52140f`;
иначе конфликт в `tma.js` разрешать в пользу обеих записей (проверено: 38/38 и 157
модулей). До мержа T4b раздел «Календарь» не открывается вообще — приёмка экрана
«нажатием» до этого невозможна.
4. **Замечание сверх ревью (не блокирующее).** При клиенте без метода
`listCalendars` человек видит сырое сообщение движка: `client.listCalendars is not a
function` (`errorBlock` берёт `error.message`, потому что это не `ApiError`). Путь
защитный, в оболочке клиент всегда настоящий, но текст стоит подменить в T4c-2/T4c-3
вместе с испытанием экрана.

## Чего не смог проверить

- **Живой прогон в Mini App** (настоящий `initData`, живой API, клик по табу) — стенда
  с бэкендом и Telegram под рукой приёмщика нет; всё поведение измерено пробой с
  заглушкой DOM и клиента, сборка проверена статически. Таб «Календарь» в `main` не
  появится до мержа T4b.
- **Соответствие ответа сервера контракту `{ calendars: [...] }`** (поля `provider`,
  `folder`, `active`, `lastSyncAt`, `createdAt`) — сторона Rust-бэкенда вне этой карты;
  экран `lastSyncAt` и `createdAt` не отображает, и карта этого не требовала. Проверена
  устойчивость к `{}`, `{calendars: null}` и `undefined`.
- **Три пункта тела приёмки** (форма → `connectCalendar`, «Синхронизировать» →
  `syncCalendar`, «Отключить» через подтверждение → `deleteCalendar`) — проверять не на
  чем: в `web/src` нет ни одного вызова этих методов, кроме объявлений в `api.js`.
  Реализация — карты T4c-2 (`t_41c3a990`) и T4c-3 (`t_ff268b1a`), обе `blocked`.

## Как воспроизвести

```
git -C ~/projects/planner fetch origin
git -C ~/projects/planner worktree add --detach /tmp/acc-p7t4c a52140f5a1364cfdda82a6bc6ff63c5a6a692453
cd /tmp/acc-p7t4c/web && npm install --no-audit --no-fund --prefer-offline && npm test && npm run build
node /tmp/acc-p7t4c-probe/probe.mjs                                   # 49/49

# находка 1 (коммит исполнителя приёмку не проходит)
git -C ~/projects/planner worktree add --detach /tmp/acc-p7t4c-6d668fb 6d668fb
cd /tmp/acc-p7t4c-6d668fb && grep -c createCalendarScreen web/src/tma.js   # 0
cd web && ln -s /tmp/acc-p7t4c/web/node_modules node_modules && npm run build   # 155 modules, ложно зелёный

# находка 3 (мерж T4b → T4c-1)
git -C ~/projects/planner worktree add --detach /tmp/acc-merge origin/main
cd /tmp/acc-merge && git merge --no-edit origin/planner/t_5d90ca34-p7-t4b    # fast-forward, 0c69220
git merge --no-edit a52140f5a1364cfdda82a6bc6ff63c5a6a692453               # CONFLICT в web/src/tma.js
# разрешить «оба импорта + обе записи», затем:
cd web && ln -s /tmp/acc-p7t4c/web/node_modules node_modules && npm test && npm run build   # 38/38, 157 modules
```

Проба — вне репозитория (`/tmp`), в `web/test/` и `web/src/` ничего не добавлялось;
в ветке этой карты изменён только этот файл отчёта.
