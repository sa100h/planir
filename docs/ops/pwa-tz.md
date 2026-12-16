# ТЗ: PWA-приложение Планира и вход по устройству (v0.6.0)

Статус: **утверждено владельцем 16.12.2026**, разбито на карты `0.6.0-1…0.6.0-5` + «Релиз 0.6.0».
Источник требований: владелец хочет открывать Планир с iPhone как отдельное веб-приложение
(иконка на домашнем экране, без адресной строки и без Telegram), с полноценным офлайн-режимом.
Ответы владельца на вопросы перед написанием ТЗ:

| Вопрос | Решение владельца |
| --- | --- |
| Авторизация в PWA | **Магия из бота + код подтверждения в боте** (безопаснее, чем просто долгоживущий токен) |
| Формат приложения | **PWA «На экран Домой»** (manifest + service worker + иконки), без Apple Developer, без `.ipa` |
| Российский входной узел | **Отдельной картой позже, в 0.6.0 не входит** |
| Офлайн-режим | **Полный**: кэш задач/категорий/профиля + очередь неотправленных действий (outbox) |

---

## 1. Решения (зафиксированы, не пересматривать в картах)

1. **Формат.** PWA (Progressive Web App): устанавливается из Safari/Chrome через «На экран Домой»,
   открывается в `display: standalone`, живёт на том же origin, что и Mini App
   (`/`, `/assets/*`, `/api/v1/*`). Никаких отдельных поддоменов и нового деплоя.
2. **Два способа аутентификации, один `AuthUser`.**
   - `x-telegram-init-data` — как сейчас (Mini App в Telegram, TTL 1 час) — **не ломать**.
   - `Authorization: Bearer <device_token>` — новый (PWA-режим).
   Экстрактор `src/auth/extractor.rs` принимает оба, приоритет: Bearer → initData.
3. **Вход в PWA (код из бота).** PWA создаёт запрос входа (`POST /api/v1/auth/pwa/start`) и получает
   `request_id` + 6-значный `code` + deep-link в бота (`https://t.me/<bot>?start=pwa_<request_id>`).
   Пользователь открывает бота (кнопка или вручную), бот показывает код и кнопки «✅ Войти» /
   «❌ Отмена». После подтверждения PWA **опросом** (`GET /api/v1/auth/pwa/status`) забирает
   одноразовый `device_token`. Код в боте и код в PWA должны совпасть (сверка глазами).
4. **Device-токен.** 32 случайных байта (`CSPRNG`), клиенту отдаётся один раз в base64url;
   в БД хранится только `sha256(token)`. Срок жизни 180 дней (sliding: продлевается при
   использовании, `last_seen_at`), отзыв мгновенный (`revoked_at`). Запрос входа живёт 10 минут.
5. **Офлайн.** Клиент хранит задачи, категории, профиль в IndexedDB; при отсутствии сети экран
   рисуется из кэша, а изменяющие действия (создать / изменить / сменить статус / удалить)
   пишутся в `outbox` и повторяются FIFO при появлении сети. Оптимистичное обновление UI.
6. **Идемпотентность и конфликты.**
   - Офлайн-созданная задача получает `id = crypto.randomUUID()` на клиенте; сервер обязан
     принимать `id` в `POST /api/v1/tasks` идемпотентно.
   - Для изменений клиент присылает `base_updated_at` (или `If-Unmodified-Since`); если на
     сервере задача новее — `409 Conflict` с текущей версией, клиент показывает выбор
     «Оставить моё / Принять серверное».
7. **Вне 0.6.0:** российский входной узел (реверс-прокси на VPS РФ) — отдельная карта позже;
   нативная iOS-сборка (`.ipa`, TestFlight, App Store); push-уведомления; офлайн для голоса,
   обратной связи, календаря и создания задач из бота.

---

## 2. Пользовательские сценарии (что должно работать в итоге)

1. **Установка.** Пользователь открывает ссылку на Планир в Safari → «Поделиться» → «На экран Домой»
   → иконка «Планир» на домашнем экране. Запуск — полноэкранный (`standalone`), без адресной
   строки Safari, с учётом `viewport-fit=cover` и безопасных зон iOS.
2. **Первый запуск PWA.** Экран входа: логотип/название, крупный 6-значный код, кнопка
   «Открыть бота в Telegram» (deep-link), подсказка «Отправьте боту код или нажмите «Войти»»,
   индикатор ожидания. После подтверждения в боте PWA сама получает токен (опрос раз в 2–3 с),
   сохраняет его и открывает список задач.
3. **Вход при наличии Telegram.** Если PWA открыта внутри Telegram (Mini App) — экран входа не
   показывается, работает `initData`, как раньше.
4. **Повторный вход / отзыв.** В настройках PWA — раздел «Устройства»: список устройств
   (название, дата последнего входа), кнопка «Выйти на этом устройстве», «Отозвать» для других.
   После отзыва API отвечает 401 → клиент очищает токен, кэш и показывает экран входа.
5. **Офлайн.** Без сети: список/матрица/календарь открываются из кэша; статусы и правки
   применяются оптимистично; в шапке/доке виден бейдж «Офлайн · N изменений». При появлении
   сети очередь уходит на сервер, бейдж меняется на «Синхронизация…» → «Всё сохранено».
6. **Конфликт.** Если задачу изменили на другом устройстве, пока PWA была офлайн, — при синхронизации
   показывается уведомление «Задача изменена на другом устройстве» с выбором «Оставить моё» /
   «Принять серверное». Без выбора операция не повторяется (не зацикливается).
7. **Mini App в Telegram** продолжает работать без изменений (регресса нет: тесты и E2E зелёные).

---

## 3. Бэкенд: авторизация PWA

### 3.1 Миграция БД: `migrations/20261217000000_pwa_devices.sql`

```sql
CREATE TABLE pwa_login_requests (
    id           UUID PRIMARY KEY,
    code         TEXT NOT NULL,                      -- 6 цифр, криптостойкий генератор
    status       TEXT NOT NULL DEFAULT 'pending'
                 CHECK (status IN ('pending', 'approved', 'rejected', 'consumed', 'expired')),
    tg_user_id   BIGINT,                             -- заполняется при подтверждении в боте
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at   TIMESTAMPTZ NOT NULL,               -- now() + 10 минут
    created_ip   TEXT,                               -- IP, с которого создан запрос (для антифишинга)
    approved_at  TIMESTAMPTZ,
    consumed_at  TIMESTAMPTZ
);
CREATE INDEX pwa_login_requests_pending_idx ON pwa_login_requests (code)
    WHERE status = 'pending';

CREATE TABLE pwa_devices (
    id            UUID PRIMARY KEY,
    user_id       UUID NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    token_hash    TEXT NOT NULL UNIQUE,              -- sha256(token), hex
    device_name   TEXT NOT NULL DEFAULT '',          -- «iPhone Safari» (≤ 64 символов)
    user_agent    TEXT,                              -- сырой User-Agent (≤ 300 символов), не логируется
    last_ip       TEXT,                              -- IP последнего входа по этому устройству (для уведомления)
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    revoked_at    TIMESTAMPTZ
);
CREATE INDEX pwa_devices_user_idx ON pwa_devices (user_id) WHERE revoked_at IS NULL;
```

Требования:
- `pwa_login_requests` старше суток чистятся (при создании нового запроса или джобом; достаточно
  `DELETE ... WHERE expires_at < now() - interval '1 day'` в `start`).
- Ни `code`, ни `token` никогда не пишутся в лог и не возвращаются в сообщениях об ошибках.
- Миграция идемпотентна (`CREATE TABLE IF NOT EXISTS`) и проходит на существующей БД прода.

### 3.2 Публичные эндпоинты (без auth)

#### `POST /api/v1/auth/pwa/start`
Запрос:
```json
{ "device_name": "iPhone · Safari" }
```
(`device_name` необязателен; обрезать до 64 символов, вычистить управляющие символы.)

Ответ `201 Created`:
```json
{
  "request_id": "8c4a1e0e-4d0e-4b5e-9c6b-1f7f7e2a3d11",
  "code": "482913",
  "bot_username": "plannir_bot",
  "deep_link": "https://t.me/plannir_bot?start=pwa_8c4a1e0e-4d0e-4b5e-9c6b-1f7f7e2a3d11",
  "expires_in": 600,
  "poll_interval": 2
}
```
- `bot_username` — из конфигурации/бота (`getMe` при старте), без ведущего `@`.
- Rate-limit по IP: **10 запросов/час** (существующий `src/ratelimit/mod.rs`). Код — 6 цифр
  (`rand::rngs::OsRng`), при коллизии среди активных `pending` — перегенерировать.
- `deep_link` — базовый `https://t.me/<bot_username>` (без `MINI_APP_URL`! это обычная ссылка
  в чат бота, а не web-app кнопка).

#### `GET /api/v1/auth/pwa/status?request_id=<uuid>`
Ответ `200 OK`:
```json
{ "status": "pending" }
```
или, ровно один раз при переходе в `approved`:
```json
{ "status": "approved", "token": "<base64url 43 символа>", "device_name": "iPhone · Safari" }
```
а при повторном опросе уже `{"status": "consumed"}` (без токена).
- `pending` → (бот подтвердил) → `approved` → (первый `status`-опрос) → `consumed`.
- `rejected` / `expired` — соответствующий статус, без токена.
- На переходе `approved→consumed`: создать `pwa_devices` (user по `tg_user_id`),
  вернуть токен один раз, проставить `consumed_at`.
- Rate-limit по IP: **1000 запросов/час** (опрос раз в 2–3 с — это до ~1200/час при 10 мин;
  лимит должен покрывать нормальный опрос, но отсекать перебор). Неизвестный `request_id` → `404`
  с `{"error":{"code":"not_found"}}` (без утечки подробностей).
- Просроченный (`expires_at < now()`, статус `pending`) при опросе → `expired`.

#### `DELETE /api/v1/auth/pwa/requests/{request_id}` (по желанию — можно не делать)
Не обязателен в MVP (PWA просто даёт запросу истечь). В карту не включать.

### 3.3 Защищённые эндпоинты (Bearer или initData → `AuthUser`)

#### `POST /api/v1/auth/pwa/logout`
Отзывает токен текущего устройства (`revoked_at = now()`). Ответ `204 No Content`.
Повторный вызов с уже отозванным токеном → `401` (обычное поведение экстрактора).

#### `GET /api/v1/auth/pwa/devices`
```json
{
  "devices": [
    { "id": "…", "device_name": "iPhone · Safari", "created_at": "…", "last_seen_at": "…", "current": true },
    { "id": "…", "device_name": "MacBook Chrome",  "created_at": "…", "last_seen_at": "…", "current": false }
  ]
}
```
Только активные (`revoked_at IS NULL`), сортировка `last_seen_at DESC`.
Для запроса с `initData` (Mini App) поле `current` = `false` у всех (у initData нет device id).

#### `DELETE /api/v1/auth/pwa/devices/{id}`
Отзыв устройства пользователя. Нельзя отозвать чужое (→ `404`). Ответ `204`.
Отзыв текущего токена через этот эндпоинт допустим (эквивалент logout).

### 3.4 Экстрактор `AuthUser` (`src/auth/extractor.rs`)

1. Если есть `Authorization: Bearer <token>`:
   - `sha256(token)` → `pwa_devices` WHERE `token_hash = $1 AND revoked_at IS NULL`;
   - ненайден / отозван / `last_seen_at < now() - 180 дней` → `401 Unauthorized`;
   - иначе: `user_id` → `users` (тот же путь, что для initData), `id = user_id` Telegram-id
     (или внутренний — смотреть, что использует `AuthUser.id`; сохранить семантику существующего кода);
   - `last_seen_at = now()` — обновлять не чаще раза в 5 минут (throttle, чтобы не писать на каждый запрос);
   - `VerifiedInitData` для Bearer-пути: если структура обязательна в `AuthUser` — добавить
     альтернативный конструктор/поле `AuthSource::{InitData, Device}`; не ломать существующих
     вызывающих (проще: `AuthUser.init_data: Option<VerifiedInitData>` и `source: AuthSource`).
2. Иначе — существующая проверка `x-telegram-init-data` без изменений.
3. Никакие тексты ошибок не раскрывают причину (просто `401`).

### 3.5 Бот: подтверждение входа

- Deep-link `?start=pwa_<request_id>` обрабатывается в `src/bot/handlers/start.rs`.
  Найти `pwa_login_requests` с `id = <uuid>`, `status = 'pending'`, `expires_at > now()`:
  - найден → отправить сообщение:
    ```
    Вход в приложение «Планир»

    Код подтверждения: 482913
    Устройство: iPhone · Safari

    Нажмите «Войти», если это вы. Код должен совпадать с тем, что показан в приложении.
    Запрос создан с IP: 203.0.113.7
    Если вы не открывали приложение и не запускали вход — нажмите «Отмена» и никому не сообщайте код.
    ```
    с inline-кнопками «✅ Войти» (`pwa:ok:<uuid>`) и «❌ Отмена» (`pwa:no:<uuid>`).
    IP берётся из `pwa_login_requests.created_ip` (адрес клиента, сделавшего `start`;
    заголовки `X-Forwarded-For` — только от доверенного прокси Caddy, см. §7).
  - не найден / истёк / уже обработан → «Запрос на вход устарел. Откройте приложение и попробуйте снова.»
- `CallbackAction` (`src/bot/handlers/callbacks.rs`): добавляются `PwaApprove { request_id }` и
  `PwaReject { request_id }`. Кодирование `pwa:ok:<uuid>` / `pwa:no:<uuid>` укладывается в 64 байта
  (проверить тестом кодека).
- Обработка callback:
  - проверять, что запрос существует, `pending`, не истёк; иначе `answerCallbackQuery` с
    «Запрос устарел» и не менять статус;
  - `pwa:ok` → `status='approved'`, `tg_user_id = update.callback_query.from.id`, `approved_at=now()`;
    `editMessageText`: «✅ Вход подтверждён. Возвращайтесь в приложение.»;
  - `pwa:no` → `status='rejected'`; `editMessageText`: «❌ Вход отменён. Запрос в приложении можно
    повторить.»;
  - повторное нажатие (запрос уже не `pending`) → `answerCallbackQuery` «Уже обработано».
- **Fallback текстом:** если пользователь присылает боту сообщение ровно из 6 цифр, и есть
  активный `pending`-запрос с таким `code` (созданный ≤ 10 мин назад, любой; если несколько —
  самый свежий), выполнить то же подтверждение, что и по кнопке, и ответить
  «✅ Вход подтверждён». Если активного запроса с таким кодом нет — бот не отвечает (или коротко
  «Код не найден или устарел»). Важен только сценарий «код прислал сам владелец аккаунта» —
  `tg_user_id` в запрос не писать до подтверждения.
- **Лимит fallback-попыток:** не более 5 неудачных попыток ввода кода (сообщениями из 6 цифр, не
  совпавшие с активным `pending`-запросом) на пользователя в час; при превышении бот отвечает
  «Слишком много попыток, попробуйте позже» и не обрабатывает коды до истечения окна.
- **Уведомление о новом устройстве:** в момент создания записи `pwa_devices` (переход
  `approved → consumed`, §3.2) бот отправляет в личку `tg_user_id` сообщение:
  ```
  Вход в приложение «Планир» с нового устройства

  Устройство: iPhone · Safari
  Время: 16.12.2026 18:42 UTC
  IP: 203.0.113.7
  ```
  с inline-кнопкой «Отозвать» (`pwa:rv:<device_id>`; кодируется в ≤64 байта). По нажатию —
  `revoked_at = now()` у этого устройства, `editMessageText`: «Устройство отозвано. Если это были
  не вы — смените пароль Telegram и проверьте активные сессии.». Повторное нажатие → «Уже отозвано».
  `IP` в уведомлении — `pwa_devices.last_ip` (заполняется из `pwa_login_requests.created_ip` при
  создании устройства).
- Команды бота не добавляются (никаких `/login` — код из PWA сам приведёт в бота через deep-link).

### 3.6 Тесты бэкенда (обязательные)

- Unit: генерация кода (6 цифр), `deep_link`, истечение запроса, `Bearer`-экстрактор (валидный,
  неизвестный, отозванный, просроченный 180 дней), throttle `last_seen_at`, кодек callback
  `pwa:ok:/pwa:no:` (≤64 байт, `parse`).
- Интеграционные (`tests/`): полный цикл `start → status(pending) → бот approve → status(approved+token)
  → status(consumed) → запрос с Bearer к `/api/v1/me` → logout → 401`; краевые:
  `rejected`, `expired`, повторный `status`, чужой `DELETE device` → 404, rate-limit на `start`.
- Регресс: существующие тесты `initData` и всех маршрутов — зелёные.

---

## 4. PWA-оболочка (клиент)

### 4.1 Манифест и иконки
- `web/public/manifest.webmanifest` (Vite копирует `public/` в `dist/`):
  ```json
  {
    "name": "Планир",
    "short_name": "Планир",
    "lang": "ru",
    "start_url": "/",
    "scope": "/",
    "display": "standalone",
    "orientation": "portrait",
    "background_color": "#0f1720",
    "theme_color": "#0f1720",
    "icons": [
      { "src": "/icons/icon-192.png", "sizes": "192x192", "type": "image/png" },
      { "src": "/icons/icon-512.png", "sizes": "512x512", "type": "image/png" },
      { "src": "/icons/maskable-512.png", "sizes": "512x512", "type": "image/png", "purpose": "maskable" }
    ]
  }
  ```
- Иконки: `web/public/icons/apple-touch-icon.png` (180×180), `icon-192.png`, `icon-512.png`,
  `maskable-512.png` — сгенерировать из простого SVG-знака (буква/галочка «П» на тёмном фоне;
  светлая тема — тот же знак; допустимо сгенерировать скриптом `web/scripts/gen-icons.mjs` на
  `sharp` или нарисовать PNG через canvas без новых тяжёлых зависимостей). Иконки коммитятся в
  репозиторий; скрипт — по желанию.
- `web/index.html`:
  - `<link rel="manifest" href="/manifest.webmanifest">` (Vite: `./manifest.webmanifest` → в сборке
    корень; проверить, что путь работает и в dev, и в `dist/`);
  - `<link rel="apple-touch-icon" href="/icons/apple-touch-icon.png">`;
  - `<meta name="theme-color" content="#0f1720">`;
  - `<meta name="apple-mobile-web-app-capable" content="yes">`;
  - `<meta name="apple-mobile-web-app-status-bar-style" content="black-translucent">`;
  - `<meta name="apple-mobile-web-app-title" content="Планир">`;
  - существующий viewport (`user-scalable=no`, `viewport-fit=cover`) — сохранить.
- CSP (`src/http/static_files.rs::CSP_POLICY`): добавить `worker-src 'self'` и `manifest-src 'self'`
  (и там, где CSP дублируется в `web/CSP.md` / тестах — синхронизировать).

### 4.2 Service worker (`web/sw.js` / `web/src/sw.js`)
- Регистрация — в точке входа (`tma.js`/`main`), только если `'serviceWorker' in navigator` и не
  dev-режим; ошибки регистрации не ломают приложение (только `console.warn`).
- Предкеш оболочки: `index.html`, JS/CSS из сборки, иконки, `manifest.webmanifest`. Список
  файлов генерируется на этапе сборки (Vite-плагин или маленький скрипт, который пишет
  `dist/sw.js` с массивом ассетов и версией = хэш сборки) — чтобы имена с хэшами всегда совпадали.
- Стратегии `fetch`:
  - навигация (`request.mode === 'navigate'`) — сеть, при ошибке/таймауте (>3 с) — кэш `index.html`;
  - `/assets/*`, иконки, `manifest.webmanifest` — cache-first;
  - `/api/v1/*` — **не перехватывать** (данные живут в IndexedDB-слое приложения, §5);
  - остальное — сеть с фолбэком на кэш.
- Обновление SW: `skipWaiting` по `message`/`controllerchange` + баннер «Доступно обновление —
  перезагрузить» (простой `confirm`/кнопка в настройках; без сложных сценариев).
- Важно: SW не должен ломать Telegram Mini App (там он тоже зарегистрируется — это ок, но
  навигационный кэш обязан отдавать свежий `index.html` при сети).

### 4.3 Standalone-режим (нет `Telegram.WebApp`)
- `web/src/tma.js`: `initTelegram()` при отсутствии `globalThis.Telegram?.WebApp` не бросает, а
  возвращает режим `standalone`: `themeParams` не читаем (тема — из `prefers-color-scheme` /
  сохранённой в `localStorage`), `viewport.expand/ready` — no-op, `HapticFeedback` — no-op.
- `web/src/api.js`: выбор заголовка авторизации:
  - есть `initData` (Telegram) → `x-telegram-init-data` (как сейчас);
  - есть device-токен (PWA) → `Authorization: Bearer <token>`;
  - нет ни того, ни другого → сигнал «нужен вход» (экран входа, §6), без бесконечных 401.
- Кнопка «Назад» в standalone: экранная (в шапке экранов) или через `history.pushState` +
  `popstate`; в Telegram — существующее поведение (`BackButton`, если используется) не ломать.
- Тема/фон: в standalone `background_color`/`theme_color` и класс темы выставляются по
  `prefers-color-scheme` (тёмная по умолчанию, как в Mini App).

### 4.4 Тесты клиента (обязательные)
- `npm test`: манифест содержит обязательные поля и размеры иконок; `index.html` содержит
  manifest/apple-touch-icon/мета-теги; SW содержит precache-массив и не кэширует `/api/v1/`;
  выбор заголовка (initData vs Bearer) в `api.js`; `initTelegram()` без SDK не падает.
- `npm run test:e2e` (Playwright): страница без `Telegram.WebApp` открывается, показывает экран
  входа (или задачи — при подставленном токене), не падает с ошибкой; SW регистрируется;
  манифест отдаётся `200` с `application/manifest+json`.

---

## 5. Офлайн: кэш данных, идемпотентность, очередь

### 5.1 IndexedDB-хранилище (`web/src/offline/`)
- БД `planir-pwa` (v1):
  - `tasks` — keyPath `id`, значение = объект задачи с сервера + служебные `_pending: bool`,
    `_base_updated_at: string|null`, `_op_seq: number|null`;
  - `categories` — keyPath `id` (или ключ `'all'` + массив);
  - `profile` — ключ `'me'`, значение = ответ `/api/v1/me`;
  - `outbox` — autoIncrement `seq`: `{ seq, op: 'create'|'update'|'status'|'delete', task_id, payload, base_updated_at, created_at }`;
  - `meta` — `last_sync_at`, `schema_version`.
- Обёртка: `open()`, `readAll()`, `put/delete`, `enqueue(op)`, `outboxList()`, `outboxRemove(seq)`.
  Работает и в Safari private mode (при ошибке IndexedDB — деградация: без офлайна, с предупреждением).

### 5.2 Сервер: идемпотентное создание и версия задачи
- `POST /api/v1/tasks` принимает необязательный `id` (UUID v4). Если задача с этим `id` уже есть
  и принадлежит тому же пользователю → вернуть её `200 OK` (идемпотентный повтор), не создавать
  дубль и не менять `created_at`. Если `id` занят чужим пользователем → `409 Conflict`.
  Невалидный UUID → `422`.
- `PATCH /api/v1/tasks/{id}`, `PATCH /api/v1/tasks/{id}/status`, `DELETE /api/v1/tasks/{id}`:
  - принимают заголовок `If-Unmodified-Since: <ISO-8601 updated_at>` (или поле `base_updated_at` в
    теле); если он передан и `task.updated_at > base_updated_at` → `409 Conflict` с телом
    `{"error":{"code":"conflict","message":"задача изменена","task":{…текущая задача…}}}`;
  - если не передан — поведение как сейчас (обратная совместимость).
- `GET /api/v1/tasks` в ответе отдаёт `updated_at` у каждой задачи (проверить, что уже есть; если
  нет — добавить в сериализацию `Task`).
- `DELETE` при уже удалённой задаче → `404` (как сейчас) — клиент воспринимает как «удалено».

### 5.3 Чтение и кэширование на клиенте
- Слой данных (`api.js` / новый `offline/store.js`):
  - `loadTasks()`: сразу отдать кэш (если есть) → затем сеть; при успехе обновить кэш, при
    ошибке сети оставить кэш и вернуть признак `offline: true`;
  - `loadCategories()`, `loadProfile()` — аналогично;
  - при `401` — очистить токен/кэш и показать экран входа;
  - при `403` (нет согласия) — существующее поведение (согласие даётся в Telegram/Mini App).
- Экраны (список, матрица, календарь, настройки) рисуют данные из слоя, не напрямую из `fetch`.
  Данные после успешного сетевого запроса перезаписывают кэш целиком по `id` (merge, а не
  слепое `clear`: локальные `_pending` задачи сохраняются).

### 5.4 Мутации офлайн → outbox
- Действия, поддерживаемые офлайн: создать задачу; изменить поля (PATCH); сменить статус
  (PATCH `/status`); удалить. Всё остальное (голос, аудио, вложения, обратная связь, календарь,
  настройки профиля) требует сети — кнопка/действие показывают «Нужна сеть».
- Создание офлайн: `id = crypto.randomUUID()`, задача сразу кладётся в `tasks` с `_pending=true`,
  в `outbox` — `op:'create'` с полным телом и `id`.
- Изменение/статус офлайн: локально обновить задачу (+ `_pending=true`, `_base_updated_at` =
  последний известный `updated_at`), в `outbox` — операция с `base_updated_at`.
- Удаление офлайн: убрать из `tasks`, в `outbox` — `op:'delete'`.
- Онлайн-режим: те же действия можно выполнять сразу (оптимистично + запись в outbox на случай
  обрыва; если запрос упал по сети — операция остаётся в outbox; если 4xx/5xx, кроме сетевых —
  см. §5.5).

### 5.5 Синхронизация (outbox runner)
- Триггеры: событие `online`; старт приложения; после любого действия при наличии сети;
  таймер каждые 15 с, пока outbox не пуст.
- Строгий FIFO: берём первую операцию, отправляем, ждём результат, потом следующую.
- Успех (`2xx`): удалить операцию, обновить локальную задачу ответом сервера (`_pending=false`,
  актуальный `updated_at`); для `create` — заменить локальную задачу серверной (тот же `id`).
- `409 Conflict`: операция помечается конфликтной (`conflicts` в meta) и **не повторяется**;
  показать уведомление «Задача изменена на другом устройстве: <title>» с кнопками «Оставить моё»
  (переОтправить с новым `base_updated_at` = серверный `updated_at` и заново) / «Принять серверное»
  (удалить операцию, взять задачу с сервера).
- `404` на update/status/delete: операция удаляется, задача убирается из кэша, показать «Задача
  удалена на сервере».
- `422` (валидация): операция удаляется, показать `error.message`, локальную задачу вернуть к
  серверному состоянию (перезапросить).
- Сетевые ошибки/таймауты/5xx: операция остаётся, повтор с экспоненциальной паузой (2, 5, 15, 30 с,
  далее 60 с), не более чем раз в 15 с.
- Индикатор состояния: `offline` (нет `navigator.onLine`) / `syncing` (outbox не пуст) /
  `synced`; показывается бейджем в шапке или рядом с доком (компактно, не перекрывает кнопки).

### 5.6 Тесты офлайна (обязательные)
- Unit (`node --test`): outbox FIFO, обработка 409/404/422 (моки fetch), идемпотентный create,
  merge кэша с `_pending` задачами.
- Rust-тесты: `POST /api/v1/tasks` с `id` (повтор → 200 без дубля; чужой id → 409; невалидный → 422),
  `If-Unmodified-Since` → 409 с `task`, отсутствие заголовка — как раньше.
- E2E (Playwright): сценарий «загрузились онлайн → перевели в офлайн (`context.setOffline(true)`)
  → создали задачу → переключили онлайн → задача ушла на сервер (мок) и бейдж исчез».

---

## 6. UI: экран входа и устройства

### 6.1 Экран входа (`web/src/screens/login/index.js`)
- Показывается, когда нет ни `initData`, ни валидного device-токена.
- Содержимое:
  - заголовок «Планир», подзаголовок «Вход по коду из Telegram»;
  - крупный 6-значный код (`482 913`), подпись «Введите этот код боту или нажмите «Войти» в
    сообщении бота»;
  - кнопка «Открыть бота в Telegram» → `window.open(deep_link, '_blank')` (в standalone откроется
    приложение Telegram);
  - статус-строка: «Ожидаем подтверждение…» (spin), при `rejected` — «Вход отменён. Попробовать
    снова», при `expired` — «Код устарел. Получить новый»;
  - кнопка «Получить новый код» (перезапрос `start`, новый `request_id`);
  - ссылка «Открыть в Telegram» (если хочется остаться в Mini App) — по желанию.
- Опрос `status` каждые `poll_interval` (2–3 с) через `setTimeout` (не `setInterval` — без
  наложения), стоп по `approved`/`rejected`/`expired`/10 мин. При успехе — сохранить токен,
  перейти на список задач.
- Сохранение токена: `localStorage['planir.device_token']` (+ `device_id` — если пригодится).
  Не логировать.
- Тесты: `npm test` — рендер состояний (pending/approved/rejected/expired), запросы `start`/`status`
  с моками; E2E — экран входа показывается без SDK.

### 6.2 Экран «Устройства» (`web/src/screens/settings/` — секция)
- Пункт «Устройства» в настройках: список активных устройств (название, «последний вход: …»),
  отметка «это устройство», кнопка «Выйти» у текущего (вызывает `logout`, чистит токен и кэш),
  у остальных — «Отозвать» (`DELETE /api/v1/auth/pwa/devices/{id}` с подтверждением).
- В Telegram Mini App (initData) секция показывается только если есть device-сессии; иначе
  скрыта/подсказка «Устройства появляются после входа из приложения».
- При `401` в любом запросе: очистить токен + IndexedDB-кэш задач, перейти на экран входа,
  показать «Сессия завершена, войдите снова».
- Тесты: рендер списка, вызовы logout/delete, обработка 401 → экран входа.

---

## 7. Безопасность и приватность

- Токен и код: только в заголовке/теле ответа `status`; не в URL (кроме `request_id` в deep-link —
  он не секретен), не в логах, не в аналитике.
- `token_hash = sha256(token)` в БД; сырой токен не хранится.
- `pwa_login_requests.code` — 6 цифр, TTL 10 минут, одноразовый; перебор ограничен rate-limit'ом
  на `start` (10/ч/IP) и опросом `status` (1000/ч/IP). При желании — блокировать `status`-опрос
  после 5 неудачных попыток кода (не обязательно).
- `tg_user_id` не попадает в логи/ответы, кроме внутренних нужд.
- CSP уже запрещает инлайн-скрипты; `worker-src 'self'` и `manifest-src 'self'` добавляются.
- Отзыв токена действует немедленно (запрос → 401).
- **Антифишинг подтверждения:** в сообщении бота — явное предупреждение «Если вы не открывали
  приложение и не запускали вход — нажмите «Отмена» и никому не сообщайте код» + IP создателя
  запроса (`created_ip`, см. §3.5).
- **IP клиента** для `created_ip` и `last_ip`: брать remote-адрес соединения; `X-Forwarded-For`
  принимать только если соединение пришло от доверенного локального прокси (Caddy на том же хосте),
  иначе клиент мог бы подставить любой IP.
- **Fallback «код текстом»:** не более 5 неудачных попыток на пользователя в час (§3.5), чтобы
  код нельзя было перебрать сообщениями боту.
- **Уведомление о новом устройстве:** при привязке `pwa_devices` бот шлёт в личку сообщение с
  устройством, временем, IP и кнопкой «Отозвать» (§3.5).

---

## 8. Разбиение на карты (ветка 0.6.0, 3 роли: исполнитель → ревьюер → приёмщик)

Все карты — `workspace_kind=worktree`, ветка базы `origin/main`, ветки `planner/<id>-…`,
цепочка строго последовательная; после `Релиз 0.5.0`.

| Карта | Что делает | Основные файлы |
| --- | --- | --- |
| **0.6.0-1** · Бэкенд: PWA-вход по коду из бота + Bearer | Миграция `pwa_login_requests`/`pwa_devices`; `POST /api/v1/auth/pwa/start`, `GET /api/v1/auth/pwa/status`, `POST /api/v1/auth/pwa/logout`, `GET/DELETE /api/v1/auth/pwa/devices`; Bearer в `AuthUser`; бот: `start pwa_<id>`, callback `pwa:ok/no`, текстовый код; rate-limit; тесты | `migrations/…pwa_devices.sql`, `src/auth/*`, `src/http/routes/auth_pwa.rs` (новый), `src/bot/handlers/start.rs`, `callbacks.rs`, `tests/` |
| **0.6.0-2** · PWA-оболочка: манифест, иконки, SW, standalone | `web/public/manifest.webmanifest` + иконки; `index.html` мета; SW с precache и стратегиями; CSP `worker-src`/`manifest-src`; `tma.js`/`api.js` — standalone-режим и выбор заголовка; тесты + e2e | `web/public/*`, `web/index.html`, `web/src/sw.js` (или `web/sw.js`), `web/vite.config.js`, `web/src/tma.js`, `web/src/api.js`, `src/http/static_files.rs`, `web/test/*`, `web/e2e/smoke.mjs` |
| **0.6.0-3** · Офлайн-хранилище и идемпотентное API | IndexedDB-слой (`tasks/categories/profile/meta`); сервер: необязательный `id` в `POST /tasks`, `If-Unmodified-Since`/`base_updated_at` → 409 на PATCH/status/DELETE, `updated_at` в выдаче; read-through кэш в слое данных и экранах; тесты | `web/src/offline/store.js` (новый), `web/src/api.js`, `web/src/screens/*`, `src/http/routes/tasks.rs`, `src/tasks/*`, тесты |
| **0.6.0-4** · Очередь действий и синхронизация (outbox) | `outbox` в IndexedDB; постановка create/update/status/delete офлайн и при обрыве сети; FIFO-раннер с повторами; обработка 409/404/422; бейдж «Офлайн/Синхронизация/Сохранено»; e2e офлайн-сценарий | `web/src/offline/outbox.js` (новый), `web/src/offline/sync.js`, экраны/док, `web/test/*`, `web/e2e/smoke.mjs` |
| **0.6.0-5** · UI входа и устройств | Экран `login` (код, deep-link, опрос, повтор); выбор Bearer/initData в `api.js`/`tma.js`; секция «Устройства» в настройках, logout/отзыв; обработка 401 → очистка и вход; тесты + e2e | `web/src/screens/login/index.js` (новый), `web/src/screens/settings/index.js`, `web/src/api.js`, `web/src/tma.js`, тесты |
| **Релиз 0.6.0** | Версия в `Cargo.toml`/`Cargo.lock`, release-notes, тег `v0.6.0`, проверка артефактов, зелёный CI | `Cargo.toml`, `release-notes.md`, `docs/tasks/*` |

Порядок жёсткий: `0.6.0-1 → 0.6.0-2 → 0.6.0-3 → 0.6.0-4 → 0.6.0-5 → Релиз 0.6.0`.
Каждая карта разработки имеет пару «ревью» (`reviewer-mac`) и «приёмка» (`acceptor`), которые
закрываются только после зелёных гейтов; общая сборка/CI — на координаторе.

---

## 9. Общие гейты (обязательны для каждой карты 0.6.0-*)

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cd web && npm ci && npm test && npm run build && npm run test:e2e
```

- Миграции: `--migrate` на чистой БД и на копии прод-схемы — проходят идемпотентно.
- Новые тесты — в тех же картах, без «потом».
- Отчёт по карте — `docs/tasks/0.6.0-<N>.md` (что сделано, чем проверено с числами, что осталось).
- Не ломать существующий Mini App-режим (initData): регрессионные тесты `api.js`/`tma.js` и
  `web/test/*` остаются зелёными.
- Секреты и `tg_user_id` в логи не попадают.
