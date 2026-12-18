# CSP и заголовки безопасности Mini App

Документ отвечает на три вопроса: какая политика, почему именно такая и **кто её
отдаёт** на каждом стенде. Источник правды по значению — `web/vite.config.js`
(константы `CSP` и `SECURITY_HEADERS`), потому что именно она попадает в ответы
dev- и preview-сервера в этом репозитории. При правке менять обе точки.

## Политика

```
default-src 'self';
script-src 'self';
style-src 'self' 'unsafe-inline';
img-src 'self' data:;
font-src 'self';
connect-src 'self';
object-src 'none';
base-uri 'none';
form-action 'none';
worker-src 'self';
manifest-src 'self';
frame-ancestors 'self' https://web.telegram.org https://*.telegram.org
```

Плюс заголовки гигиены:

```
X-Content-Type-Options: nosniff
Referrer-Policy: no-referrer
Permissions-Policy: microphone=(self), camera=(), geolocation=()
```

## Почему так

- **`script-src 'self'` без `'unsafe-inline'`.** Это главное требование ТЗ
  («No inline scripts»): инлайновый скрипт — типовая точка входа для XSS, и
  разрешить его означает разрешить внедрение кода. Отсюда же правило в коде:
  текст в разметку ставится `textContent`, а не `innerHTML`
  (`web/src/tma.js`).
- **Внешних origin в политике нет.** ТЗ перечисляет `<tma.js>` и `<api>` как
  источники, потому что предполагает CDN; в этой сборке `@tma.js/sdk` — часть
  бандла Vite, а `/api` в dev и preview идёт через прокси того же origin. Меньше
  разрешённых источников — меньше поверхностей: `script-src 'self'` и
  `connect-src 'self'` покрывают всё, что нужно.
- **`style-src 'unsafe-inline'`** — как в ТЗ: Vite вставляет `<style>` в
  dev-режиме, а Telegram-клиент добавляет инлайновые стили в разметку страницы.
  На `script-src` эта поблажка не распространяется.
- **`img-src … data:`** — иконки и превью, встроенные в разметку.
- **`frame-ancestors`** разрешает встраивание только Telegram
  (`https://web.telegram.org`, поддомены `telegram.org`) и свой домен: Mini App
  по определению открывается внутри web-клиента Telegram, а посторонние сайты
  не должны встраивать её (иначе clickjacking поверх интерфейса).
- **`object-src 'none'`, `base-uri 'none'`, `form-action 'none'`** — приложение не
  использует плагины, не переопределяет `<base>` и не отправляет формы на другие
  адреса; запрет закрывает старые классы атак (подмена базы URL, эксфильтрация
  через форму).
- **`worker-src 'self'` и `manifest-src 'self'`** — PWA-оболочка (0.6.0-2):
  сервис-воркер и манифест живут на том же origin (`/sw.js` и
  `/manifest.webmanifest` собираются Vite вместе со статикой). Внешних источников
  для них нет вовсе.
- **`Permissions-Policy: microphone=(self)`** — понадобится экрану голосового
  ввода (P7-T3: `MediaDevices.getUserMedia`); камера и геолокация не нужны
  приложению вовсе, поэтому запрещены сразу.

## Кто отдаёт заголовки

| Стенд | Как попадают заголовки | Проверка |
| --- | --- | --- |
| dev (`npm run dev`) | `server.headers` из `vite.config.js` | `curl -I` по адресу dev-сервера |
| preview (`npm run build && npm run preview`) | `preview.headers` из `vite.config.js` | то же по адресу preview |
| прод (P9-T1) | **заголовком HTTP от площадки** (Caddy — `header { … }`, Cloudflare/Vercel — `_headers`/`vercel.json`) **плюс** ответами самого приложения | `curl -I` по публичному адресу |
| любой, где сайт отдаёт Rust-приложение напрямую | статический слой `src/http/static_files.rs` (middleware `static_security_headers`) | `deploy/staging/miniapp-smoke.py` |

Защита второго уровня нужна намеренно: в карте 0.4.0-10 выявлено, что Caddy-конфигурация
в этом репозитории (`deploy/Caddyfile.prod`) CSP не выставляет — приложение отдаёт CSP
само, на ответе статики (и SPA-фолбэк), поэтому Mini App открывается под политикой
даже в стендах без Caddy. Конфликт политик не возникает: значение CSP здесь совпадает
с `web/vite.config.js`, а Caddy при наличии перезаписывает/дополняет своим заголовком
(дубль `Content-Security-Policy` от двух слоёв разрешён: первые директивные значения
объединяются, `default-src`/`script-src` одинаковые).

Важно: **GitHub Pages заголовки отдавать не умеет** (ТЗ перечисляет его как
вариант статического хостинга). Если выбирать его, CSP придётся дублировать
`<meta http-equiv="Content-Security-Policy">` — это слабее заголовка (не
действует на часть директив и не покрывает не-HTML ответы), поэтому Caddy или
Vercel в роли площадки предпочтительнее; выбор фиксируется в P9-T1.

## Что проверяется сейчас

- Заголовки приходят на оба сервера из таблицы выше — проверено на P7-T1
  (`curl -I` + сравнение с константой `CSP` из `vite.config.js`).
- В собранной статике нет инлайновых скриптов: `dist/index.html` содержит только
  `<script type="module" src="…">`, а dev-ветка с локальным `initData`
  вырезается из прод-сборки (`import.meta.env.DEV` подменяется на `false`), что
  видно грепом по `dist/`.
- `worker-src 'self'` и `manifest-src 'self'` — проверяются в
  `tests/static_headers.rs` (CSP на `/` и на `/assets/*`) и в `web/test/sw.test.js`
  (содержимое сгенерированного `dist/sw.js`).
