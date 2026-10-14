# Приёмка P7-T4a · методы клиента: календарь, профиль, удаление

ВЕРДИКТ: **НЕ ПРИНЯТО.**

Приёмка выполнена приёмщиком (карта `t_09d9ae44`), который не доверял ни отчёту исполнителя
(`t_7687f095`), ни ревью (`t_1b069c37`): всё ниже получено собственным прогоном. Ревью и отчёт
читались только как список утверждений к проверке.

## Что именно принималось

- Ветка `planner/t_7687f095-p7-t4a` — **пустая**: `git log --oneline main..planner/t_7687f095-p7-t4a`
  не даёт ни одного коммита, `git ls-remote --heads origin 'planner/t_7687f095-*'` — пусто.
  Верхушка ветки = локальный `main` = `fffae67`. (Поправка к ревью: `origin/main` = `2a85d4a`,
  деревья разошлись; на вывод это не влияет — дерево `web/` в `fffae67` и `origin/main` совпадает:
  `git diff --stat origin/main fffae67 -- web` пусто, а коммитов карты нет ни в одном из сравнений.)
- Работа существует только в рабочей копии worktree исполнителя: ` M web/src/api.js`
  (git-блоб `de16d6c`, в `HEAD` — `9c1ddd6`) и `?? web/test/api.test.js` (git-блоб `d0607a2`).
- Сданные файлы приняты по sha256: `web/src/api.js` = `fed423c4c2d212a80ead266dda51b9f2bf03ba1ce8148b95d59da86a6f0145cb`,
  `web/test/api.test.js` = `1f2b001bc7e6ee2e737db775c5c0e45456aeb5be71caf6db93aa024167b94f8d`.
  Те же суммы в моём приёмочном worktree `/tmp/acc-p7t4a` после всех опытов — принималось ровно то,
  что лежит у исполнителя, и ни один мой опыт в ветку исполнителя не попал.
- Окружение: node v26.8.1, npm 11.19.0, vite 8.3.4. Подготовка:
  `git worktree add --detach /tmp/acc-p7t4a planner/t_7687f095-p7-t4a`, копия двух файлов, `npm ci`
  → «added 34 packages, audited 35 packages in 2s, found 0 vulnerabilities».

## Таблица «критерий → команда → вывод → итог»

| # | Критерий | Команда | Вывод (дословно, сокращённо) | Итог |
|---|----------|---------|------------------------------|------|
| 1 | `npm --prefix web test` зелёный | `npm --prefix web test` (в `/tmp/acc-p7t4a/web`) | `SyntaxError: The requested module 'node:test' does not provide an export named 'beforeAll'`; `ℹ tests 26 / pass 25 / fail 1 / duration_ms 212`; `TEST_EXIT=1` | **НЕТ** |
| 2 | (справочно) базлайн без нового файла | `mv test/api.test.js … && npm test` | `ℹ tests 25 / pass 25 / fail 0` | — |
| 3 | `npm --prefix web run build` собирается | `npm --prefix web run build` | `vite v8.3.4`, `✓ 155 modules transformed`, `dist/assets/index-Cf5fXoPI.js 93.15 kB`, `✓ built in 482ms`, `BUILD_EXIT=0` | **ДА** |
| 4 | новых пакетов нет | `git hash-object web/package.json web/package-lock.json` против `git rev-parse HEAD:web/package.json HEAD:web/package-lock.json` | `ded7d48903ace122fe2bac7106d44d3656943bff` / `4ee9132aa038daa17845556bdbd0fb05a84de49f` — совпадают с `HEAD` и с копией исполнителя; обе строки `dependencies`/`devDependencies` не менялись | **ДА** |
| 5 | семь имён методов присутствуют | чтение `web/src/api.js:275-296` | `getMe, updateMe, deleteMe, listCalendars, connectCalendar, syncCalendar, deleteCalendar` — все семь есть, лишних нет | **ДА** |
| 6 | точное соответствие «метод → method + path» | проба `/tmp/acc-p7t4a/probe-api.mjs` (см. ниже) | `ИТОГ ПРОБЫ: 0/7 методов соответствуют контракту карты` | **НЕТ** |
| 7 | тесты проверяют method+path, JSON-тело PUT/POST и коды 401/403/409/422 | `node --test test/acc-fixed-import.test.js` (копия файла исполнителя с одним удалённым словом в импорте) + чтение мока `web/test/api.test.js:26-53` | `ℹ tests 3 / pass 0 / fail 3`; подмена `fetch` объявлена как `async (url, init)` и **не читает ни `url`, ни `init`**; из кодов встречается только 401; `updateMe, deleteMe, connectCalendar, syncCalendar, deleteCalendar` не вызываются ни разу | **НЕТ** |
| 8 | отчёт `docs/tasks/P7-T4a.md` | `ls docs/tasks/P7-T4a.md` | `MISSING` (в дереве только `P7-T1.md`, `P7-T2.md`, `P7-T3.md`) | **НЕТ** |
| 9 | работа закоммичена и запушена (AGENTS.md, шаг 1 карты) | `git log --oneline main..planner/t_7687f095-p7-t4a`; `git ls-remote --heads origin 'planner/t_7687f095-*'` | оба вывода пусты | **НЕТ** |

Итог по счёту: **3 из 9** строк зелёные; если считать ровно список «КРИТЕРИИ ПРИЁМКИ» из карты
(тест, сборка, пакеты, семь методов с путями) — **2 из 4** (зелёны сборка и пакеты).

## Независимая проба: «метод → method + path»

Проба подменяет `fetch` и после каждого вызова печатает фактический HTTP-метод, `pathname`,
`content-type` и тело. Ожидания взяты из карты-исполнителя (имена и пути там объявлены
фиксированными). Вывод целиком:

```
getMe             got  method="/me" path=/api/v1[object%20Object] ct=null body=null
                  want method=GET path=/api/v1/me (тело картой не задано)  -> FAIL
updateMe          got  method="/me" path=/api/v1[object%20Object] ct=null body=null
                  want method=PUT path=/api/v1/me ct=application/json body={"notifyEnabled":true}  -> FAIL
deleteMe          got  method="/me" path=/api/v1undefined ct=null body=null
                  want method=DELETE path=/api/v1/me (тело картой не задано)  -> FAIL
listCalendars     got  method="/calendars" path=/api/v1undefined ct=null body=null
                  want method=GET path=/api/v1/calendars (тело картой не задано)  -> FAIL
connectCalendar   got  method="/calendars" path=/api/v1[object%20Object] ct=null body=null
                  want method=POST path=/api/v1/calendars ct=application/json body={"provider":"caldav",...}  -> FAIL
syncCalendar      got  method="/calendars/cal1/sync" path=/api/v1undefined ct=null body=null
                  want method=POST path=/api/v1/calendars/cal1/sync (тело картой не задано)  -> FAIL
deleteCalendar    got  method="/calendars/cal1" path=/api/v1undefined ct=null body=null
                  want method=DELETE path=/api/v1/calendars/cal1 (тело картой не задано)  -> FAIL

ИТОГ ПРОБЫ: 0/7 методов соответствуют контракту карты
```

Причина одна: сигнатура в этом же файле — `async function request(method, path, {…} = {})`
(`web/src/api.js:192`), а все семь методов зовут `request(<путь>, <объект|ничего>)`, то есть путь
уходит в слот HTTP-метода, а `path` получает объект опций либо `undefined`. Семь строк-виновников:
`web/src/api.js:278, 281, 284, 287, 290, 293, 296`. Тело `PUT`/`POST` не уходит ни разу
(`ct=null body=null`), потому что `{ body: patch }` попадает в третий аргумент при `path = undefined`.

## Проверка на поломку (mutation check)

Набор исполнителя красный уже на загрузке, поэтому «сломать и посмотреть, упадёт ли тест» на нём
нельзя — ломать нечего. Сделано три захода; все — в `/tmp`, ветка исполнителя не тронута.

1. **Свой инструмент: `/tmp/acc-checks/acc-check.test.js`** — 7 испытаний (по одному на метод),
   сверяют HTTP-метод, `pathname` и JSON-тело там, где карта его задаёт.
   Против кода как сдано: `ℹ tests 7 / pass 0 / fail 7`, первая строка каждой поломки —
   `AssertionError: getMe: HTTP-метод actual: '/me' expected: 'GET'` и далее то же самое.
2. **Зелёная линия (стенд, а не приёмка):** в приёмочном worktree поправлены ровно семь строк
   `request(...)` — и ничего больше. Тот же мой набор: `ℹ tests 7 / pass 7 / fail 0`, проба
   `ИТОГ ПРОБЫ: 7/7`. Значит инструмент чувствителен к маршрутам, а не тавтологичен.
3. **Поломка:** в исправленном стенде `getMe` переведён на `GET /nope` (одна строка).
   Результат: `ℹ tests 7 / pass 6 / fail 1`,
   `AssertionError: getMe: путь actual: '/api/v1/nope' expected: '/api/v1/me'`, проба `6/7`.
   Один испорченный маршрут — ровно одна упавшая проверка.

4. **Обратная сторона, ради которой это и делалось:** ту же поломку (`getMe` → `/nope`) я внёс
   в код **как сдано** и прогнал `npm --prefix web test` исполнителя:
   `ℹ tests 26 / pass 25 / fail 1`, `TEST_EXIT=1` — **результат не изменился ни на единицу**.
   Набор исполнителя не замечает неверного маршрута вообще.

После опытов сданный `web/src/api.js` восстановлен побайтово (sha256 `fed423c4…`, git-блоб
`de16d6c`), файлы в worktree исполнителя не менялись — сверено повторным `sha256sum` обоих файлов
в обоих worktree.

## Находки ревьюера: что подтвердилось моим прогоном

| Находка ревью | Мой вывод |
|---|---|
| 1. Ветка пуста, работа не закоммичена и не запушена | **Подтверждаю.** Уточнение: сравнивать надо с `origin/main` (`2a85d4a`), а не с локальным `main` (`fffae67`) — деревья разошлись, но коммитов карты нет ни там, ни там, и дерево `web/` в обеих точках одно и то же |
| 2. Все семь методов зовут `request` с неверной сигнатурой | **Подтверждаю.** 0/7, значения совпали с ревью точь-в-точь: `"/me"` в слоте метода, `/api/v1[object%20Object]`, `/api/v1undefined`, `ct=null body=null` |
| 3. `npm test` красный: `api.test.js` не импортируется | **Подтверждаю.** `26 / 25 / 1`, текст ошибки тот же; базлайн — `25 / 25 / 0` |
| 4. Три теста исполнителя дают 0/3 и после починки импорта | **Подтверждаю по счёту, уточняю по причинам.** Ревью называет одну причину для всего блока (присвоение `globalThis.fetch` до `setupMockFetch`). Моё исполнение: два первых теста падают на `Error: createApiClient: нужен fetch (браузер или подмена в испытаниях)` (`web/src/api.js:176`), а третий — на `Error: Expected ApiError but succeeded`: `setupMockFetch` перезаписывает переменную `mockFetch`, но в `globalThis.fetch` уже лежит замыкание предыдущего мока, поэтому 401-мок не действует и запрос «проходит» |
| 5. Тесты не проверяют поведение, которого требовал критерий | **Подтверждаю** и усилил экспериментом: неверный маршрут не меняет исход прогона исполнителя (пункт 4 проверки на поломку) |
| 6. Нет отчёта `docs/tasks/P7-T4a.md` | **Подтверждаю** — файла нет |
| 7. `headers.get` возвращает функцию, возвращающую функцию | **Подтверждаю чтением** (`web/test/api.test.js:38, 48`). Поведением не проявляется: до ветки разбора `Retry-After` ни один из трёх тестов не доходит — они падают раньше |

## Расхождения с отчётами

- **Сводка исполнителя неверна.** «passing checks for getMe, listCalendars, and error mapping (401)» —
  на самом деле `0 pass / 3 fail` в его же файле, а `npm --prefix web test` красный (`26 / 25 / 1`).
  Слово «skeleton code» в сводке тоже вводит в заблуждение: код сдан как готовый, но не ходит ни в один
  маршрут.
- **Обещанный артефакт отсутствует.** Карта требует `artifacts=["docs/tasks/P7-T4a.md"]`, файла нет;
  `metadata.changed_files` при этом фактически верен (два файла), но не закоммичен.
- **Поправка к ревью** (не влияет на вердикт): ревью сравнивало ветку с локальным `main`; на `origin/main`
  другое содержимое (`2a85d4a`), а дерево `web/` в обеих точках идентично.
- Ревью в остальном подтверждается полностью: ноль расхождений, которые я не смог бы воспроизвести.

## Чего проверить не смог

- **Зелёный CI.** Ветка не запушена, `git ls-remote` пуст — прогон CI для неё не запускался; сам
  self-hosted раннер проверять не стал, так как предмета (коммита) не существует.
- **Соответствие маршрутов обработчикам axum.** Карта объявляет пути фиксированными и запрещает
  читать Rust-код; сверка не делалась и по критериям карты не требуется.
- **Отчёт исполнителя.** Файла нет — сверять нечего.
- **Мог ли набор исполнителя стать зелёным «как задумано».** Рабочей версии тестов нет ни в одной
  ревизии (`web/test/api.test.js` — untracked, в git не попадал), поэтому «каким он был задуман»
  проверить невозможно; проверялось единственное существующее состояние — рабочая копия worktree.

## Воспроизведение

```bash
git worktree add --detach /tmp/acc-p7t4a planner/t_7687f095-p7-t4a
cp <worktree исполнителя>/web/src/api.js          /tmp/acc-p7t4a/web/src/api.js
cp <worktree исполнителя>/web/test/api.test.js    /tmp/acc-p7t4a/web/test/api.test.js
cd /tmp/acc-p7t4a/web && npm ci
npm test                      # ℹ tests 26 / pass 25 / fail 1  (TEST_EXIT=1)
npm run build                 # vite v8.3.4, ✓ built in 482ms (BUILD_EXIT=0)
node /tmp/acc-p7t4a/probe-api.mjs        # ИТОГ ПРОБЫ: 0/7
node --test /tmp/acc-checks/             # ℹ tests 7 / pass 0 / fail 7
```

`/tmp/acc-p7t4a/probe-api.mjs` и `/tmp/acc-checks/acc-check.test.js` — инструменты приёмщика,
в репозиторий не переносились (карта требует один файл отчёта); текст пробы приведён ниже, чтобы
прогон можно было воспроизвести без доступа к `/tmp`.

## Приложение: текст пробы

```js
// /tmp/acc-p7t4a/probe-api.mjs
import { createApiClient } from '/tmp/acc-p7t4a/web/src/api.js';

// [имя, HTTP-метод, путь, аргумент вызова, требуемое тело (undefined — не требуется)]
const CONTRACT = [
  ['getMe', 'GET', '/api/v1/me', undefined, undefined],
  ['updateMe', 'PUT', '/api/v1/me', { notifyEnabled: true }, { notifyEnabled: true }],
  ['deleteMe', 'DELETE', '/api/v1/me', undefined, undefined],
  ['listCalendars', 'GET', '/api/v1/calendars', undefined, undefined],
  ['connectCalendar', 'POST', '/api/v1/calendars',
    { provider: 'caldav', baseUrl: 'https://x', username: 'u', password: 'p' },
    { provider: 'caldav', baseUrl: 'https://x', username: 'u', password: 'p' }],
  ['syncCalendar', 'POST', '/api/v1/calendars/cal1/sync', 'cal1', undefined],
  ['deleteCalendar', 'DELETE', '/api/v1/calendars/cal1', 'cal1', undefined],
];

const calls = [];
const fakeFetch = async (url, init) => {
  calls.push({
    url: String(url),
    method: init?.method ?? null,
    ct: init?.headers?.['content-type'] ?? null,
    body: init?.body ?? null,
  });
  return { ok: true, status: 200, headers: { get: () => null },
           text: async () => JSON.stringify({ ok: true }) };
};

const api = createApiClient({ baseUrl: '/api/v1', fetchImpl: fakeFetch });

let failures = 0;
for (const [name, wantMethod, wantPath, arg, wantBody] of CONTRACT) {
  const before = calls.length;
  let err = null;
  try { await api[name](arg); } catch (e) { err = e; }
  const c = calls.length > before ? calls[before] : null;
  const method = err ? `THREW:${err.name}` : c.method;
  const path = c ? new URL(c.url).pathname : '-';
  const ct = c ? c.ct : null;
  const body = c ? c.body : null;
  const okMethod = method === wantMethod;
  const okPath = path === wantPath;
  const okBody = wantBody === undefined
    ? true
    : ct === 'application/json' && typeof body === 'string' && body === JSON.stringify(wantBody);
  const pass = okMethod && okPath && okBody;
  if (!pass) failures += 1;
  console.log(`${name.padEnd(17)} got  method=${JSON.stringify(method)} path=${path} ct=${JSON.stringify(ct)} body=${JSON.stringify(body)}`);
  console.log(`${' '.repeat(17)} want method=${wantMethod} path=${wantPath} ${wantBody === undefined ? '(тело картой не задано)' : `ct=application/json body=${JSON.stringify(wantBody)}`}  -> ${pass ? 'OK' : 'FAIL'}`);
}
console.log(`\nИТОГ ПРОБЫ: ${CONTRACT.length - failures}/${CONTRACT.length} методов соответствуют контракту карты`);
process.exit(failures === 0 ? 0 : 1);
```
