# Планир 0.5.0 — волна «Обратная связь»: Mini App, API/S3, уведомление владельцу

## v0.5.1 (2026-12-17)

### Исправления
- **Обратная связь («Мои заявки»):** `getMyFeedback` и `postFeedback` в `web/src/api.js` теперь разворачивают серверный конверт `{ data: ... }`, чтобы отправленные заявки корректно отображались в списке «Мои заявки» и получали короткий ID после отправки.

0.5.0 — первая волна фичи «Обратная связь» (ТЗ `docs/ops/feedback-tz.md`, карты 0.5.0-1…0.5.0-4, все смержены в `main`): пользователь пишет заявку прямо в Mini App — форма с автоконтекстом и скриншотом, экран «Мои заявки», API/S3 (заявки и скриншоты), уведомление владельцу в Telegram с кнопками «Взять / Отклонить / Уточнить».

## Что вошло

**0.5.0-1 · Бэкенд: таблица feedback, API заявок и скриншотов**
- Миграция `migrations/20261215000000_feedback.sql`: таблица `feedback`, индексы, каскад.
- Модуль `src/feedback/` (model/repo/dto/notify): валидация длин, MIME по сигнатуре, загрузка скриншота в S3 `feedback/<id>/<uuid>.<ext>`.
- Маршруты `src/http/routes/feedback.rs`: `POST /api/v1/feedback` (multipart ≤ 6 МБ, rate-limit 10/сутки, согласие, 201); `GET /api/v1/me/feedback` (пагинация, новые сверху); `GET /api/v1/me/feedback/{id}/screenshot` (только своя заявка, иначе 404).
- Админ-маршруты: `GET /api/v1/admin/feedback`, `PATCH /api/v1/admin/feedback/{id}` (переходы по §1 с 409 на неверный переход, аудит `admin.feedback.update`).
- Каскад S3-скриншотов при удалении аккаунта (`src/privacy/mod.rs`).

**0.5.0-2 · Mini App: экран «Обратная связь»**
- Экран `web/src/screens/feedback/` (logic/views/index): форма §2.2 — тип (bug/ux/feature), «Где» с автоконтекстом (текущий экран + «Изменить»), заголовок (3–120), описание (20–2000), важность (daily/sometimes/minor), скриншот (canvas-сжатие до 1600 px, JPEG 0.8, превью), отправка с состояниями.
- Автоконтекст по §4: `buildContext` (app_version 0.5.0, screen/route, platform, theme, viewport, последние 5 действий, ≤3 ошибок API), `serializeContext` с честным отказом при превышении 4 КБ.
- API `web/src/api.js`: `postFeedback`, `getMyFeedback`, `getMyFeedbackScreenshot` (blob, initData), `recentErrors`.
- Входы: пункт «Обратная связь» в menu-sheet, кнопка в «Настройки».
- 26 тестов в `web/test/feedback.test.js` (349 всего).

**0.5.0-3 · Mini App: экран «Мои заявки»**
- Список с бейджами типа/статуса (цвета по §3), дата dd.mm, бейдж статуса (`new`/`triaged`/`planned` — акцент, `done` — зелёный, `rejected` — приглушённый).
- Раскрытие строки: описание и миниатюра скриншота (`getMyFeedbackScreenshot` с initData-заголовком, blob → URL).
- «Мои заявки» открывается с экрана подтверждения и из экрана «Обратная связь».

**0.5.0-4 · Бот: уведомление владельцу и кнопки «Взять / Отклонить / Уточнить»**
- `src/feedback/notify.rs`: формат сообщения (HTML, экранирование), inline-кнопки `fb:take:<short8>` / `fb:reject:<short8>` / `fb:ask:<short8>`, отправка в `FEEDBACK_NOTIFY_CHAT_ID`, `tg_message_id` сохраняется. Ошибка Telegram не валит создание заявки.
- Обработчики кнопок (`src/bot/handlers/callbacks.rs` + `mod.rs`): «Взять» → `new → triaged` (идемпотентно, toast «Уже взято»), «Отклонить» → `rejected`, «Уточнить» → `admin_note = "нужно уточнение"` + ответ-уточнение; аудит `admin.feedback.update` для всех трёх; только владелец.
- `tests/feedback_bot.rs` — 12 тестов, HTTP-подмена Telegram (`httpmock`).

**Инварианты:** секреты (токены/S3/пароли) не логируются и не попадают в отчёты; `tg_user_id` не попадает ни в карточку Kanban, ни в логи; SQL — только bind-параметры.

## Проверка

- `cargo fmt --check` — exit 0
- `cargo clippy --all-targets -- -D warnings` — exit 0 (warning: proc-macro-error2 future-incompat, без ошибок)
- `cargo test --workspace` — 593 passed, 0 failed, 0 ignored
- `npm test` — 349/349
- `npm run build` — exit 0 (dist/index.html 1.40 kB, index.css 28.91 kB, index.js 163.86 kB)
- `cargo deny check` — advisories/bans/licenses/sources ok

## Раскатка / откат

Образ публикуется по тегу в `ghcr.io/sa100h/planir` (`release.yml`), прод обновляется `podman auto-update`.
Откат — тег `v0.4.10`.
