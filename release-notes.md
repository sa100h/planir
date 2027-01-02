# Планир 0.8.0 — безопасность ввода, повторяющиеся задачи и календарь с занятостью

## v0.8.0 (2027-01-01)

### Суть

#### Безопасность ввода (0.8.0-1)
- **Текстовый захват в боте**: новый поток создания задачи через текст (не только голос). Поддержка rate limiting и confirm UI для превью перед сохранением.
- **Защита от промпт-инъекций**: sanitize входных данных перед передачей в LLM (voice и text intake), экранирование служебных маркеров.
- **SQL-инъекции**: все запросы через bind-параметры, проверка в CI (`sqlx` compile-time checks).

#### Повторяющиеся задачи, подзадачи и время начала (0.8.0-2)
- **Повторяющиеся задачи**: recurrence rules (RRULE-like) — создание повторяющихся задач с интервалами (ежедневно, еженедельно, ежемесячно).
- **Подзадачи**: иерархия задач через `subtasks` (store в IndexedDB DB_VERSION 1→2, offline-мутации через outbox с идемпотентными ключами).
- **Время начала**: поле `start_time` для задач — планирование с точным временем старта (не только дедлайн).

#### Календарь: права доступа, занятость и TZID (0.8.0-3)
- **Права календаря**: режимы `read` / `write` / `read_write` — granular access control для CalDAV провайдеров.
- **Заность (busy slots)**: endpoint `calendar_busy_slots` — отображение занятых интервалов в календаре, интеграция с Mini App (интервалы «Занято: …»).
- **chrono-tz**: часовые пояса для CalDAV событий (TZID), поддержка timezone-aware расчётов.
- **`<C:expand>`**: поддержка CalDAV expand-команды для интервальных запросов (с fallback на local filtering при 400/403/501).
- **Тесты**: CalDAV через axum mock-сервер (httpmock не поддерживает PROPFIND/REPORT), проверка обрезки busy slots до MAX_BUSY_SLOTS=2000, fallback expand при ошибках.

#### Mini App / PWA (0.8.0-4)
- **UI-kit**: компоненты для повторения, чек-листа (подзадачи), выбора времени начала и прав календаря.
- **Интеграция**: повтор, чек-лист, время начала и занятость в Mini App (e2e `web/e2e/ui0.8.0.mjs` — unconditional asserts для календаря, интервал «09:00–18:00», блоки «Занято: …», radio `[data-role="access-read"]`).
- **Write→read confirm**: подтверждение смены режима доступа (write→read требует user confirmation).
- **Офлайн-синхронизация**: IndexedDB store subtasks, outbox для мутаций, DB_VERSION=2.

### Тесты
- Rust: `cargo test --workspace` → 725 passed / 0 failed
- Web: `npm test` → 705 pass / 0 fail
- E2E: `npm run test:e2e` → 42/42, `web/e2e/ui0.8.0.mjs`
- UI-kit: `npm run test:kit` → 6/6
- Privacy guard: OK (718 файлов)
- CI main: GREEN (commits fa4d49e, c57eb32)

### Раскатка
Образ публикуется по тегу `v0.8.0` в GHCR (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.7.19`.

---

# Планир 0.7.19 — анимация обновления списка (свайп-кружок и вращение кнопки «Обновить»)

## v0.7.19 (2026-12-31)

### Суть
- **Анимация обновления данных в списке задач**: при нажатии на кнопку «Обновить» в шапке стрелки иконки вращаются (`.icon-refresh-btn.spinning svg`, `ptr-spin 0.8s linear infinite`), пока идёт загрузка.
- **Кружок прогресс-бара при свайп-обновлении**: при перетаскивании списка вниз сверху появляется кружок `.ptr-circle` (32×32) с прогресс-полосой `.ptr-progress`, во время обновления он непрерывно вращается (`ptr-spin`).
- Индикатор свайпа живёт на родителе контейнера списка и переживает перерендер `render()`/`mount()` (ревью `t_45a8e0d6`); фазы `.ptr-dragging`/`.ptr-refreshing` дублируются на индикаторе, поэтому вращение работает и при перетаскивании, и во время обновления (ревью `t_667515db`).
- Индикатор не дублируется и убирается после ответа сети; при ошибке — через 2 с.
- **Тесты**: unit `web/test/pull-to-refresh.test.js` (+4), e2e `web/e2e/ui0.7.19.mjs` (55 семплов `.ptr-refreshing` с видимым кружком и `ptr-spin`, проверка фазы `.ptr-dragging`).

Rust/API не менялись. Тесты: npm test 680/680, build OK, e2e 42/42 + ui0.7.16 + ui0.7.17 + ui0.7.19, kit 6/6, privacy-guard OK.

### Раскатка
Образ публикуется по тегу `v0.7.19` в GHCR (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.7.18`.

---

# Планир 0.7.18 — по заявке #915e6e9c: Дублирование информации

## v0.7.18 (2026-12-30)

### Суть
- **По заявке #915e6e9c: Дублирование информации** (тип ux, экран create) — голосовая задача, созданная в Mini App (плане), больше не дублируется превью-сообщением в Telegram.
- Добавлена колонка `voice_uploads.source` (`'bot'` | `'mini_app'`) — источник записи голоса сохраняется при загрузке.
- `src/voice/intake.rs` и `src/voice/confirm/job.rs`: обработчик голоса учитывает `source` — превью-сообщение в Telegram отправляется только если задача создана через бота (`source = 'bot'`), при создании из Mini App (`source = 'mini_app'`) дублирование подавляется.
- Миграция `20261230000000_voice_uploads_source.sql` добавляет колонку с дефолтом `'bot'` для существующих записей.
- `src/http/routes/voice.rs`: endpoint загрузки голоса принимает поле `source` от клиента.
- `web/src/screens/voice/flow.js`: клиент Mini App передаёт `source='mini_app'` при загрузке.
- **Регрессионные тесты**: `tests/voice_e2e.rs` — `mini_app_upload_never_sends_telegram_preview`, `bot_upload_still_sends_telegram_preview`; `tests/tasks_api.rs` — `plain_task_creation_is_unaffected`.
- Все проверки зелёные: cargo test 285 unit + voice_e2e 12/12 + tasks_api 48/48 passed, cargo fmt/clippy OK.

### Раскатка
Образ публикуется по тегу `v0.7.18` в GHCR (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.7.17`.

---

# Планир 0.7.17 — фикс «призрачных» задач при обновлении списка

## v0.7.17 (2026-12-30)

### Суть
- **Исправлены «призрачные» задачи при обновлении списка** (`web/src/screens/backlog/flow.js`): офлайн-кэш больше не подменяет показанный список при обновлении/свайпе/смене фильтра — кэш подставляется только при пустом списке (холодный старт). Раньше при обновлении список мелькал кэшем, «призрачные» задачи появлялись и потом пропадали.
- **Локальные мутации обновляют IndexedDB-store** (`put`/`delete`) — при следующем холодном старте кэш содержит актуальный список.
- **Свежий reset-ответ заменяет кэш задач**: удалённые/закрытые извне задачи больше не всплывают из кэша.
- **Регрессионные тесты**: `web/e2e/ui0.7.17.mjs` и модульные тесты офлайн-кэша (`web/test/`).

Rust/API не менялись. Тесты: npm test 675/675, build OK, e2e 42/42 + ui0.7.16 + ui0.7.17, kit 6/6.

### Раскатка
Образ публикуется по тегу `v0.7.17` в GHCR (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.7.16`.

---

# Планир 0.7.16 — кнопка «Обновить» и свайп-обновление в PWA

## v0.7.16 (2026-12-30)

### Суть
- **Кнопка «Обновить» в шапке списка** (`web/src/screens/backlog/index.js`): иконка «две стрелки по кругу» (`refresh` в `web/src/components/icons.js`), фон accent, 38×38 (`.icon-refresh-btn` в `web/src/styles.css`), рядом с поиском. Тап запускает обновление списка.
- **Свайп-обновление в PWA починено на тач-экранах**: раньше жест прерывался `pointercancel` из-за `touch-action: pan-y`, а проверка «список прокручен наверх» шла по неверному контейнеру. Теперь используются touch-события с `passive: false` и `preventDefault()`, порог «наверху» считается по `documentScrollTop` (`web/src/components/pull-to-refresh.js`, `web/src/components/swipe-refresh-detect.js`). E2E-сценарий — `web/e2e/ui0.7.16.mjs`.

### Раскатка
Образ публикуется по тегу `v0.7.16` в GHCR (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.7.15`.

---

# Планир 0.7.15 — поиск по тегу в выпадающем меню

## v0.7.15 (2026-12-30)

### Суть
Поиск по тегу в выпадающем меню тегов на экранах «Создать»/«Редактировать» и в ките (`web/src/components/tags-dropdown.js`):
- **Поле поиска по тегу** в шапке выпадающего меню: фильтрация списка по подстроке без учёта регистра.
- **«Теги не найдены»**: при несовпадении запроса ни с одним тегом показывается заглушка вместо пустого списка.
- **Сброс фильтра при закрытии**: при закрытии меню фильтр поиска очищается — повторное открытие показывает полный список.
- **Сохранение выбранных**: фильтр не влияет на выбранные теги — выбранное остаётся выбранным при фильтрации и очистке запроса.
- **Кит**: обновлён в `web/e2e/kit.mjs`; регрессионные тесты — `web/test/tags-dropdown.test.js`.

### Раскатка
Образ публикуется по тегу `v0.7.15` в GHCR (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.7.14`.

---

# Планир 0.7.14 — по заявке #e7517140: «Показать ещё» — 500 при курсоре без срока

## v0.7.14 (2026-12-29)

### Суть
По заявке обратной связи #e7517140: Не работает кнопка «Показать ещё» (bug, экран backlog, iOS, темная тема):
- **Исправлен 500 при пагинации с курсором задачи без срока**: `cursor_key()` декодировал `COALESCE(due_at, 'infinity')` в `chrono::DateTime<Utc>` — Postgres `infinity` (i64::MAX микросекунд) не представим → sqlx decode error → HTTP 500. Триггер: курсор указывает на задачу с `due_at IS NULL` (все задачи пагинации после >limit задач с разрывом срока). Фикс: `due_key` теперь `Option<DateTime<Utc>>` (NULL → None), SQL читает `due_at` как есть без `COALESCE`; предикат курсора для задачи без срока раскрывается явным `CASE WHEN` в обеих ветках SQL (`src/tasks/repo.rs`).
- **Исправлена потеря задач поздних статусов при курсоре без срока**: ревьюер t_511c3a3e — THEN-ветка SQL требовала `rank = $rank` (только тот же статус), но ORDER BY идёт по `rank` первым, поэтому задачи todo/doing/done/canceled после курсора backlog без срока терялись из выдачи. Фикс: THEN-ветка теперь `rank > $rank OR (rank = $rank AND due_at IS NULL AND ...)`; зеркально в обеих SQL (tsquery и основная) (`src/tasks/repo.rs`).
- **Регрессионные тесты**: `pagination_cursor_after_task_without_due` (полный обход + точечные страницы), `pagination_cursor_without_due_with_search` (q-фильтр), `pagination_cursor_without_due_across_statuses` (курсор backlog без срока + задачи поздних статусов) (`tests/tasks_api.rs`).

Баг жил с P2-T2 (коммит 069e287, курсорная пагинация); в 0.7.13 backend не менялся. Тесты не покрывали ветку «курсор без срока» (все создавали задачи со сроком).

Проверено end-to-end: курсор задачи без срока → 200; полный обход 61/61 задач без дублей; q-фильтр, граничные limit, вставка задач между страницами (keyset-семантика). Тесты: tasks_api 47/47, lib 282/282.

### Раскатка
Образ публикуется по тегу `v0.7.14` в GHCR (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.7.13`.

---

# Планир 0.7.13 — по заявке #4214101b: «Перенос на завтра» + свайп-обновление

## v0.7.13 (2026-12-28)

### Суть
По заявке обратной связи #4214101b: Перенос на завтра (bug, экран backlog):
- **Исправлен перенос задачи на завтра**: `rescheduleTomorrow()` отправляла PATCH с полем `dueDate`, которое бэкенд не знает и молча игнорировал — сервер возвращал неизменённую задачу, оптимистичное обновление откатывалось. Теперь отправляется `dueAt` (ISO, локальное завтра 00:00 → UTC) + `dueHasTime=false` (`web/src/screens/backlog/flow.js`); undo-тост и outbox переведены на `dueAt` (`web/src/screens/backlog/index.js`).
- **Свайп-обновление с прогресс-баром** (t_6e79df6b): жест свайп-вниз обновляет данные с круглым индикатором прогресса и обратной связью об успехе/ошибке; компоненты `web/src/components/pull-to-refresh.js` и `swipe-refresh-detect.js`, интеграция в списках backlog и календаря.
- **Регрессионные тесты релиза**: `web/test/regression-0.7.13.test.js` (11 тестов) — перенос реально сохраняется на «сервере» (моке с семантикой бэкенда), переживает перезагрузку, undo; свайп-обновление (порог, прогресс-бар, дубли, ошибки, CSS-переменные тёмной темы); существующие `swipe-undo` и `ui-0.7.11-fix2` переведены на `dueAt`.

Rust/API не менялись. Тесты: npm test 659/659.

### Раскатка
Образ публикуется по тегу `v0.7.13` в GHCR (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.7.12`.

---

# Планир 0.7.12 — доводка 0.7.10: фокус, busy-состояние, сортировка секций

## v0.7.12 (2026-12-28)

### Суть
Пять minor-исправлений по ревью 0.7.10 (карта t_4b6ce053):
- **Возврат фокуса после закрытия листа быстрого создания**: после ×/Escape/тапа по маске/успеха фокус возвращается на кнопку «+»; при «Подробнее…» фокус переходит в поле Title полной формы (`web/src/components/quick-add.js`, `web/src/components/app-shell.js`).
- **Блокировка «Подробнее…» во время отправки**: кнопка «Подробнее…» и кнопка отправки дизейблятся на время запроса, повторный клик исключён.
- **Сортировка внутри секций**: задачи в секциях списка по датам сортируются предсказуемо (`web/src/screens/backlog/logic.js`, `web/src/screens/backlog/index.js`).
- **`prefers-reduced-motion` для новых компонентов**: анимации шторки/листа отключаются при системной настройке «уменьшить движение» (`web/src/styles.css`).
- **Юнит-тесты `quick-add`**: 385 строк тестов — открытие/закрытие листа, фокус, disabled-состояния, «Подробнее…» (`web/test/quick-add.test.js`); тесты сортировки секций (`web/test/date-sections.test.js`); e2e-покрытие доводки (`web/e2e/smoke.mjs`).

Rust/API не менялись. Тесты: npm test 637/637, e2e 42/42, kit 6/6.

### Раскатка
Образ публикуется по тегу `v0.7.12` в GHCR (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.7.11`.

---

# Планир 0.7.11 — свайпы, матрица и календарь

## v0.7.11 (2026-12-28)

### Суть
- **Свайпы списка с undo**: свайп по задаче открывает действия («Перенести на завтра», «Удалить», «Открыть»); удаление и перенос показывают undo-тост («Вернуть») с отменой в течение нескольких секунд; поддержка `prefers-reduced-motion` (`web/src/components/task-swipe.js`, `web/src/components/undo-toast.js`).
- **Матрица Эйзенхауэра**: перенос задачи в квадрант с подсветкой цели (`data-drop-target`) и undo-тостом; перестановка внутри квадранта; клавиатурная альтернатива переносу (`web/src/screens/backlog/matrix-view.js`).
- **Календарь**: переключатель «Месяц/Неделя» и шторка выбора месяца/года (`month-picker-sheet.js`) с быстрым переходом «Сегодня»; исправлена UTC-граница недели (`web/src/screens/backlog/calendar-view.js`).
- Превью новых компонентов в живом ките (`web/kit/kit.js`); `docs/design/DESIGN.md` §10 описывает свайпы, матрицу и календарь.
- Тесты: npm test 607/607, e2e 39/39, kit 6/6. Rust/API не менялись.

### Раскатка
Образ публикуется по тегу `v0.7.11` в GHCR (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.7.10`.

---

# Планир 0.7.10 — секции по датам, быстрое создание, фильтры-чипсы

## v0.7.10 (2026-12-27)

### Суть
- **Секции списка по датам**: задачи в backlog сгруппированы по датам («Просрочено», «Сегодня», «Завтра», «На этой неделе», «Позже», «Без даты») со сворачиваемыми заголовками и счётчиками; группировка — `groupTasksByDate` в `web/src/screens/backlog/logic.js`.
- **Быстрое создание**: лист по кнопке «+» в нижнем доке — заголовок и срок одной кнопкой (`web/src/components/quick-add.js`, варианты «Сегодня/Завтра/Без даты»); «Подробнее…» отдаёт черновик в полную форму создания.
- **Фильтры-чипсы**: «Просрочено»/«Сегодня»/«Без даты» (`web/src/components/filters.js`), фильтр по тегу, сортировка; выбранные фильтры и вид сохраняются между сессиями.
- Превью новых компонентов в живом ките (`web/kit/kit.js`).
- Тесты: npm test 545/545, e2e 26/26, kit 6/6. Rust/API не менялись.

### Раскатка
Образ публикуется по тегу `v0.7.10` в GHCR (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.7.9`.

---

# Планир 0.7.9 — теги в выпадающем меню и защита от зума

## v0.7.9 (2026-12-27)

### Суть
- Теги в формах «Создать»/«Редактировать» — выпадающее меню с чекбоксами и счётчиком (`web/src/components/tags-dropdown.js`); ручной ввод тегов сохраняется, `aria-expanded`, тап вне меню закрывает его.
- Запрет pinch-zoom и горизонтального увода (`web/src/styles.css`, `lockMobileViewportGestures` в `web/src/tma.js`); поля 16px против автозума iOS.
- Выровнены чекбоксы осей.
- Превью в живом ките (`web/kit/kit.js`) и описание в `docs/design/DESIGN.md` обновлены.
- Тесты 537/537, e2e 24/24, kit 6/6.

### Раскатка
Образ публикуется по тегу `v0.7.9` в GHCR (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.7.8`.

---

# Планир 0.7.8 — фикс приоритета/сроков в голосовом create (заявка #4f2d1d22)

## v0.7.8 (2026-12-27)

### По заявке #4f2d1d22: Неправильный приоритет
- **Системный промпт голосового экстрактора** (`src/voice/extract/llm.rs`) стал динамическим: текущее время/таймзона в промпте, явная семантика «0 = срочно … 3 = низкий», оси приоритетов (подписи квадрантов) в контексте вместо захардкоженной «3 = срочно».
- **Приоритет и сроки**: голосовой create корректно извлекает приоритет (по оси срочности) и deadline (сегодня/завтра/неделя + HH:MM), включая подтверждение в `src/voice/confirm/` (`apply.rs`, `mod.rs`).
- Версия: 0.7.7 → 0.7.8 (Cargo.toml/Cargo.lock).

### Раскатка
Образ публикуется по тегу `v0.7.8` в `ghcr.io/sa100h/planir` (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.7.7`.

---

# Планир 0.7.7 — приоритеты = пользовательские оси

## v0.7.7 (2026-12-27)

### Суть
- Приоритет теперь производный от значений двух пользовательских осей (позиции 0 и 1 категорий): `priority = f(axis0, axis1)` (A+B → 0, ¬A+B → 1, A+¬B → 2, ¬A+¬B → 3). Сервер вычисляет приоритет по значениям осей (`priority_from_axis_values` / `axis_values_from_priority` в `src/tasks/domain.rs`, `axis_priority` в `src/tasks/repo.rs`); `priority` 0..3 остаётся хранимым полем, но вычисляется сервером.
- P0–P3 убраны из UI: фильтры, карточка, меню, drag, формы, матрица и настройки используют оси приоритетов (заголовки квадрантов = подписи осей).
- Синхронизация при PATCH `priority`: приоритет перезаписывается производным значением, если оси не заданы (и наоборот).
- Терминология: «Теги» / «Приоритеты» / «Ось 1–2» в настройках и формах.
- Frontend: `loadUserPriorities`/`saveUserPriorities`/`priorityFromAxes` в `web/src/lib/user-priorities.js`; карточка/меню/формы используют оси.

### Тесты и e2e
- `web/test/`: axis-priority, user-priorities, matrix-quadrants, matrix-view, ui-axes, viewport, settings, task-edit, create-logic, priorities-fix — все зелёные (npm test 0 failed).
- `npm run test:e2e` — 24/24; `npm run test:kit` — 6/6; `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --workspace` — clean.

### Раскатка
Образ публикуется по тегу `v0.7.7` в `ghcr.io/sa100h/planir` (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.7.6`.

---

# Планир 0.7.6 — версия Mini App в образе (фикс __APP_VERSION__ = 0.0.0)

## v0.7.6 (2026-12-26)

### Исправление
- **Dockerfile, стадия `web-builder`:** добавлен `COPY Cargo.toml ./Cargo.toml` — без него `web/vite.config.js` не находил `../Cargo.toml` и подставлял фолбэк `0.0.0` в `__APP_VERSION__`; заявки обратной связи из образа уходили с `app_version: 0.0.0` вместо версии релиза. После сборки стадия проверяет, что версия из `Cargo.toml` есть в `web/dist/assets/*.js`, и падает, если это не так.
- Версия: 0.7.5 → 0.7.6 (Cargo.toml/Cargo.lock, `release-notes.md`).

### Раскатка
Образ публикуется по тегу `v0.7.6` в `ghcr.io/sa100h/planir` (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.7.5`.

---

# Планир 0.7.5 — живой UI-кит вместо Figma и правки форм Mini App

## v0.7.5 (2026-12-26)

### Живой UI-кит в репозитории (`npm run kit`)
- `web/kit/` + `web/scripts/kit-server.mjs`: доска `/kit` — 13 цветовых токенов из `web/src/styles.css`, образцы типографики, компоненты (кнопки, поля, ошибки, чекбоксы, карточки задач P0–P3/done, нижний док с ☰, шторка «Меню») и 6 живых экранов `390×844` в iframe (список, матрица, создание, редактирование, календарь, настройки) поверх мок-API `/api/v1/*`. Переключатели темы (тёмная/светлая) и плотности применяются к доске и всем экранам.
- Запуск: `cd web && npm ci && npm run kit` → `http://127.0.0.1:5179/kit` (порт `KIT_PORT`). В прод-сборку `web/kit/` не входит.
- `web/e2e/kit.mjs` + `npm run test:kit` — E2E кита (6 проверок), шаг джобы `web` в CI.
- `web/src/tma.js`: `window.plannir` публикуется после `await shell.show('backlog')` — внешний `show(...)` больше не перетирается поздним mount списка.
- `docs/design/DESIGN.md` — контракт дизайна и раздел 8 о живом ките (Figma не обязательна).

### Правки форм Mini App
- `web/src/styles.css`: подписи над полями (`.field` — колонка, `.field-inline` — чекбокс-строка), единые тёмные/светлые инпуты (`color-scheme`, `min-height: 44px`, `focus-visible`), `.edit-screen.sheet-edit` — `z-index: 40` (док не перекрывает кнопки), поле времени в редактировании не уже 132px, `.connection-form` для CalDAV.
- `web/src/screens/settings/profile-section.js`: чекбокс уведомлений в строке `.field-inline`.
- `web/e2e/smoke.mjs`: проверки геометрии полей создания, редактирования (включая «Удалить») и календаря.

### Матрица: названия квадрантов
- Дефолтные подписи в `web/src/screens/backlog/logic.js`: `срочно + важно`, `не срочно + важно`, `срочно, не важно`, `не срочно, не важно`; тесты `matrix-quadrants.test.js`, `priorities-fix.test.js` обновлены.

### Раскатка
Образ публикуется по тегу `v0.7.5` в `ghcr.io/sa100h/planir` (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.7.4`.

---

# Планир 0.7.4 — фикс ввода категорий (заявка #585703bf) + 0.7.3 follow-up

## v0.7.4 (2026-12-23)

### По заявке #585703bf: Невозможно записать категорию
- **Фокус клавиатуры (iOS)**: `web/src/screens/settings/index.js` — `priorityFieldChange` больше не вызывает `render()` на каждый символ; изменения состояния + `prioritiesDirty`-флаг, input не перемонтируется, клавиатура не закрывается; фоновое backend-обновление не перезаписывает незавершённый ввод.
- **Матрица квадрантов**: `resolvePriorities` (localStorage → backend → дефолты) в рендере матрицы и в настройках; слушатель `PRIORITIES_CHANGED_EVENT` вызывает `render()` — квадранты пересчитываются после сохранения категорий.
- Регрессионные тесты `web/test/priorities-fix.test.js` (6 тестов: фокус при multi-keystroke insert/delete, сохранение незавершённого ввода при перезагрузке, стабильность offset/notify, обновление квадрантов после save и по событию) + QA-документ `docs/qa/settings-category-editing.md` (сценарии A–D, iOS 390x844 @3). 515/515 проходят.
- **Включён 0.7.3 follow-up (backend-читающий frontend приоритетов)**: `web/src/components/task-edit.js` (`resolveAxisValues`) + backend-wiring в `web/src/screens/backlog/index.js` (`loadPriorities`, `prioritiesForSheet`, `editDraft`) и `web/src/screens/backlog/logic.js` (initialState) — видно, что edit-sheet и backlog читают приоритеты из backend с legacy-фолбэком. Это осознанное решение координатора: не разделённое на отдельный релиз, поэтому указано здесь явно, а не как часть фикса 0.7.4.
- Известное ограничение: on-device iOS-верификация клавиатуры (сценарии A/C QA-документа) не выполнялась — desktop-тесты проверяют идентичность узлов, не on-screen клавиатуру.

### Раскатка
Образ публикуется по тегу `v0.7.4` в `ghcr.io/sa100h/planir` (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.7.3`.

---

# Планир 0.7.3 — «Свои приоритеты»: пользовательские категории, матрица 4 квадранта, P1 фикс дока

## v0.7.3 (2026-12-22)

### По заявке #17126e11: Свои приоритеты
- **Экран «Свои приоритеты»** (`web/src/screens/settings/priorities-section.js` + `web/src/lib/user-priorities.js`): две пользовательские категории (срочно/важно по умолчанию), правка названий с валидацией (пустые/дубликаты/>40 символов), localStorage, сброс к дефолтам; `web/src/screens/settings/index.js` подключён к секции.
- **Матрица 4 квадранта** (`web/src/screens/backlog/matrix-view.js` + `logic.js`): квадранты фильтруют задачи по значениям пользовательских осей `task.priorities` ({a,b}) с legacy-фолбэком из `task.priority` (срочно→a, важно→b); пустые состояния с CTA («Заполните оси в карточке»/«Задач по выбранной оси нет»); `web/test/matrix-quadrants.test.js` (297 строк), `matrix-view.test.js`.
- **Backend оси приоритетов** (`src/priorities/`, `migrations/20261221000000_user_priorities.sql`): миграция `user_priorities` + `task_priority_values` (backfill из `tasks.priority`), модуль `priorities` (`list_or_seed`), GET `/api/v1/priorities` (см. `src/http/routes/priorities.rs`), `Task.priorities` (`src/tasks/domain.rs` + DTO), PATCH-обработчик сохраняет `priorities`.
- **P1-фикс дока активного вида** (`web/src/components/app-shell.js`): `onSelectView` из не-backlog экрана (settings) синхронизирует вид внутри backlog и вызывает `show('backlog')`.
- **Frontend-склейка backend** (`web/src/api.js` `listPriorities`, `web/src/offline/data.js` `loadPriorities`, `web/src/components/task-edit.js` оси в edit-sheet с legacy-fallback, `web/src/screens/backlog/flow.js` optimistic-patch `priorities`) — экран настроек и матрица остаются localStorage-based в этом релизе (backend-читающий флоу — follow-up).

### Раскатка
Образ публикуется по тегу `v0.7.3` в `ghcr.io/sa100h/planir` (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.7.2`.

---

# Планир 0.7.2 — фикс кнопки «Перезагрузить» + работа свайпа карточек

## v0.7.2 (2026-12-21)

### По заявке #dc9ce16e: Не работает кнопка перезагрузить
- `web/src/tma.js`: `triggerUpdateReload` — после клика перезагрузка через 800 мс независимо от `controllerchange` (iOS WKWebView его не гарантирует); баннер обновления показывается только при реальном обновлении (Chromium — `navigator.serviceWorker.controller`, iOS — воркер был активен при загрузке страницы, `registration.active`), а не при первой установке SW; повторный клик по заблокированной кнопке не перезагружает страницу.
- Тесты: `web/test/pwa-update.test.js` (6 сценариев).

### По заявке #365aa349: Работа свайпа
- `web/src/components/task-item.js` / `task-swipe.js`: порог свайпа 1/3 ширины карточки (SWIPE_COMMIT_RATIO 0.75→0.33, минимум 48px); `swipeState()` (направление, прогресс 0..1, thresholdMet); доступное состояние на элементе (data-swipe-* + item.swipeState()).
- Индикаторы действия при свайпе backlog-карточки: свободный сторона rounded-square индикаторы (слева — 3 линии, синий, меню; справа — стрелка, зелёный, done), единый 46px стиль, без сдвига макета.

### Раскатка
Образ публикуется по тегу `v0.7.2` в `ghcr.io/sa100h/planir` (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.7.1`.

---

# Планир 0.7.1 — декомпозиция волны 0.6.6 + фикс выделения текста при long-press drag

## v0.7.1 (2026-12-20)

### Заявка #89f5439b (0.6.5) — закрытие
- «Обратная связь» → список «Мои заявки»: фикс и регрессионный тест (7534389).

### Волна 0.6.6
- **0.6.6-1** — юнит-тесты `pending-login` и `gen-icons` (merge 0103ffb).
- **0.6.6-2** — разрыв 3 циклов импортов Rust (callback_data→notify→callback_data, api/webhook, pull→config) (merge a31a7f2).
- **0.6.6-3** — декомпозиция `src/bot/handlers/mod.rs` → `feedback.rs`/`pwa_login.rs`/`tasks/mod.rs` (merge 52610bf).
- **0.6.6-4** — декомпозиция 5 крупных функций фронтенда ≤200 строк: createSettingsScreen 199, createCalendarScreen 197, bootstrapPage 154, createSyncRunner 175, createFeedbackScreen 179; + фикс ReferenceError «message» на экране настроек при standalone=true (merge d57fcc1).
- **0.6.6-5** — декомпозиция 7 функций фронтенда >200 строк — НЕ включена в 0.7.1 (не в родителях релиз-карты); остаток P-05 — следующая волна.

### Фикс выделения текста при long-press drag (заявка #b1a0aaf9)
- `web/src/styles.css`: `user-select`/`-webkit-user-select`/`-webkit-touch-callout: none` на `.drag-overlay`/`.drag-zones`/`.drag-zone`/`.drag-zone-label`/`.drag-ghost` + `body.drag-active *`.
- `web/src/components/drag-overlay.js`: `selectstart` preventDefault только во время жеста.
- Локальный A/B APPROVE (computed auto→none, drag/PATCH/Escape идентичны base, 471/471, build, e2e 23/23); iOS-сверка — за reviewer-remote.

### Секьюрити-волна (слита в origin/main до релиза)
- serde/serde_core/serde_derive 1.0.229 → 1.0.230 (merge 2a332b4).
- vite 8.3.4 → 8.4.4 (merge cae3b1a).
- npm audit в CI (шаг web job) + обновлён `deploy/accepted-risk.md` (merge 82f010a).

Релиз включает волны 0.6.5/0.6.6 и фиксы безопасности, все смержены в `main`.

## Раскатка

Образ публикуется по тегу `v0.7.1` в `ghcr.io/sa100h/planir` (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.7.0`.

---

# Планир 0.7.0 — safe-area + исправление шапки приложения за шторкой

## v0.7.0 (2026-12-20)

### По заявке #ab8a367f: Верхняя часть приложения уходит наверх за шторку телефона
- `web/src/styles.css`: `env(safe-area-inset-top)` добавлен в отступы body/.compact/.shell/.gantt-head/.screen-login (и связанные компоненты) — шапка приложения под шторкой iOS.
- Приёмка t_06314e64 — PASS (статический аудит + расчет layout 390x844 @3, 439/439 тестов).
- Live iOS E2E на реальном устройстве — пробел (нет симулятора на хосте); fix чистый CSS.

Релиз содержит единственное изменение по заявке #ab8a367f (06c3453 / 183363e).

## Раскатка

Образ публикуется по тегу `v0.7.0` в `ghcr.io/sa100h/planir` (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.6.3`.

---

# Планир 0.6.3 — iOS safe-area: шапка приложения не уезжает за шторку

## v0.6.3 (2026-12-19)

### По заявке #ab8a367f: Верхняя часть приложения уходит наверх за шторку телефона
- `web/src/styles.css`: `env(safe-area-inset-top)` добавлен в отступы body/.compact/.shell/.gantt-head/.screen-login (и связанные компоненты) — шапка приложения под шторкой iOS.
- Приёмка t_06314e64 — PASS (статический аудит + расчет layout 390x844 @3, 439/439 тестов).
- Live iOS E2E на реальном устройстве — пробел (нет симулятора на хосте); fix чистый CSS.

Релиз содержит единственное изменение по заявке #ab8a367f (06c3453 / 183363e).

## Раскатка

Образ публикуется по тегу `v0.6.3` в `ghcr.io/sa100h/planir` (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.6.2`.

---

# Планир 0.6.2 — кнопка подключения к PWA в настройках, восстановлена PWA-иконка приложения

## v0.6.2 (2026-12-19)

### По заявке #c65e07f4: Нет кнопки подключения к PWA приложению
- Секция «Установка» в настройках (`web/src/screens/settings/index.js`):
  iOS — «Добавить на экран «Домой»» (подсказка Share → Add to Home Screen),
  desktop — «Установить приложение» (через `beforeinstallprompt`-обработчик в `web/src/tma.js`),
  aria-label и подсказка для iOS; 3 файла изменены (+ тесты `web/test/settings.test.js`).

### PWA-иконка приложения восстановлена
- На `main` @ c0be68e восстановлена PWA-иконка приложения (стрелка + красная точка, 0.6.1-3),
  раньше затёртая при merge 0.6.1-4.

Релиз включает 0.6.2-1 (по заявке #c65e07f4) и восстановление иконки — все смержены в `main`.

## Раскатка

Образ публикуется по тегу `v0.6.2` в `ghcr.io/sa100h/planir` (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.6.1`.

---

# Планир 0.6.1 — фикс long-press drag в матрице, мост feedback → Kanban, вход PWA на iOS

## v0.6.1 (2026-12-19)

### Матрица: long-press drag карточки двигает экран — багфикс
- `web/src/components/drag-overlay.js` `beginDrag()`: блокировка скролла (`touch-action: none`, класс `drag-active` на body, `touchmove` → `preventDefault`), восстановление в `cleanup()`.
- `web/src/styles.css`: `-webkit-touch-callout: none; user-select: none` на `.q-item`/`.task-item`; `body.drag-active … { touch-action: none !important }` и `overflow: hidden` для shell/matrix/списков во время drag.
- 2 unit-теста (`drag-overlay.test.js`) + e2e check 6b (бэгон ghost/оверлей, PATCH priority).

### Мост обратной связи: `triaged` → карточка Kanban
- `$HERMES_HOME/scripts/feedback-triage-bridge.py` + cron-задача в профиле `ornith-agent` (каждые 5 мин): заявки со статусом `triaged` из prod API → карточка Kanban (`hermes kanban create --triage --assignee ornith-agent`), заявка переводится в `planned` с нотой `kanban: <card_id>`. Идемпотентность — state-файл; ошибка API не валит cron.

### PWA-иконки
- Перегенерация PNG-иконок из ассета `web/assets/app-icon-cropped.png` (792×792 RGBA, прозрачные скруглённые углы); `gen-icons.mjs` переписан (декодер на inflateSync + un-filter, билинейный ресайз с премультипликацией).

### Вход PWA на iOS: белый экран после перехода в Telegram и потерянный код (resume логина)
- `web/src/lib/pending-login.js` (новое): сохранение ожидающей заявки в localStorage (`{request_id, code, bot_username, deep_link, expires_at, poll_interval}`), `buildDeepLink` — `tg://resolve` в standalone, `https://t.me` иначе.
- `web/src/screens/login/index.js` (переписан): resume сохранённой заявки при открытии/перезагрузке (без нового `start`); опрос по `visibilitychange`/`pageshow`/`focus` при фазе `pending`; глубокая ссылка через `<a>` вместо `window.open`.
- `web/src/tma.js`: `clearPendingLogin()` в `onLogout`; `isStandalone` пробрасывается в экран входа.
- 8 unit-тестов в `web/test/login.test.js` + e2e сценарии (22/22).

Релиз включает карты 0.6.1-1…0.6.1-4 (все смержены в `main`).

## Раскатка

Образ публикуется по тегу `v0.6.1` в `ghcr.io/sa100h/planir` (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.6.0`.

---

# Планир 0.6.0 — PWA-режим: установка на экран Домой, вход по коду из бота, офлайн-режим

## v0.6.0 (2026-12-19)

### PWA-оболочка
- `manifest.webmanifest` (standalone, 4 PNG-иконки 192/512/512 maskable/180 apple-touch-icon), мета в `index.html` (manifest, theme-color, apple-touch-icon, viewport-fit=cover).
- Service worker с precache и стратегиями кэширования; CSP `worker-src`/`manifest-src`.
- `tma.js`/`api.js` — standalone-режим и выбор заголовка (initData vs Bearer).

### Вход по коду из бота + Bearer
- Миграция `20261217000000_pwa_devices.sql`: `pwa_login_requests` (код 6 цифр, статус pending/approved/consumed/rejected/expired, TTL 10 мин) и `pwa_devices` (sha256 токена, TTL 180 дней, sliding).
- Маршруты `src/http/routes/auth_pwa.rs`: `POST /api/v1/auth/pwa/start` (201, rate-limit 10/час по IP), `GET .../status` (опрос), `POST .../logout`, `GET/DELETE .../devices`.
- Бот: `start pwa_<id>` + callback `pwa:ok/no` — показывает код и кнопки «✅ Войти»/«❌ Отмена».
- `AuthUser` принимает Bearer-токен (приоритет над initData); в Mini App работает initData, как раньше.

### Офлайн-режим
- IndexedDB `planir-pwa` (v1): сторами `tasks`, `categories`, `profile`, `outbox`, `meta`; обёртка `createOfflineStore`.
- Идемпотентный API: необязательный `id` в `POST /api/v1/tasks`; `If-Unmodified-Since`/`base_updated_at` → 409 с текущей версией и `updated_at` в выдаче.
- Очередь действий (outbox): FIFO-раннер с триггерами online/старт/после действия/15 с; бейдж «Офлайн · N / Синхронизация… / Всё сохранено»; конфликты 409 → выбор «Оставить моё / Принять серверное».

### UI входа и устройств
- Экран входа в PWA: крупный код `NNN NNN`, deep-link в бота, опрос `status` с возвратом токена, статусы pending/approved/rejected/expired.
- Секция «Устройства» в настройках: список устройств, «Отозвать» у чужого, «Выйти» у текущего.
- Обработка 401: очистка токена и кэша → вход заново.

Релиз включает карты 0.6.0-1…0.6.0-5 (все смержены в `main`).

## Раскатка

Образ публикуется по тегу `v0.6.0` в `ghcr.io/sa100h/planir` (`release.yml`); прод обновляется `podman auto-update`.
Откат — тег `v0.5.1`.

---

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
