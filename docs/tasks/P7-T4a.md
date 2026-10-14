# P7-T4a — именованные методы клиента + испытания

Дата: 2026-10-14
Карта: t_c725ae94 (P7-T4a2) · завод/вертикаль: JS/TS

## Что сделали

Исправили то, что отклонило приёмку (t_7687f095): 3 из 9 критериев.
Главные проблемы:

1. 7 именованных методов клиента (P7-T4a2) вообще отсутствовали в
   `web/src/api.js` — в коде P7-T1 были только обёртки `get/post/put/patch/del`.
   В отчётах ранее они описывались как `request('/me', {query:{}})` — без
   HTTP-метода, из-за чего `method` уходил в `options`, а `fetch` получал путь
   вместо метода.
2. Испытаний для клиента не существовало.

### Изменения

**`web/src/api.js`** — добавлены 7 именованных методов в объект, возвращаемый
`createApiClient`. Все вызывают `request('METHOD', path, ...)` — HTTP-метод
всегда первый аргумент:

| метод          | вызов                          |
|----------------|--------------------------------|
| getMe          | `GET /me`                      |
| updateMe       | `PUT /me` (JSON body)          |
| deleteMe       | `DELETE /me`                   |
| listCalendars  | `GET /calendars`               |
| connectCalendar| `POST /calendars` (JSON body)  |
| syncCalendar   | `POST /calendars/{id}/sync`    |
| deleteCalendar | `DELETE /calendars/{id}`       |

Тело PUT/POST уходит как JSON-строка (`body` передаётся через `{ body: ... }`,
а не как второй аргумент `request`, который интерпретируется как `options`).

**`web/test/api.test.js`** — новые испытания (node:test, `node:assert/strict`),
стиль как в `filters.test.js`/`dom.test.js`.
- `before`/`after`/`beforeAll` не используются: в Node v26 `beforeAll` из
  `node:test` не экспортируется.
- `fetch` подменяется через `fetchImpl`-seam (`createApiClient({ fetchImpl })`),
  так что `globalThis.fetch` не трогаются — тесты не мешают друг другу при
  паралельном `node --test test/`.
- Проверки: для каждого из 7 методов.assert `init.method` и `init.href`; для
  PUT/POST — парсим `init.body` как JSON и сверяем содержимое. Отказы
  401/403/409/422 пробрасываются `ApiError` со своим `status`.

## Как проверили

```
cd web && node --test test/
  tests 33 · pass 33 · fail 0

cd web && npm run build
  vite v8.3.4, 155 modules transformed, built in 176ms
```

Оба прогона зелёные. Для build пришлось `npm install` (в worktree не было
`node_modules`) — пакеты из уже заявленного `devDependencies` (`vite@8.3.4`),
новых зависимостей нет.

## Таблица методов ← substitute

Связь имени метода → HTTP-метод + путь, проверена подменой `fetch` в
`web/test/api.test.js`:

| метод               | init.method | init.href                          |
|---------------------|-------------|------------------------------------|
| getMe               | GET         | /me                                |
| updateMe            | PUT         | /me (JSON body)                    |
| deleteMe            | DELETE      | /me                                |
| listCalendars       | GET         | /calendars                         |
| connectCalendar     | POST        | /calendars (JSON body)             |
| syncCalendar        | POST        | /calendars/{id}/sync               |
| deleteCalendar      | DELETE      | /calendars/{id}                    |

## Ограничения / не закрыто

- В worktree отсутствовал `node_modules`; добавлен локально для прогона build.
  Коммитировать `node_modules` не стало (gitignored).
- Тесты проверяют только объявление клиента (метод + путь + тело + отказы);
  раскладки экранов/P7-T3…P7-T4 не испытываются — это смежные задачи.
