# Ревью P7-T4a2 · методы клиента: исправление по вердикту ревью

ВЕРДИКТ: **принято.** Все четыре ошибки предыдущей попытки (карта `t_7687f095`, ветка
`planner/t_7687f095-p7-t4a`) исправлены, все девять критериев приёмки из отчёта приёмщика
(`t_09d9ae44`, `docs/tasks/P7-T4a-acceptance.md`) закрыты. Две находки ниже — косметические
(опечатки в комментариях и формулировка в отчёте), они не блокируют приёмку.

## Что ревьюировалось

| что | значение |
|-----|----------|
| ветка | `origin/planner/t_c725ae94-p7-t4a2` |
| head | `a12395f93f7637b3b045e0064bc08b252346e1eb` |
| коммит карты | `a12395f` (родитель — `fffae67`), `git show --stat` = 3 файла: `docs/tasks/P7-T4a.md`, `web/src/api.js`, `web/test/api.test.js` |
| sha256 сданного | `web/src/api.js` = `e60a717f190970fec9563f9d2df3164426e84a1ba81da3dec89f06a156d70237`; `web/test/api.test.js` = `c33d396df8b41da25c8848fc55d77789f19a9d83d768d68a392a27ac98a8ce1c`; `docs/tasks/P7-T4a.md` = `9436de04b83e30991cfd9dfd80f41d01d4d41673c5c29f056f6cd865dbe36d52` |
| git-блоб | `web/src/api.js` = `3530c37`, `web/test/api.test.js` = `eea4ef2` |
| окружение | node v26.8.1, npm 11.19.0, vite 8.3.4 |

Гейты считались не по отчёту, а своим прогоном: `git worktree add --detach /tmp/rev-p7t4a2 a12395f`,
в него `web/node_modules` — **симлинк** на `node_modules` worktree исполнителя (сборка уже была
выполнена там; ничего в чужой worktree не копировалось и не менялось). `git status --short` в
`/home/dev/projects/planner/.worktrees/t_c725ae94` после всех опытов пуст, код исполнителя не
правился ни разу: все поломки вносились только в копии `/tmp/mut-p7t4a2`.

## Что проверено и каким выводом (команда → результат)

| # | Проверка | Команда | Вывод | Итог |
|---|----------|---------|-------|------|
| 1 | Ветка непустая и запушена | `git ls-remote --heads origin 'planner/t_c725ae94-*'` | `a12395f93f7637b3b045e0064bc08b252346e1eb refs/heads/planner/t_c725ae94-p7-t4a2` | **ДА** |
| 2 | Коммиты карты над `origin/main` | `git log --oneline origin/main..origin/planner/t_c725ae94-p7-t4a2` | `a12395f P7-T4a2: 7 именованных методов клиента …`; `merge-base` = `2a85d4a` = `origin/main` | **ДА** |
| 3 | Состав диффа | `git show --stat a12395f` | ровно 3 файла: `docs/tasks/P7-T4a.md` (+82), `web/src/api.js` (+19/−1), `web/test/api.test.js` (+169) | **ДА** |
| 4 | Экраны, `nav.js`, `tma.js`, Rust, `deploy/*` не тронуты | `git show --stat a12395f`; `git diff fffae67...a12395f --name-status` | ровно три файла карты, ничего сверх. Сверка **именно по коммиту карты, а не по `origin/main`**: локальный `main` (`fffae67`) опережает `origin/main` (`2a85d4a`) на 5 незапушенных docs-коммитов координатора (`01254ca`, `b72a01b`, `86119ab`, `3428c23`, `fffae67`), поэтому `git diff origin/main...branch` дополнительно показывает `M docs/ops/macstudio-limits.md` — это правка базы ветки, не исполнителя. `git diff origin/main...a12395f` = 4 файла (3 файла карты + этот docs-файл), `git diff fffae67...a12395f` = 3 файла | **ДА** |
| 5 | Гейт `npm test` | `cd web && npm test` (`node --test test/`), 3 прогона подряд | `ℹ tests 33 / pass 33 / fail 0`; `duration_ms 254 / 217 / 179` — стабильно | **ДА** |
| 6 | Базлайн без нового файла | по отчёту приёмщика | 25 тестов → 33, то есть новый файл `api.test.js` добавляет 8 испытаний и все 8 проходят (`✔ getMe …`, `✔ отказы 401/403/409/422 …`) | **ДА** |
| 7 | Гейт `npm run build` | `cd web && npm run build` | `vite v8.3.4`, `✓ 155 modules transformed`, `dist/assets/index-Bc_Wskzy.js 93.22 kB`, `✓ built in 421ms` | **ДА** |
| 8 | Новых зависимостей нет | `git diff --stat origin/main -- web/package.json web/package-lock.json` | пусто; в `package.json` по-прежнему только `@tma.js/sdk@3.3.0` и `vite@8.3.4` | **ДА** |
| 9 | Проба «метод → HTTP-метод + путь» | `/tmp/probe-p7t4a2/probe-api.mjs` — собственный подменный `fetch`, фиксирует `init.method`, `url.href`, `content-type`, тело | `PROBE: ВСЁ СОВПАЛО`, 7/7 (таблица ниже) | **ДА** |
| 10 | Тесты не тавтологичны | `/tmp/probe-p7t4a2/tautology.sh` — 7 заходов: в копии `/tmp/mut-p7t4a2` HTTP-метод **одного** метода подменён на неверный, каждый раз `node --test test/api.test.js` | каждый заход: `fail=1`, и падает именно «свой» тест (таблица ниже) | **ДА** |
| 11 | Ловится и неверный путь | в копии `getMe` → `GET /nope` | `ℹ tests 8 / pass 7 / fail 1`, `✖ getMe — GET /me` | **ДА** |
| 12 | Отказы 401/403/409/422 | проба, шаг «отказы» (отдельно от теста исполнителя) | `status=401: ApiError=true status=401 OK`, то же для 403/409/422 | **ДА** |
| 13 | Отчёт в ветке | `docs/tasks/P7-T4a.md` в `a12395f` | есть, с таблицей «метод → вызов», командами и их выводом, разделом ограничений | **ДА** |
| 14 | Прошлые находки ревью | `git show origin/planner/t_1b069c37-p7-t4a:docs/reviews/P7-T4a-review.md` | закрыты все 7 (см. ниже) | **ДА** |
| 15 | `beforeAll` из `node:test` | `node -e "…'beforeAll' in require('node:test')…"` | `beforeAll in node:test? false \| before? true \| after? true` — утверждение отчёта верно; в новом файле этих хуков нет вообще (`grep beforeAll test/` пусто), `globalThis.fetch` не трогается | **ДА** |

### Проба 9: подменный fetch, семь методов

```
метод                | HTTP   | URL
getMe                | GET    | http://localhost/api/v1/me                    OK
updateMe             | PUT    | http://localhost/api/v1/me                    OK
deleteMe             | DELETE | http://localhost/api/v1/me                    OK
listCalendars        | GET    | http://localhost/api/v1/calendars             OK
connectCalendar      | POST   | http://localhost/api/v1/calendars             OK
syncCalendar         | POST   | http://localhost/api/v1/calendars/cal_42/sync OK
deleteCalendar       | DELETE | http://localhost/api/v1/calendars/cal_42      OK
updateMe: content-type=application/json body="{\"reminderOffsetMin\":30,\"notifyEnabled\":true}" parsesToObject=true
connectCalendar: content-type=application/json body="{\"provider\":\"caldav\",…,\"password\":\"p\"}" parsesToObject=true
URL без [object Object]/undefined: true
PROBE: ВСЁ СОВПАЛО
```

Ни одного `[object%20Object]` и ни одного `undefined` в URL — ровно те дефекты, что были в
предыдущей попытке (`/api/v1[object%20Object]`, `/api/v1undefined`).

### Проба 10: поломка одного метода на заход

```
getMe            → POST   fail=1; упал: getMe — GET /me
updateMe         → PATCH  fail=1; упал: updateMe — PUT /me, тело уходит JSON
deleteMe         → GET    fail=1; упал: deleteMe — DELETE /me
listCalendars    → PUT    fail=1; упал: listCalendars — GET /calendars
connectCalendar  → GET    fail=1; упал: connectCalendar — POST /calendars с body caldav
syncCalendar     → GET    fail=1; упал: syncCalendar — POST /calendars/{id}/sync
deleteCalendar   → PUT    fail=1; упал: deleteCalendar — DELETE /calendars/{id}
```

Один испорченный метод — ровно один упавший тест, и всегда «свой». Набор чувствителен к
маршрутизации, то есть не тавтологичен (в предыдущей попытке та же поломка не меняла исход прогона
исполнителя вообще — см. отчёт приёмщика, «Проверка на поломку», п. 4).

## Находки

Косметические, не блокирующие приёмку (код и тесты корректны, гейты зелёные):

1. **`web/test/api.test.js:1` — «Испитания» вместо «Испытания»**, и сам шапка-комментарий открыт
   `//!`, то есть синтаксисом doc-комментария Rust: в JS это просто строчный комментарий, который до
   строки 17 не закрывается, а собирает в себя обычные строки. Что сделать: заменить `//!` на `//`
   (как в `filters.test.js`/`dom.test.js`) и поправить опечатку.
2. **`web/test/api.test.js:9` — «Правilo»**: в кириллическое слово вклинились латинские `i`, `l`, `o`;
   там же строка 13 — «Если методов вызывают без него» (согласование), строка 42 отчёта и `:13`
   комментария — «паралельном» вместо «параллельном». Что сделать: правка текста комментариев, на
   поведение не влияет.
3. **`docs/tasks/P7-T4a.md:8` — «Исправили то, что отклонило приёмку (t_7687f095): 3 из 9 критериев»**.
   По отчёту приёмщика 3 из 9 было **зелёными**, а провалено было 6 (в том числе «ветка не
   закоммичена» и «отчёта нет»); в списке «главных проблем» ниже названы только две (методы и
   отсутствие испытаний). Что сделать: переформулировать — «из 9 критериев приёмки проходили 3,
   исправлены остальные 6». Строка 44 того же файла («для каждого из 7 методов.assert») — оборванная
   фраза; строка 54 («built in 176ms») — цифра своего прогона, у меня `421ms`; это разница машин, а не
   расхождение.

Ни одна находка не затрагивает ни `web/src/api.js`, ни поведение тестов: 3 из 3 — текст в
комментариях/отчёте.

## Что исправлено относительно предыдущей попытки (все 7 находок ревью `t_1b069c37`)

| Находка ревью P7-T4a | Состояние в `a12395f` |
|---|---|
| 1. Не закоммичено и не запушено | Закрыто: `a12395f` на `origin/planner/t_c725ae94-p7-t4a2`, `git log origin/main..branch` непустой |
| 2. Все семь методов звали `request` без HTTP-метода | Закрыто: `request('GET', '/me')`, `request('PUT', '/me', { body: patch })`, `request('DELETE', '/me')`, `request('GET', '/calendars')`, `request('POST', '/calendars', { body: payload })`, `` request('POST', `/calendars/${id}/sync`) ``, `` request('DELETE', `/calendars/${id}`) `` — проба 7/7 |
| 3. `npm test` красный (`beforeAll` не экспортируется) | Закрыто: `beforeAll` в файле не встречается, `ℹ tests 33 / pass 33 / fail 0` |
| 4. Тесты падали и после починки импорта (`globalThis.fetch` присваивался не в том порядке) | Закрыто: подмена идёт через seam `createApiClient({ fetchImpl })`, `globalThis.fetch` не трогается; 8/8 зелёные |
| 5. Тесты не проверяли method/путь/тело и коды | Закрыто: 7 тестов сверяют `init.method` + `init.href`, два из них — `content-type` и `JSON.parse(init.body)`; восьмой — 401/403/409/422 с `err.status`; проба 10 доказывает чувствительность |
| 6. Нет отчёта `docs/tasks/P7-T4a.md` | Закрыто: файл в ветке, с таблицей и выводами команд |
| 7. `headers.get` в моке возвращал функцию, возвращающую функцию | Закрыто: в обоих моках `headers: { get: () => null }` — честный `null`, `parseRetryAfter` получает `null`, как в браузере без заголовка |

## Критерии приёмки из конструктора карты

| Критерий | Итог |
|---|---|
| `npm --prefix web test` зелёный, число тестов до/после в отчёте | ДА (33/33; 25 → 33) |
| `npm --prefix web run build` собирается | ДА (155 модулей, built in 421ms) |
| Таблица «метод → HTTP-метод + путь», сверяемая с пробой подменного fetch | ДА, в отчёте и в этом ревью |
| Ветка на origin содержит коммиты карты, `docs/tasks/P7-T4a.md` в ветке | ДА |
| В `package.json` нет новых пакетов | ДА |

## Чего проверить не удалось

- **CI для ветки.** `gh` на машине нет, а self-hosted раннер после перезагрузки хоста не поднимается
  (`docs/ops/ci-runner.md`), поэтому статус прогона `a12395f` я не смотрел — прогон CI не запускал и
  не наблюдал. Все гейты выше получены локально, повторным исполнением.
- **Соответствие путей реальному серверу** (`/api/v1/me`, `/api/v1/calendars`, `/api/v1/calendars/{id}/sync`).
  Проверял только соответствие контракту карты: карта фиксирует пути как данные и запрещает
  исполнителю изучать Rust-код, а ревью-карта — не расширяет эту рамку. Если сверка с
  `src/routes/*` нужна, это отдельное решение координатора.
- **`Retry-After` и `403 consentUrl` в живом ответе.** Код разбора этих полей (`readError`,
  `parseRetryAfter`) в `a12395f` не менялся и остался вне критериев карты; прогнал только те коды,
  что требует критерий (401/403/409/422).

## Что не тронуто

Ревью-карта ничего, кроме этого файла, не меняла. Ветка исполнителя и его worktree не правились:
в рабочей копии `/home/dev/projects/planner/.worktrees/t_c725ae94` `git status --short` пуст до и
после опытов, все поломки — в копиях `/tmp/mut-p7t4a2` и `/tmp/rev-p7t4a2`.
