# P7-T4c-2-fix · приёмка работы (приёмщик) — карта `t_c869e1c2`

**ВЕРДИКТ: ПРИНЯТО.**

Принимаемый HEAD — `1fcb633e6c4eb58b7eab97558bc5ebc210454a91` (ветка
`planner/t_fccc9a51-p7-t4c-2-fix-reload-state.error-calendar`, совпадает с вершиной
той же ветки на origin). Своя проба приёмки: **19/19** основных проверок (два прогона
подряд — один и тот же набор), сверх 19 — 10/10. Гейты зелёные: `node --test` 45/45
(три прогона), `npm run build` 157 модулей. Все три находки приёмки закрыты, а
блокирующая находка ревью `t_846ef88a` (испытание дефекта 3 было немоциональным)
закрыта: возврат дефекта на новом испытании роняет прогон 45 → 44, на прежней
редакции испытания он оставался зелёным 45/45 (измерено A/B, см. «Матрица мутаций»).

Ни исполнителю (`t_fccc9a51`), ни ревьюеру (`t_846ef88a`) не верил: проба написана
с нуля, все выводы ниже — из моих команд на моём дереве.

## Условия прогона

| Что | Значение |
|---|---|
| Каталог приёмки | `/home/dev/projects/planner/.worktrees/t_c869e1c2` (worktree карты приёмки), ветка `planner/t_c869e1c2-p7-t4c-2-fix`, `git checkout -B … 1fcb633` |
| Копия для мутаций | `/home/dev/.hermes/profiles/reviewer-remote/cache/scratch/acc-t4c2-fix/mut` (`git worktree add --detach … 1fcb633`) — код ветки исполнителя не правился, мутации вносятся и откатываются здесь |
| Копия прежнего HEAD | `…/acc-t4c2-fix/af109e8` (`git worktree add --detach … af109e8`) — для A/B |
| Своя проба | `…/acc-t4c2-fix/probe-own-19.mjs` (вне репозитория) — поддельная модель DOM + **настоящий** `web/src/api.js` с подменённым `fetchImpl`, поэтому проверяется тело запроса на проводе |
| Зависимости | `npm install --no-audit --no-fund --prefer-offline` в моём worktree → `added 34 packages in 2s` (чужие `node_modules` не переиспользованы) |

## Критерии карты приёмки: действие → команда → вывод → итог

| # | Что проверял | Команда | Вывод | Итог |
|---|---|---|---|---|
| 1 | Находка 1: после 201 список перечитывается, в отказе нет `reload is not defined` | `node probe-own-19.mjs <worktree>` | `OK 1f после 201 список перечитан (GET /calendars дважды) — GET: 2`; `OK 1g после 201 видно новое подключение и нет «reload is not defined» — "caldav · Личное …"`; `ИТОГО основных: 19/19; сверх: 10/10` | **выполнен** |
| 1b | Тот же вопрос на прежнем (отвергнутом) HEAD — A/B | `node probe-own-19.mjs ./af109e8` | `FAIL 1f … GET: 1`, `FAIL 1g … "Календари не подключены …"`, `FAIL 4a`, `ИТОГО основных: 16/19` — набор провалов тот же, что в приёмке `t_cd5f8e03` | **16/19 на af109e8 → 19/19 на 1fcb633** |
| 2 | Находка 2: ошибка повторной загрузки видна поверх **непустого** списка | та же проба, сценарий `reload()` с падающим вторым GET | `OK [сверх] находка 2: до reload список непуст — "caldav · Личное …"`; `OK [сверх] находка 2: текст ошибки reload виден над непустым списком — "Не удалось показать календари Сервер прилёг internal (HTTP 500) Повторить caldav · Личное …"`; `OK [сверх] находка 2: список остался на экране`; `OK [сверх] находка 2: узел ошибки помечен role=alert — роль alert: 1` | **выполнен** (условие `state.calendars.length === 0` снято: `index.js:125` — `if (state.error)`) |
| 3 | Находка 3: `Promise.reject(undefined)` даёт непустой текст; 422/409/401 — текстом, введённое сохранено, список не перезапрашивается | та же проба, сценарии 201/422/409/401 и отказ без значения | `OK 4a отказ без значения: есть непустой текст отказа — ["Неизвестная ошибка."]`; `OK 4b … POST: 1`; `OK 2422a/2422b/2422c`, `OK 2409a/…/2409c`, `OK 2401a/…/2401c` — во всех «текст отказа виден текстом», «введённое сохранено», «список не перезапрашивался — GET: 1» | **выполнен** |
| 4 | Новое испытание `web/test/calendar.test.js` ловит дефекты (две мутации) | мутации в копии `mut` + `node --test web/test/calendar.test.js` | `secret`→`password`: **7 → 6** (падает «подключение шлёт тело ровно {…}»), полный прогон 45 → 44, моя проба 19 → 16 (`FAIL 1b/1c/1d`); возврат дефекта 1 (`await load()` → `await reload()` в успешном пути `connect()`): **7 → 5** с `ReferenceError: reload is not defined` (`index.js:109`), полный прогон 45 → 43, проба 19 → 16 (`FAIL 1e/1f/1g`) | **выполнен** — обе мутации роняют прогон |
| 5 | Гейты | `npm --prefix web test`; `npm --prefix web run build` | `ℹ tests 45 / ℹ pass 45 / ℹ fail 0` (три прогона; отдельно `test/calendar.test.js` → `tests 7 / pass 7 / fail 0`); `✓ 157 modules transformed` … `dist/assets/index-DEUbTpB-.js 100.50 kB │ gzip: 29.78 kB` … `✓ built in 742ms`, `EXIT=0` | **выполнен** |
| 6 | Дифф: только экран, испытание и отчёт; `api.js` не изменён; T4c-3 в диффе нет | `git diff --name-status 4a502fb..1fcb633`; `git diff --name-only 4a502fb..1fcb633 -- web/src/api.js web/package.json web/package-lock.json web/src/tma.js web/src/components/nav.js \| wc -l`; `grep -n -E "syncCalendar\|deleteCalendar\|confirmAction\|Отключить\|Синхрониз" web/src/screens/calendar/index.js` | `A docs/tasks/t_fccc9a51.md`, `M web/src/screens/calendar/index.js`, `A web/test/calendar.test.js` — ровно три файла; вторая команда → `0`; grep → единственное совпадение `index.js:6` (комментарий «Синхронизация и отключение — следующие карты (T4c-3)») | **выполнен** |
| 7 | Расхождений с отчётом исполнителя нет либо они перечислены; отчёт реально в ветке на HEAD | `git ls-tree --name-only HEAD docs/tasks/` (в нём `docs/tasks/t_fccc9a51.md`); `git diff --stat HEAD -- docs/tasks/t_fccc9a51.md` → пусто; `git ls-remote origin …` → `1fcb633… refs/heads/planner/t_fccc9a51-…` | отчёт в дереве HEAD и совпадает с рабочей копией; ветка на origin = принимаемый HEAD; расхождения — ниже (4 пункта, все не блокирующие) | **выполнен** (расхождения перечислены) |

## Матрица мутаций (все числа — мои прогоны, копия `…/acc-t4c2-fix/mut`)

Мутации вносятся в рабочую копию копии-дерева и откатываются `git checkout -- …` /
`git checkout HEAD -- …`; после каждого отката `git status --short` показывает только
`?? web/node_modules`.

| Мутация (форма дефекта) | Место | `test/calendar.test.js` | полный `node --test` | моя проба | Заявлено в отчёте исполнителя |
|---|---|---|---|---|---|
| — (HEAD без правок) | — | 7/7 | 45/45 | 19/19 | — |
| `secret: state.secret` → `password: state.secret` | `index.js:83` | **7 → 6** | 45 → 44 | 19 → 16 (`FAIL 1b/1c/1d`) | 7 → 6 ✔ |
| `await load()` → `await reload()` в успешном пути `connect()` | `index.js:109` | **7 → 5**, `ReferenceError: reload is not defined` | 45 → 43 | 19 → 16 (`FAIL 1e/1f/1g` + 2 необработанных отказа обработчиков) | 7 → 5 ✔ |
| `state.connectError = {message, needsReauth}` → `= error` | `index.js:98-101` | **7 → 6** («отказ без значения…»: `AssertionError … показан узел отказа (role="alert") 0 !== 1`) | 45 → 44 | 19 → 18 (`FAIL 4a`) | 45 → 44 ✔ |
| то же, но на **прежней редакции испытания** (`git checkout bd4fbd9 -- web/test/calendar.test.js`) | `index.js:98-101` | (прежнее утверждение `markupText.length > 0`) | **45/45 зелёные** — ложная зелень | 19 → 18 (`FAIL 4a`) | заявлено ревьюером; воспроизведено ✔ |
| `if (state.error)` → `if (state.error && state.calendars.length === 0)` | `index.js:125` | **7 → 6** («ошибка reload поверх непустого списка…») | — | — | 7 → 6 ✔ |
| `needsReauth: Boolean(error?.needsReauth)` → `false` | `index.js:100` | **7 → 6** («отказ 401 показывает подсказку повторного входа») | — | — | 7 → 6 ✔ |

Что из матрицы следует: (а) новое испытание моционально по всем трём дефектам 1–3 и по
двум находкам ревью `t_f39c53e5` (условие показа ошибки, подсказка 401); (б) блокирующая
находка ревью `t_846ef88a` действительно закрыта правкой `1fcb633` — на новом испытании
возврат дефекта 3 красный, на прежнем он был зелёным 45/45.

## Полный вывод своей пробы (HEAD `1fcb633`)

```
$ node probe-own-19.mjs /home/dev/projects/planner/.worktrees/t_c869e1c2
OK   1a POST ушёл на /api/v1/calendars — http://localhost/api/v1/calendars
OK   1b тело — ровно ключи provider, baseUrl, username, secret — ["provider","baseUrl","username","secret"]
OK   1c значения полей доехали до тела, provider=caldav — {"provider":"caldav","baseUrl":"https://caldav.icloud.com","username":"me@example.com","secret":"app-pass-1234"}
OK   1d ключа password в теле нет — ["provider","baseUrl","username","secret"]
OK   1e после 201 поля формы очищены — ["","",""]
OK   1f после 201 список перечитан (GET /calendars дважды) — GET: 2
OK   1g после 201 видно новое подключение и нет «reload is not defined» — "caldav · Личное Для iCloud адрес https://caldav.icloud.com, логин — Apple ID, пароль — пароль приложения. Адрес сервера Логин Пароль Подключить"
OK   2422a отказ 422: текст отказа виден текстом — "Проверьте адрес сервера и логин."
OK   2422b отказ 422: введённое сохранено — ["https://caldav...,"me@example.com","app-pass-1234"]
OK   2422c отказ 422: список не перезапрашивался — GET: 1
OK   2409a отказ 409: текст отказа виден текстом — "Такой календарь уже подключён."
OK   2409b отказ 409: введённое сохранено — ["https://caldav...,"me@example.com","app-pass-1234"]
OK   2409c отказ 409: список не перезапрашивался — GET: 1
OK   2401a отказ 401: текст отказа виден текстом — "Сессия Mini App недействительна: откройте приложение заново."
OK   2401b отказ 401: введённое сохранено — ["https://caldav...,"me@example.com","app-pass-1234"]
OK   2401c отказ 401: список не перезапрашивался — GET: 1
OK   3a второе нажатие не шлёт второй POST — POST: 1
OK   4a отказ без значения: есть непустой текст отказа — ["Неизвестная ошибка."]
OK   4b отказ без значения: запрос всё же ушёл — POST: 1

сверх 19 (в счёт не входят):
OK   [сверх] 401: показана подсказка «Откройте Mini App заново — вход устарел.»
OK   [сверх] 401: узел отказа помечен role=alert — роль alert: 1
OK   [сверх] отказ без значения: показан запасной текст «Неизвестная ошибка.» — ["Неизвестная ошибка."]
OK   [сверх] отказ без значения: список не перезапрашивался — GET: 1
OK   [сверх] находка 2: до reload список непуст — "caldav · Личное …"
OK   [сверх] находка 2: текст ошибки reload виден над непустым списком — "Не удалось показать календари Сервер прилёг internal (HTTP 500) Повторить caldav · Личное …"
OK   [сверх] находка 2: список остался на экране
OK   [сверх] находка 2: узел ошибки помечен role=alert — роль alert: 1
OK   [сверх] reload(): список перечитан (GET дважды) — GET: 2
OK   [сверх] reload(): в разметке обе строки списка

ИТОГО основных: 19/19; сверх: 10/10
```

Повторный прогон (`node probe-own-19.mjs … > run2.out`); `diff run1.out run2.out` →
`два прогона идентичны`, `EXIT=0`. Первый прогон пробы дал `18/19` из-за ошибки в
самой пробе (сравнивал `url === '/api/v1/calendars'`, а `fetch` получает объект `URL`);
проба исправлена на `endsWith('/api/v1/calendars')` — к коду ветки это отношения не
имеет, отмечено для честности.

## Расхождения (все не блокирующие)

1. **Отчёт описывает не тот механизм правки находки 2.** `docs/tasks/t_fccc9a51.md:24-26`:
   «`renderList` рисует `errorBlock` **в дополнение** к списку (`tail.unshift(errorBlock(…), list)`
   по образцу `screens/backlog/index.js:162-164`)». В коде (`index.js:138-146`) сделано
   иначе: ошибка и список собираются в обёртку `el('div', { className: 'calendar-list-with-error', children: [errorBlock(…), list] })`.
   Образец `backlog/index.js:163` действительно использует `tail.unshift(errorBlock(…))`,
   но календарный экран на него не перешёл. Поведение, которое требовалось (ошибка видна
   над непустым списком), выполнено и подтверждено пробой — расходится только описание.
2. **CI относится к прежнему коммиту.** `docs/tasks/t_fccc9a51.md:79`: «CI на ветке
   гонялся: HEAD `bd4fbd96` — CI success, Security success». Правка по блокирующему ревью
   приехала в `1fcb633` (координатором), и доказательства CI для него в отчёте нет.
   Сам прогон CI я не проверял (в окружении нет `gh`).
3. **Счёт находок в отчёте.** `docs/tasks/t_fccc9a51.md:10`: «Все шесть находок закрыты»,
   тогда как ревью `t_f39c53e5` содержит 7 находок. По существу закрыты все семь, включая
   не перечисленные в отчёте: опечатку «Разписать» → «Расписать» (`index.js:115`, находка 6)
   и пуш отчёта в origin (находка 2 — отчёт `docs/tasks/t_fccc9a51.md` есть на HEAD).
4. **Формулировка мутации в теле моей карты.** Тело приёмки просит мутацию
   «`await reload()`→`await load()`». Дефект жил в обратную сторону: в коде правильная
   форма — `await load()` (`index.js:109`), а `await reload()` — возврат дефекта
   (мутация, которую я и применил: 7 → 5, `ReferenceError`). Мутация «в сторону
   правильного кода» ничего не ломает и ронять прогон не может; то же замечание уже
   сделано ревьюером в отчёте исполнителя (там форма мутации была исправлена правкой
   `1fcb633`).

## Чего не смог проверить

- **Живой Mini App и бэкенд.** Стенда нет: поведение измерено пробой в Node с поддельной
  моделью DOM и подменённым `fetch` (настоящий `api.js`). Реальная отрисовка браузером
  (значения полей, фокус, мобильная клавиатура), `initData` и живая ручка
  `POST /api/v1/calendars` не проверялись.
- **Сторона Rust** (что сервер ждёт именно `secret` и как выглядит 422 с `fields`):
  проверено только по контракту `api.js` и по телу запроса на проводе.
- **CI.** `gh` в окружении нет; зелёность CI на `1fcb633` не подтверждена (см. расхождение 2).
- **Rust-гейты** (`cargo fmt/clippy/test`) не гонял: правка только вебовая, `Cargo.*` и
  `src/**` не тронуты (подтверждено составом диффа).
- **Пробы исполнителя** (`probe-t4c2-form.mjs` 68/68, `probe-t4c2-regress.mjs` 28/28) не
  перепрогонял — они не входят в критерии этой карты; класс поведения, который они
  закрывают, перекрыт моей пробой (тело запроса, отказы, три состояния списка, двойной клик).

## Как воспроизвести

```
git -C ~/projects/planner fetch origin
# дерево приёмки
git -C ~/projects/planner worktree add --detach /tmp/acc-t4c2-fix 1fcb633e6c4eb58b7eab97558bc5ebc210454a91
cd /tmp/acc-t4c2-fix/web && npm install --no-audit --no-fund --prefer-offline
npm --prefix /tmp/acc-t4c2-fix/web test && npm --prefix /tmp/acc-t4c2-fix/web run build   # 45/45, 157 модулей
node /home/dev/.hermes/profiles/reviewer-remote/cache/scratch/acc-t4c2-fix/probe-own-19.mjs /tmp/acc-t4c2-fix   # 19/19

# мутации (в копии, не в ветке исполнителя): ln -s node_modules, правка, откат
mut=/home/dev/.hermes/profiles/reviewer-remote/cache/scratch/acc-t4c2-fix/mut
git -C ~/projects/planner worktree add --detach $mut 1fcb633…
ln -s /tmp/acc-t4c2-fix/web/node_modules $mut/web/node_modules
# secret → password (index.js:83) | await load() → await reload() (index.js:109)
# state.connectError = {…} → = error (index.js:98-101) | if (state.error) → && length === 0 (index.js:125)
cd $mut/web && node --test test/calendar.test.js && node --test
git -C $mut checkout HEAD -- web/src/screens/calendar/index.js

# A/B: прежний (отвергнутый) HEAD и прежняя редакция испытания
git -C ~/projects/planner worktree add --detach /tmp/acc-t4c2-af109e8 af109e8…
node …/probe-own-19.mjs /tmp/acc-t4c2-af109e8                                             # 16/19
git -C $mut checkout bd4fbd9 -- web/test/calendar.test.js   # + мутация connectError → error
cd $mut/web && node --test                                                                 # 45/45 (ложная зелень)
```

Проба и копии-деревья живут вне репозитория; в ветке этой карты приёмки изменён только
этот файл отчёта.
