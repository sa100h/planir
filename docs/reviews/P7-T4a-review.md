# Ревью P7-T4a · методы клиента (календарь, профиль, удаление)

ВЕРДИКТ: **нужны правки.**

Ревью выполнено повторным исполнением, а не чтением отчёта. Отчёта `docs/tasks/P7-T4a.md` в дереве нет вовсе,
поэтому проверялось единственное доступное состояние — незакоммиченные правки в рабочей копии карты-исполнителя
`/home/dev/projects/planner/.worktrees/t_7687f095` (блоб `web/src/api.js` = `de16d6c`, в `HEAD` = `9c1ddd6`;
`web/test/api.test.js` — untracked).

Что ревьюировалось: ветка `planner/t_7687f095-p7-t4a` (тип `fffae67`) + указанные незакоммиченные файлы.
Гейты прогнаны в отдельном временном worktree `/tmp/rev-p7t4a` (detached от `origin/main` = `2a85d4a`),
в него скопированы ровно эти два файла: `npm ci`, затем `npm test`, `npm run build`.

## Что проверено и каким выводом (команда → результат)

| # | Проверка | Команда | Результат |
|---|----------|---------|-----------|
| 1 | Ветка и её содержимое | `git log --oneline origin/main..planner/t_7687f095-p7-t4a`; `git rev-parse` | Ветка **пуста**: `planner/t_7687f095-p7-t4a` == `main` == `fffae67`; ни одного коммита карты. `git ls-remote --heads origin 'planner/t_7687f095-*'` — пусто (не запушено) |
| 2 | Состав диффа | `git status --porcelain` в worktree исполнителя | Ровно два файла: ` M web/src/api.js`, `?? web/test/api.test.js`. Экраны, `nav.js`, `tma.js`, Rust, `deploy/*`, `package.json`, `package-lock.json` — не тронуты (`git diff --stat` = только `web/src/api.js`) |
| 3 | Гейт `npm --prefix web test` | `npm ci && npm --prefix web test` | **КРАСНЫЙ.** `tests 26 / pass 25 / fail 1`. Единственный провал — весь новый файл: `SyntaxError: The requested module 'node:test' does not provide an export named 'beforeAll'` (node v26.8.1). Базлайн без правок (тот же worktree, `git stash -u`): `tests 25 / pass 25 / fail 0` |
| 4 | Гейт `npm --prefix web run build` | `npm --prefix web run build` | Зелёный: `vite v8.3.4`, `155 modules transformed`, `✓ built in 698ms`, `BUILD_EXIT=0` |
| 5 | Семь методов и точные method+path | собственная проба `/tmp/probe-api.mjs` (подменный `fetch` фиксирует `method`, URL, `content-type`, тело; вызов каждого из семи методов) | **Ни один метод не бьёт в свой маршрут.** Вывод пробы: `getMe: "/me" http://localhost/api/v1[object%20Object] ct=null body=null`; далее то же для `updateMe`, а `deleteMe/listCalendars/syncCalendar/deleteCalendar` — `http://localhost/api/v1undefined`. HTTP-методом уходит сам путь, тело/`content-type` не выставляются ни разу |
| 6 | Новые зависимости | `git diff --stat`, `web/package.json`, `web/package-lock.json` | Новых пакетов нет: `package.json` и `package-lock.json` не изменены. Критерий выполнен |
| 7 | Поведение в тестах | `/tmp/probe-fixed.test.mjs` — тот же файл исполнителя с починенным импортом (`beforeAll` убран), прогнан `node --test` | **0 pass / 3 fail.** Даже без синтаксической ошибки три теста исполнителя против его же кода падают |

## Находки

1. **Исполнитель не закоммитил и не запушил работу — карта пустая.**
   `planner/t_7687f095-p7-t4a` == `main` == `fffae67`; правки живут только в рабочей копии worktree.
   По AGENTS.md («ветка без коммитов на remote = задачи не было») и по критерию карты это провал шага 1.
   Что сделать: закоммитить `web/src/api.js`, `web/test/api.test.js`, `docs/tasks/P7-T4a.md` и `git push -u origin HEAD`
   (push — в эту ветку, не в `main`).

2. **Все семь методов вызывают `request` с неверной сигнатурой** — путь уходит вместо HTTP-метода.
   `web/src/api.js:278`, `281`, `284`, `287`, `290`, `293`, `296`. Сигнатура в этом же файле:
   `async function request(method, path, { body, query, signal, form } = {})` (`web/src/api.js:192`).
   Написано `getMe: () => request('/me', { query: {} })`, `updateMe: (patch) => request('/me', { body: patch })`
   и т. д. — то есть `method='/me'`, а `path` получает объект опций либо `undefined`; `{ body: patch }`
   в тело не попадает никогда (проба: `ct=null body=null`).
   Что сделать: `request('GET', '/me')`; `request('PUT', '/me', { body: patch })`; `request('DELETE', '/me')`;
   `request('GET', '/calendars')`; `request('POST', '/calendars', { body: payload })`;
   `request('POST', \`/calendars/${id}/sync\`)`; `request('DELETE', \`/calendars/${id}\`)`.
   Это ровно те method+path, что зафиксированы в теле карты.

3. **`npm --prefix web test` красный: файл испытаний не импортируется.**
   `web/test/api.test.js:3` — `import { test, describe, beforeAll, beforeEach } from 'node:test';`.
   Раннер Node (`node --test test/`, `web/package.json`) не экспортирует `beforeAll` — это имя Vitest/Jest;
   в Node есть `before`. Ошибка валит весь файл, счёт тестов вырастает с 25 до 26 при 1 провале.
   Что сделать: убрать `beforeAll` из импорта (он в файле не используется).

4. **Три теста исполнителя не проходят и после починки импорта (0/3).**
   `web/test/api.test.js:62` присваивает `globalThis.fetch = mockFetch` **до** `setupMockFetch(...)` на строке 65,
   поэтому `createApiClient` на строке 68 захватывает ещё старое (в первом тесте — `undefined`) значение и падает
   на своей же проверке: `Error: createApiClient: нужен fetch (браузер или подмена в испытаниях)`.
   Что сделать: сначала вызвать `setupMockFetch(...)`, затем присвоить `globalThis.fetch = mockFetch`, либо
   передавать подмену явно — `createApiClient({ fetchImpl: mockFetch })`.

5. **Тесты не проверяют поведение, которого требовал критерий.**
   `web/test/api.test.js:28-52` — подменный `fetch` игнорирует и `url`, и `init`: ни одна проверка не сверяет
   method, путь и `content-type`/тело. Из обязательных кодов (401/403/409/422) покрыт только 401, а
   `updateMe`, `deleteMe`, `connectCalendar`, `syncCalendar`, `deleteCalendar` не вызываются вообще.
   Следствие видно в находке 2: сломанная маршрутизация не была замечена ни одним тестом.
   Что сделать: в подмене фиксировать `(url.href, init.method, init.headers['content-type'], init.body)` и
   сверять с ожидаемым для каждого из семи методов; добавить проверки 403/409/422 (поле `status` в `ApiError`)
   и того, что тело `PUT`/`POST` уходит JSON-строкой.

6. **Нет отчёта `docs/tasks/P7-T4a.md`.** Файл требует и карта-исполнитель, и AGENTS.md («каждая задача оставляет
   отчёт»); в дереве только `docs/tasks/P7-T1.md`, `P7-T2.md`, `P7-T3.md`. Что сделать: написать отчёт с командами
   и их выводом, таблицей «метод → method + path» и числами тестов до/после.

7. **Мелочь, но ломается при первом же изменении мока.** `web/test/api.test.js:38`, `48`: `headers.get`
   возвращает функцию, возвращающую функцию. `readError` вызывает `response.headers.get('retry-after')`
   (`web/src/api.js:133`), и сейчас это случайно спасает `parseRetryAfter` (функция — truthy, `parseInt` → `NaN`
   → `null`). Если мок заменить на честные заголовки-объект, проверка `Retry-After` станет непредсказуемой.
   Что сделать: `headers: new Headers({ 'content-type': 'application/json' })` или `{ get: (name) => ... }`.

## Чего проверить не удалось

- **Зелёный CI.** Ветка не запушена (`git ls-remote` пусто), поэтому прогон CI для неё не запускался и не проверялся.
- **Соответствие маршрутов реальному серверу.** Карта задаёт пути как фиксированные и запрещает читать Rust-код;
  сверка с обработчиками axum не проводилась — и не требуется, пока клиент шлёт заданные картой method+path.
- **Отчёт исполнителя.** `docs/tasks/P7-T4a.md` отсутствует, сверять нечего.
