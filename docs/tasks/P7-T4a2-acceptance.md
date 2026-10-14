# Приёмка P7-T4a2 · методы клиента: проверка исправления

ВЕРДИКТ: **ПРИНЯТО.** 9 из 9 критериев приёмки закрыты моим собственным прогоном.
Ни отчёту исполнителя (`t_c725ae94`, `docs/tasks/P7-T4a.md`), ни ревью
(`t_a4bcc3bf`, `docs/reviews/P7-T4a2-review.md`) не доверял: оба прочитаны как список
утверждений к проверке, все числа получены заново.

Приёмщик — карта `t_4611ce1a`, ветка `planner/t_4611ce1a-p7-t4a2`, приёмочный worktree
`/tmp/acc-p7t4a2` (detached на `a12395f`). В ветку исполнителя не писал ни байта:
инструменты лежат в `/tmp/probe-p7t4a2-acc/`, поломки вносились только в копию `/tmp/mut-p7t4a2`.

## Что именно принималось

| что | значение |
|-----|----------|
| ветка | `origin/planner/t_c725ae94-p7-t4a2` |
| head (сданный, принятый) | `a12395f93f7637b3b045e0064bc08b252346e1eb` |
| родитель | `fffae67` (merge-base с head = `fffae67`, коммитов карты до него нет) |
| коммит карты | `a12395f`, `git show --stat` = 3 файла: `docs/tasks/P7-T4a.md` (+82), `web/src/api.js` (+19/−1), `web/test/api.test.js` (+169) |
| окружение | node v26.8.1, npm 11.19.0, vite 8.3.4 |
| подготовка | `git worktree add --detach /tmp/acc-p7t4a2 origin/planner/t_c725ae94-p7-t4a2`; `cd web && npm install --no-audit --no-fund` → `added 34 packages in 2s`; `git status --porcelain` пусто (node_modules/dist игнорируются `.gitignore`), `web/package-lock.json` не изменился |

Принято ровно то, что лежит в коммите: приёмочный worktree — чистый detached-checkout
`a12395f`, рабочая копия исполнителя при приёмке не читалась и не менялась.
sha256 сданных файлов совпали с записанными ревьюером (независимое подтверждение):

```
git show a12395f:web/src/api.js      | sha256sum → e60a717f190970fec9563f9d2df3164426e84a1ba81da3dec89f06a156d70237
git show a12395f:web/test/api.test.js| sha256sum → c33d396df8b41da25c8848fc55d77789f19a9d83d768d68a392a27ac98a8ce1c
git show a12395f:docs/tasks/P7-T4a.md| sha256sum → 9436de04b83e30991cfd9dfd80f41d01d4d41673c5c29f056f6cd865dbe36d52
```

## Таблица «критерий → команда → вывод → итог» (9 из 9)

Критерии взяты дословно из `docs/tasks/P7-T4a-acceptance.md` (предыдущая приёмка `t_09d9ae44`,
3/9) — того же набора, по которому карта-исправление формулировала задачу.

| # | Критерий | Команда | Вывод (сокращённо, дословно) | Итог |
|---|----------|---------|------------------------------|------|
| 1 | `npm --prefix web test` зелёный | `npm --prefix web test` ×3 | `ℹ tests 33 / pass 33 / fail 0`; `duration_ms 176.03 / 276.52 / 250.93` | **ДА** |
| 2 | базлайн без нового файла + «число тестов до/после в отчёте» | `node --test test/filters.test.js test/dom.test.js`; `node --test test/api.test.js`; `grep -c '^test(' web/test/api.test.js` | базлайн `ℹ tests 25 / pass 25 / fail 0`; новый файл отдельно `ℹ tests 8 / pass 8 / fail 0`; в файле 8 вызовов `test(` → 25 + 8 = 33. Отчёт (стр. 52) даёт только «после» — 33/33; «до» (25) в отчёте не написано, замечание документационное (см. «Расхождения») | **ДА** (с замечанием) |
| 3 | `npm --prefix web run build` собирается | `npm --prefix web run build` | `vite v8.3.4`, `✓ 155 modules transformed`, `dist/assets/index-Bc_Wskzy.js 93.22 kB`, `✓ built in 275ms`, `EXIT=0` | **ДА** |
| 4 | новых пакетов нет | `git hash-object web/package.json web/package-lock.json` против `git rev-parse a12395f:web/…`; `git diff --name-status fffae67 a12395f -- web/package*.json` | `ded7d489…` и `4ee9132a…` совпадают с деревом коммита; дифф по package-файлам пуст; в `package.json` те же `dependencies {'@tma.js/sdk': '3.3.0'}`, `devDependencies {'vite': '8.3.4'}` | **ДА** |
| 5 | семь имён методов присутствуют | `git show a12395f -- web/src/api.js`; чтение `web/src/api.js:274-291` | `getMe, updateMe(patch), deleteMe, listCalendars, connectCalendar(payload), syncCalendar(id), deleteCalendar(id)` — все семь, лишних нет, сигнатуры совпадают с фиксированным контрактом карты | **ДА** |
| 6 | точное соответствие «метод → method + path» | своя проба `/tmp/probe-p7t4a2-acc/probe.mjs` (подменный `fetch`) | `PROBE: ВСЁ СОВПАЛО`, 7/7 (таблица ниже) | **ДА** |
| 7 | тесты проверяют method+path, JSON-тело PUT/POST, коды 401/403/409/422 | чтение `web/test/api.test.js` + проверка на поломку (10 мутаций) | каждый из 7 тестов сверяет `init.method` и `init.href`; `updateMe`/`connectCalendar` — ещё `content-type: application/json` и `JSON.parse(init.body)`; восьмой тест — `ApiError` с `err.status` для 401/403/409/422. Поломка: каждая из 10 мутаций → `fail=1` и падает **свой** тест, контроль `8/8` | **ДА** |
| 8 | отчёт `docs/tasks/P7-T4a.md` | `git show --stat a12395f`; `git show a12395f:docs/tasks/P7-T4a.md` | файл `A docs/tasks/P7-T4a.md` (+82) в коммите; внутри — таблица «метод → вызов», вывод команд, раздел ограничений | **ДА** |
| 9 | работа закоммичена и запушена | `git ls-remote --heads origin 'planner/t_c725ae94-*'`; `git log --oneline origin/main..a12395f` | `a12395f93f7637b3b045e0064bc08b252346e1eb refs/heads/planner/t_c725ae94-p7-t4a2` (непусто; сверх коммита карты в диапазоне только 5 docs-коммитов координатора, лежащих ниже `fffae67`) | **ДА** |

Сопутствующая сверка состава диффа (тоже критерий карты): `git diff --name-status fffae67 a12395f`
= ровно `A docs/tasks/P7-T4a.md`, `M web/src/api.js`, `A web/test/api.test.js`. Экраны, `nav.js`,
`tma.js`, Rust, `deploy/*`, `package.json` не тронуты. Дифф `web/` против `origin/main` — те же два
файла (`M web/src/api.js`, `A web/test/api.test.js`), ничего сверх.

## Своя проба подменного fetch: 7/7

`/tmp/probe-p7t4a2-acc/probe.mjs` — не из репозитория, импортирует `web/src/api.js` и подменяет
`globalThis.fetch` своим сборщиком вызовов. Ожидания — из фиксированного контракта карты.
Вывод дословно:

```
метод            | HTTP   | URL                                              | d/h
getMe            | GET    | http://localhost/api/v1/me                       | OK -
updateMe         | PUT    | http://localhost/api/v1/me                       | OK application/json
deleteMe         | DELETE | http://localhost/api/v1/me                       | OK -
listCalendars    | GET    | http://localhost/api/v1/calendars                | OK -
connectCalendar  | POST   | http://localhost/api/v1/calendars                | OK application/json
syncCalendar     | POST   | http://localhost/api/v1/calendars/cal_42/sync    | OK -
deleteCalendar   | DELETE | http://localhost/api/v1/calendars/cal_42         | OK -
URL с [object Object]/undefined: нет
отказ 401: ApiError status=401
отказ 403: ApiError status=403
отказ 409: ApiError status=409
отказ 422: ApiError status=422
PROBE: ВСЁ СОВПАЛО
```

Тела, которые проба сравнила посимвольно (не «наличие поля», а `JSON.stringify(JSON.parse(body))`):

- `updateMe({reminderOffsetMin: 30, notifyEnabled: true})` → `content-type: application/json`,
  тело `{"reminderOffsetMin":30,"notifyEnabled":true}` — разобрано и сверено;
- `connectCalendar({provider:'caldav', baseUrl:'https://ical.example.com/caldav', username:'u', password:'p'})`
  → `content-type: application/json`, тело разобрано и сверено.

Мусора от прежней ошибки роутизации нет ни одного: ни `[object%20Object]`, ни `undefined` в URL —
то есть ровно те дефекты, из-за которых предыдущая попытка дала 0/7.

## Проверка на поломку (10 мутаций, все пойманы)

Одна мутация на заход, всегда в копии `/tmp/mut-p7t4a2` (`cp` `src`+`test`, `node_modules` — симлинк
на приёмочный, чтобы не ставить пакеты заново); затем `node --test test/api.test.js`.
Скрипты: `/tmp/probe-p7t4a2-acc/mutation.sh`, `/tmp/probe-p7t4a2-acc/mutate.py`.

```
=== мутации HTTP-метода (7 методов) ===
getMe            -> POST  | tests=8 pass=7 fail=1 | упал: ✖ getMe — GET /me
updateMe         -> PATCH | tests=8 pass=7 fail=1 | упал: ✖ updateMe — PUT /me, тело уходит JSON
deleteMe         -> GET   | tests=8 pass=7 fail=1 | упал: ✖ deleteMe — DELETE /me
listCalendars    -> PUT   | tests=8 pass=7 fail=1 | упал: ✖ listCalendars — GET /calendars
connectCalendar  -> GET   | tests=8 pass=7 fail=1 | упал: ✖ connectCalendar — POST /calendars с body caldav
syncCalendar     -> GET   | tests=8 pass=7 fail=1 | упал: ✖ syncCalendar — POST /calendars/{id}/sync
deleteCalendar   -> PUT   | tests=8 pass=7 fail=1 | упал: ✖ deleteCalendar — DELETE /calendars/{id}
=== мутации пути ===
getMe            /me -> /nope    | tests=8 pass=7 fail=1 | упал: ✖ getMe — GET /me
syncCalendar     /sync убран     | tests=8 pass=7 fail=1 | упал: ✖ syncCalendar — POST /calendars/{id}/sync
=== мутация тела: JSON -> строкой (updateMe) ===
updateMe body: patch -> String(patch) | tests=8 pass=7 fail=1 | упал: ✖ updateMe — PUT /me, тело уходит JSON
=== контроль: без мутаций ===
ℹ tests 8 / pass 8 / fail 0
```

Один испорченный вызов — ровно один упавший тест, и всегда «свой». Набор чувствителен к методу,
пути и телу, то есть **не тавтологичен**: прежний набор исполнителя ту же поломку не замечал вообще
(в отчёте `t_09d9ae44`, п. 4: `getMe → /nope` не менял исход прогона — `26/25/1`).

## Находки ревьюера: подтверждаю 3 из 3, с поправкой к обоснованию

| Находка ревью (`t_a4bcc3bf`) | Мой вывод |
|---|---|
| 1. `web/test/api.test.js:1` — «Испитания» и `//!` вместо `//` | **Подтверждаю опечатку**: строка 1 дословно `'//! Испитания именованных методов клиента (web/src/api.js).'`. **Обоснование ревью неверно**: там сказано, что `//!`-комментарий «не закрывается до строки 17» — все 16 строк шапки начинаются с `//!`, каждая является отдельным строчным комментарием, синтаксис корректен. Дефект на 100 % косметический |
| 2. `web/test/api.test.js:9` — «Правilo» (латинские `i`,`l`,`o`) | **Подтверждаю дословно**: `'//! Правilo, которое делает проверку честной:'` — единственная строка во всём файле со смешением алфавитов (автопоиск по `[А-Яа-я][A-Za-z]`). Рядом ещё «паралельном» (стр. 7) и оборванное «методов.assert» (стр. 13). Поведение не затронуто |
| 3. `docs/tasks/P7-T4a.md:8` — «3 из 9 критериев» вместо 6 | **Подтверждаю**: строка 8 дословно `Исправили то, что отклонило приёмку (t_7687f095): 3 из 9 критериев.` По предыдущей приёмке (`docs/tasks/P7-T4a-acceptance.md`, «Итог по счёту») зелёными были 3, провалено 6 — формулировка инвертирована. Там же стр. 44 — оборванная фраза «для каждого из 7 методов.assert» |

Все три — текст в комментариях и отчёте; ни одна не касается `web/src/api.js` и не влияет на
гейты. Решающего значения для вердикта не имеют.

## Расхождения с отчётами

1. **Отчёт исполнителя не даёт «до».** Критерий требует «число тестов до/после в отчёте»
   (`docs/tasks/P7-T4a.md:52` — только `tests 33 · pass 33 · fail 0`). Базлайн 25 я измерил сам
   (`node --test test/filters.test.js test/dom.test.js` → `25/25/0`, плюс 8 вызовов `test(` в новом
   файле → 33). Арифметика сходится, дефект — только в тексте отчёта.
2. **Время сборки расходится, но это не расхождение по существу.** В отчёте `built in 176ms`,
   у ревьюера `421ms`, у меня `275ms` — разница машин, а не кода (`dist/assets/index-Bc_Wskzy.js
   93.22 kB` у всех совпадает).
3. **Ревью усилено моей пробой.** Ревьюер писал «все 9 критериев закрыты»; я закрываю их
   поимённо своим прогоном (таблица выше), включая поломку по пути и по телу, которых у ревьюера
   не было (у него — 7 подмен метода + 1 подмена пути, у меня 7 + 2 + 1).
4. **Поправка к предыдущей приёмке по базе сравнения.** Предыдущий приёмщик верно отметил, что
   `origin/main` = `2a85d4a` ≠ локальный `main` = `fffae67` (5 незапушенных docs-коммитов
   координатора). Для этой приёмки это тоже важно: `git log origin/main..a12395f` показывает 6
   коммитов, из которых к карте относится один — `a12395f`; состав диффа поэтому сверялся с
   `fffae67`, а не с `origin/main`.
5. Сводка исполнителя («npm test 33/33 зелёный, vite build собирается», «новые зависимости: нет»)
   **воспроизведена полностью** — расхождений, кроме п. 1, не нашёл.

## Чего проверить не смог

- **CI ветки.** `gh` на машине нет, self-hosted раннер после перезагрузки хоста не поднимается
  вручную; прогон CI для `a12395f` не запускался. Гейты проверены локально (node 26.8.1 / vite 8.3.4).
- **Сверка путей с реальными обработчиками axum.** Карта объявляет контракт фиксированным и
  запрещает изучать репозиторий сверх названных файлов; соответствие `/me`, `/calendars`,
  `/calendars/{id}/sync` маршрутам Rust-сервера не проверялось и критериями не требуется.
- **Поведение в браузере** (`globalThis.location`, реальный `fetch`, CORS) — гейты и проба идут
  в Node с подменным `fetch`, как и предусмотрено картой.
- **Устойчивость к параллельному прогону** проверена косвенно: `globalThis.fetch` в тестах не
  трогается вообще (в `web/test/*.js` — 0 вхождений `globalThis.fetch`, 21 — `fetchImpl`), мок идёт
  через seam `createApiClient({ fetchImpl })`.

## Воспроизведение

```bash
git worktree add --detach /tmp/acc-p7t4a2 origin/planner/t_c725ae94-p7-t4a2
cd /tmp/acc-p7t4a2/web && npm install --no-audit --no-fund     # added 34 packages in 2s
cd /tmp/acc-p7t4a2 && npm --prefix web test                    # ℹ tests 33 / pass 33 / fail 0
cd /tmp/acc-p7t4a2/web && node --test test/filters.test.js test/dom.test.js   # ℹ 25/25/0 (базлайн)
cd /tmp/acc-p7t4a2 && npm --prefix web run build               # ✓ 155 modules, built in 275ms
node /tmp/probe-p7t4a2-acc/probe.mjs                           # PROBE: ВСЁ СОВПАЛО (7/7)
bash /tmp/probe-p7t4a2-acc/mutation.sh                         # 10 мутаций: каждая → fail=1, свой тест
```

## Приложение: текст пробы

```js
// /tmp/probe-p7t4a2-acc/probe.mjs
import { createApiClient, ApiError } from '/tmp/acc-p7t4a2/web/src/api.js';

const BASE = 'http://localhost/api/v1';
const calls = [];
const ok = { ok: true, status: 200, statusText: 'OK', headers: { get: () => null },
             async text() { return ''; }, async json() { return {}; } };
globalThis.fetch = async (url, init) => { calls.push({ href: url.href, init }); return ok; };
const client = createApiClient({ fetchImpl: globalThis.fetch });

const cases = [
  { name: 'getMe',    call: () => client.getMe(),    method: 'GET',    path: '/me' },
  { name: 'updateMe', call: () => client.updateMe({ reminderOffsetMin: 30, notifyEnabled: true }),
    method: 'PUT', path: '/me', body: { reminderOffsetMin: 30, notifyEnabled: true } },
  { name: 'deleteMe', call: () => client.deleteMe(), method: 'DELETE', path: '/me' },
  { name: 'listCalendars', call: () => client.listCalendars(), method: 'GET', path: '/calendars' },
  { name: 'connectCalendar',
    call: () => client.connectCalendar({ provider: 'caldav', baseUrl: 'https://ical.example.com/caldav',
                                         username: 'u', password: 'p' }),
    method: 'POST', path: '/calendars',
    body: { provider: 'caldav', baseUrl: 'https://ical.example.com/caldav', username: 'u', password: 'p' } },
  { name: 'syncCalendar',   call: () => client.syncCalendar('cal_42'),   method: 'POST',   path: '/calendars/cal_42/sync' },
  { name: 'deleteCalendar', call: () => client.deleteCalendar('cal_42'), method: 'DELETE', path: '/calendars/cal_42' },
];

let bad = 0;
for (const c of cases) {
  calls.length = 0;
  await c.call();
  const { href, init } = calls[0] ?? {};
  const okMethod = init?.method === c.method;
  const okHref = href === `${BASE}${c.path}`;
  const okBody = c.body
    ? init.headers['content-type'] === 'application/json' &&
      JSON.stringify(JSON.parse(init.body)) === JSON.stringify(c.body)
    : init?.body === undefined;
  if (!(okMethod && okHref && okBody)) bad++;   // + печать строки таблицы
  console.log(`${c.name.padEnd(16)} | ${init.method.padEnd(6)} | ${href} | ${okMethod && okHref && okBody ? 'OK' : 'FAIL'}`);
}
if (calls.some((c) => /\[object|undefined|%20Object/i.test(c.href))) bad++;   // мусор в URL

for (const status of [401, 403, 409, 422]) {
  const cl = createApiClient({ fetchImpl: async () => ({
    ok: false, status, statusText: '', headers: { get: () => null },
    async text() { return ''; }, async json() { return { error: { code: 'test_error', message: 'nope' } }; } }) });
  try { await cl.listCalendars(); bad++; }
  catch (e) { if (!(e instanceof ApiError) || e.status !== status) bad++; }
}
console.log(bad === 0 ? 'PROBE: ВСЁ СОВПАЛО' : `PROBE: РАСХОЖДЕНИЙ ${bad}`);
process.exit(bad === 0 ? 0 : 1);
```
