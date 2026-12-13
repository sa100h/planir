# Mini App «Планир» — требования к узлу и браузеру

Карта 0.4.0-10 (`miniapp-host-reqs`). Документ зафиксирует: **при каких условиях
Mini App открывается у пользователя**, что должно отдавать площадка, и как это
проверяется (`deploy/staging/miniapp-smoke.py`). Параметры зафиксированы по
коду и тестам, а не по соображениям — все числа проверены на сборке
`web/` в этой ветке (см. отчёт `docs/tasks/0.4.10.md`).

## Что Mini App есть в этом проекте

Клиентский каркас Vite + JS без фреймворка, бандл `@tma.js/sdk` **внутри**
сборки (не CDN), сервер отдаёт статику из `web/dist` через `ServeDir`
(`src/http/static_files.rs`) поверх SPA-фолбэка. Собирается:

```
web/dist/index.html                        1.35 kB (gzip 0.82 kB)
web/dist/assets/index-CyCCVegm.js         139.92 kB (gzip 41.88 kB)
web/dist/assets/index-DcNrts9M.css        21.42 kB (gzip 4.71 kB)
```

## Требования

### Клиент и Telegram

| Платформа | Требование | Статус проверки |
|---|---|---|
| iOS (iPhone/iPad) | Клиент с поддержкой Mini Apps (выпуск Mini Apps в начале 2023; SDK 3.3.0 требует современный iOS) | Вывод по документации и коду — живьём не прогонял (нет iOS-клиента) |
| Android | Тот же класс: клиент с поддержкой Mini Apps | То же |
| Desktop (web/desktop-клиенты) | То же | То же |
| Telegram Web (web.telegram.org) | Фрейминг разрешён `frame-ancestors` (`web/CSP.md`) | По CSP — проверено заголовками dev/preview |
| Обычный браузер (вне Telegram) | Приложение открывается, но без `initData` все запросы к API получат 401 (см. ниже) | По коду (`web/src/tma.js`, `src/auth/extractor.rs`) |

Достоверные по факту (тесты карты 0.4.0-10): Mini App **не стартует** как
платежеспособное приложение без Telegram — SDK не инициализируется, `initData`
отсутствует, и `web/src/api.js` отдаёт `401` на любой запрос.

**Versions:** exact минимальную версию Telegram-клиента репозиторий не фиксирует
и подпись у пользователя не проверяет — проверка идёт по `initData` (HMAC + TTL 1 час,
`src/auth/initdata.rs`), а не по версии клиента. Установка/обновление клиента до
сборки, поддерживающей Mini Apps, — требование **пользователя**, а не узла.

### initData

- Telegram передаёт подписанную строку `initData` через SDK; клиент отправляет
  её заголовком `x-telegram-init-data` (`web/src/api.js` →
  `src/auth/extractor.rs::INIT_DATA_HEADER`). ТЗ упоминает
  `Authorization: tma ***` — клиентский контракт сервера иной (расхождение записано
  в P7-T1); сервер читает только `x-telegram-init-data`.
- Сервер проверяет подпись HMAC-SHA256 (`"WebAppData"` + bot_token) и
  `auth_date` не старше **1 часа** (`AUTH_TTL_SECS = 3600`, `CLOCK_SKEW_SECS = 60`).
- **Без `initData`:** страница открывается (SDK инициализировать нечем — рендер
  не падает, см. `web/src/tma.js`), но API-вызовы получают `401`; клиент не повторяет
  их насильно — показывает «Сессия истекла» и просит перезапустить Mini App.
- **Dev-only:** в dev-сборке `initData` можно подставить параметром строки запроса
  (`?initData=…`) или `initTelegram({ devInitData })`. Во **прод-сборке** эта ветка
  вырезается (`import.meta.env.DEV` → `false`, проверяется грепом по `dist/`).
  Строка `initData` в URL dev-сборки не фигурирует в прод-артефактах.
- В `initData` входит `user` (id, username/first_name/last_name) — используется
  только для отображения, **не для доступа**; решения принимает сервер.

### HTTPS и сертификат

- Mini App **обязательно** открывается по HTTPS. Telegram не открывает Mini App
  по HTTP. Сертификат — валидный, без редиректов на HTTP; блокер P9-T1 — выбор
  площадки и ACME-выпуск.
- В этом проекте HTTPS наружу даёт **Caddy** (`deploy/Caddyfile.prod`, локально —
  профиль `https` с self-signed `localhost:8443`). Внешняя `.prod` конфигурация
  отдаёт HSTS (`max-age=31536000; includeSubDomains`), `X-Content-Type-Options`,
  `X-Frame-Options DENY`, `Referrer-Policy`, `Permissions-Policy`, без `Server`.
- **Замечание по тезорам самая важная:** в Caddyfile.prod **не зашита CSP** —
  это расхождение с `web/CSP.md` («прод (P9-T1): заголовок от площадки»).
  Mini App от того строит доверие к `frame-ancestors 'self' https://web.telegram.org
  https://*.telegram.org`, и без CSP-заголовка страница живёт без политики
  безопасности. Проверка ниже репортирует это. Неисправлено в этой карте —
  фиксация и протокол проверка в карте 0.4.0-10, починка — отдельная карта.
- `web/csp.md` задаёт политику для dev/preview через `vite.config.js`
  (`server.headers`/`preview.headers`) — единственный источник правды там.
- Минимум `/`, `/assets/*` и `/healthz` должны отдаваться **200**, без редиректов
  и с кэшируемой статикой (без `no-store`).

### Ограничения WebView / рантайма

- **No inline scripts.** `script-src 'self'` без `'unsafe-inline'`; текст в
  разметку — только `textContent` (`web/src/tma.js`), инлайновые `<script>`
  запрещены и dev- и прод-генерацией.
- **Фрейминг** только Telegram (`frame-ancestors 'self' https://web.telegram.org https://*.telegram.org`).
- **Стили** — `style-src 'self' 'unsafe-inline'` (Vite dev-режим + инлайны Telegram-клиента).
- **Ассеты** — `img-src 'self' data:`, `font-src 'self'`, `connect-src 'self'`.
- **Ограничения сборки:** `vite build`, `target es2022`, `base './'` — относительные
  пути, Mini App может жить и в подкаталоге; `sourcemap: false` (исходники в статику не отдаются).
- **Viewport** — `width=device-width, initial-scale=1, viewport-fit=cover`; safe-area
  задаются Telegram-клиентом.
- **Память/ватеры:** приложение держит всю страницу в DOM (не SPA-роутер с виланами),
  статические ресурсы — один JS/CSS бандл (~164 КБ), не более.

## Что проверяется smoke-скриптом

`deploy/staging/miniapp-smoke.py` (stdlib-only, подойдёт и под Node-free стенд):

1. `GET /` — 200, `Content-Type: text/html`, наличие `Content-Security-Policy`,
   нет `no-store` в `Cache-Control`, нет 3xx.
2. `GET` каждого ассета из `web/dist` (`/`, `/assets/*`, `index.html`) — 200,
   `Content-Type` по расширению (JS/CSS), нет `no-store`, нет 3xx.
3. `GET /healthz` — 200, тело содержит `"status":"ok"`.
4. Сравнение `dist` с живой статикой: `Content-Length` / хеши должны совпадать.

Скрипт возвращает 0 при всём зелёном, 1 при любом фейле.
