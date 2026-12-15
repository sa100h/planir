# Web E2E smoke в реальном браузере (Playwright + CI)

**Карта:** t_01d7c376 · **Ветка:** `task/0.4.6-web-e2e-smoke` · **Статус:** сделано (в worktree этой карты)

## Что сделано

Юнит-тесты `web/test/*.test.js` работают на самодельном фейковом DOM (`TestNode`) и пропустили
регресс 0.4.4 → 0.4.5 (capture-перехватчик `attachAddGesture` на `<nav class="bottom-dock">`
заблокировал клики по переключателю видов, меню ☰ и кнопке «Отмена»). Добавлен отдельный E2E
smoke на **настоящем Chromium** поверх собранного `web/dist`.

### Изменённые файлы

- `web/package.json` — `devDependencies.playwright: 1.66.0`; новый npm-скрипт
  `"test:e2e": "node e2e/smoke.mjs"` (быстрый `npm test` остался <2с без браузера).
- `web/package-lock.json` — обновлён (`npm install`, 37 packages audited, 0 vulnerabilities).
- `web/e2e/smoke.mjs` — новый (225 строк).
- `.github/workflows/ci.yml` — шаг E2E в джобу `web`, после `npm run build`:
  - `npx playwright install chromium --with-deps` (установка браузера + системных библиотек),
  - `npm run test:e2e`.

### Как устроен `web/e2e/smoke.mjs`

Поднимает локальный HTTP-сервер (Node `http`, порт 0):
- раздача `web/dist` с правильными MIME-типам;
- мок `/api/v1/*`: `POST /api/v1/auth/whoami` (профиль), `GET /api/v1/tasks` (3 задачи), `GET /api/v1/tasks/counts`,
  `GET /api/v1/categories`, `GET /api/v1/calendars`;
- заглушка `window.Telegram.WebApp` + `window.TelegramWebviewProxy` через `page.addInitScript`
  (SDK `@tma.js/sdk` бросает `UnknownEnvError` без него); `initData` прокидывается через query
  (`?tgWebAppData=…`).

Страница открывается в headless Chromium (390×844, deviceScaleFactor 2). Проверки (6 + итоговая):

1. Страница открылась, видны задачи из мок-списка, `console.error` и `pageerror` не летят.
2. Клики по 4 кнопкам видов в нижнем доке: **Список → Матрица → Гант → Календарь** — контент экрана
   меняется (`.task-item` → `.matrix` → `.gantt` → `.cal`), активная кнопка дока обновляется.
3. ☰ Меню → шторка → переключение темы (`theme-light`) → закрытие по фону.
4. Клик по **`+`** открывает экран создания (`form.screen`, «Новая задача»).
5. Клик по задаче открывает редактирование (`.edit-screen.sheet-edit`, заголовок «Редактировать»,
   поле названия содержит «Подготовить презентацию»), «Назад» закрывает.
6. Регресс 0.4.3/0.4.4/0.4.5: удержание `+` > 500мс включает режим записи → видна кнопка «Отмена»,
   переключатель видов скрыт → «Отмена» возвращает док в обычный режим, экран создания НЕ открывается,
   переключатель видов снова кликается (матрица рендерится).
1+. Ноль `console.error` и `pageerror` за весь прогон.

## Гейты (вывод из этой карты)

```
$ cd web && npm ci --prefer-offline --no-fund --no-audit
added 36 packages in 757ms

$ cd web && npm test
ℹ tests 306
ℹ pass 306
ℹ fail 0
ℹ duration_ms 1583.588632

$ cd web && npm run build
dist/index.html                   1.35 kB │ gzip:  0.83 kB
dist/assets/index-DeELe3XF.css   22.58 kB │ gzip:  4.86 kB
dist/assets/index-CxOYmCam.js   142.57 kB │ gzip: 42.70 kB
✓ built in 260ms

$ cd web && npm run test:e2e
✓ check 1: страница открылась, задачи из мок-списка видны
✓ check 2: клики по 4 кнопкам видов — контент меняется, активная кнопка обновляется
✓ check 3: ☰ Меню → шторка, переключение темы, закрытие по фону
✓ check 5: клик по задаче открывает редактирование, «Назад» закрывает
✓ check 6 (регресс 0.4.3/0.4.4): режим записи + «Отмена» в доке — экран создания НЕ открывается, док возвращается
✓ check 4: клик по + открывает экран создания
✓ check 1+: ноль console.error и pageerror

E2E: 7/7 проверок прошло

$ actionlint .github/workflows/ci.yml
(без вывода, exit 0)

$ cargo fmt --check
(без вывода, exit 0)
```

## Как запускать

Локально:

```bash
cd web
npm ci
npm test          # быстрый юнит-прогон (<2с, без браузера)
npm run build     # сборка dist
npx playwright install chromium   # один раз — браузер для E2E (~150 МБ)
npm run test:e2e   # E2E smoke на headless Chromium
```

В CI: джоба `web` выполняет `npm ci` → `npm test` → `npm run build` → `npx playwright install chromium --with-deps`
→ `npm run test:e2e` → проверки статики → секрент-grep (секретов в коде нет).

## Ограничения и незакрытые пункты

- E2E проксирует `initData` через query-параметр `tgWebAppData` и мок API, а не через живой
  `/api/v1` и подпись: реального сервера в headless-окружении нет. Это намеренно — smoke проверяет
  UI/поведение, а не сервер (живая проверка статики и API — джоба `stand`).
- Smoke не поднимает реального `window.Telegram` SDK-инит-скваш (`@tma.js/sdk` инициализирует
  `Telegram.WebApp` заглушку); SDK `init()` не проходит полного сценария согласия — это ограничение
  headless-окружения, не баг.
- Rust не тронут: `cargo fmt --check` exit 0. Выдача не была ни малее, ни больше.
