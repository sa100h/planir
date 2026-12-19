# ТЗ: Устранение структурных проблем и пробелов покрытия по аудиту code-review-graph

- **Шифр:** `techdolg-graph-1` (целевая волна — после стабилизации `0.6.x`)
- **Базовая версия:** `v0.6.1` (`origin/main @ c0be68e`)
- **Дата:** 19.12.2026
- **Тип:** технический рефакторинг и покрытие тестами (без изменения внешнего поведения)

---

## 1. Цель

Устранить структурные долги, выявленные графовым анализом (`code-review-graph`, полная сборка на `c0be68e`: 297 файлов, 4 913 узлов, 47 426 рёбер):
1. Разорвать 3 перекрёстных цикла импортов в Rust-модулях;
2. Декомпозировать переросшие модули и UI-экраны (`src/bot/handlers/mod.rs` — 1 275 строк кода; 5 функций фронтенда по 325–414 строк);
3. Закрыть пробелы прямого юнит-покрытия для новых утилит волны `0.6.x` (`pending-login.js`, `gen-icons.mjs`);
4. Восстановить работоспособность встроенного MCP `code-review-graph` и привести в порядок грязный корневой каталог репозитория.

---

## 2. Исходное состояние (замеры на `origin/main @ c0be68e`)

| Метрика | Значение на `c0be68e` |
| --- | --- |
| Граф: файлы / узлы / рёбра | 297 / 4 913 / 47 426 |
| Удалённых символов с живыми вызовами (`removed_symbols` vs `v0.6.0`) | 0 |
| Циклов импортов (`import_cycles`) | 3 (все в Rust) |
| Архитектурных предупреждений | 1 (`calendar-task` ↔ `tests-url`, 215 рёбер) |
| Крупных JS-функций (> 300 строк) | 5 (`createCalendarScreen` 414, `createSettingsScreen` 414, `createSyncRunner` 345, `bootstrapPage` 340, `createFeedbackScreen` 325) |
| Файлов Rust > 800 строк логики (без `#[cfg(test)]`) | 1 (`src/bot/handlers/mod.rs`: 1 275 кода + 63 теста = 1 338) |
| Атрибутов `#[allow(dead_code)]` в `src/` | 2 (`src/bot/api.rs:437`, `src/bot/api.rs:445`) |
| Прямые юнит-тесты `web/src/lib/pending-login.js` | 1 вызов `buildDeepLink` в `web/test/login.test.js:618`; `safeStorage` и `clearPendingLogin` без прямых тестов |
| Прямые юнит-тесты `web/scripts/gen-icons.mjs` | 0 (покрыто только запуском сборки и E2E-проверкой отдачи PNG) |

### Реестр проблем

| ID | Приоритет | Проблема | Замеренный факт (`файл:строка` и число) |
| --- | --- | --- | --- |
| **P-01** | P1 | Цикл импортов уведомлений обратной связи и колбэков бота | `src/bot/handlers/callbacks.rs:35` → `mod.rs:43` → `src/feedback/notify.rs:15` → `callbacks.rs` (петля длины 3) |
| **P-02** | P2 | Цикл импортов клиента Bot API и модуля webhook | `src/bot/api.rs:21` (берёт `ALLOWED_UPDATES`, `MAX_CONNECTIONS`) ↔ `src/bot/webhook.rs:221` (реэкспорт `WebhookApi`) |
| **P-03** | P2 | Цикл импортов конфигурации календаря и pull-синхронизации | `src/calendar/sync/config.rs:12` (берёт `SyncError`) ↔ `src/calendar/sync/pull.rs:31` (берёт `params_from_config`) |
| **P-04** | P2 | Монолитный диспетчер команд бота | `src/bot/handlers/mod.rs`: 1 338 строк (1 275 строк продакшн-кода до `#[cfg(test)]` на строке 1276) |
| **P-05** | P2 | Крупные функции фронтенда (> 300 строк) в экранах и ядре | `createCalendarScreen` (414, `web/src/screens/calendar/index.js:44`), `createSettingsScreen` (414, `web/src/screens/settings/index.js:83`), `createSyncRunner` (345, `web/src/offline/sync.js:58`), `bootstrapPage` (340, `web/src/tma.js:422`), `createFeedbackScreen` (325, `web/src/screens/feedback/index.js:47`) |
| **P-06** | P2 | Непокрытые прямыми юнит-тестами ветки `pending-login.js` и парсер `gen-icons.mjs` | `safeStorage`, `clearPendingLogin` (`web/src/lib/pending-login.js:27,121`) — без прямых тестов; `parsePng`, `resizeRGBA`, `flattenOntoBackground` (`web/scripts/gen-icons.mjs`) — 0 юнит-тестов |
| **P-07** | P3 | Сломанный встроенный MCP-сервер `code-review-graph` и устаревший `graph.db` | Вызов MCP возвращает `No module named 'rich.traceback'`; локальный `.code-review-graph/graph.db` от 14.10 |
| **P-08** | P3 | Незакоммиченные остатки в корне `/home/dev/projects/planner` | Ветка `planner/t_66e3e50e-0.6.3-ios-safe-area-top`, 3 изменённых файла + 1 неотслеживаемый отчёт уже закрытой `0.6.3` |

### Что из отчёта графа НЕ является проблемой

1. **Высокая связность `calendar-task` ↔ `tests-url` (215 рёбер):** интеграционные тесты (`tests/tasks_api.rs`, `tests/calendars_api.rs`) обязаны вызывать доменные модули. Это нормальная тестовая связность, а не дефект архитектуры.
2. **`src/voice/extract/llm.rs` (936 строк в отчёте `large-functions`):** из 936 строк только **380 строк — рабочий код**, а 556 строк — встроенный `mod tests` (начинается на строке 381). Дробление не требуется.
3. **`src/calendar/caldav.rs` (855 строк в отчёте):** 717 строк кода + 138 строк тестов (`#[cfg(test)]` на строке 718), логически связный клиент WebDAV/CalDAV. Вне объёма.
4. **185 «мёртвых» символов (`refactor_tool dead_code`) для DTO и обработчиков Axum:** структуры вроде `AuditRow`, `ApiResponse`, `InitDataError`, `LoginRequestRow` используются через `serde`, `sqlx` или динамическую маршрутизацию Axum, которые статический граф вызовов не отслеживает.
5. **50 изолированных узлов YAML/JSON (`.github/workflows/audit.yml` и др.):** конфигурационные ключи GitHub Actions не имеют входящих вызовов по определению.
6. **2 `#[allow(dead_code)]` в `src/bot/api.rs:437,445` (`ApiErrorHints`, `RetryAfterParameters`):** поля десериализуются из JSON ответа Bot API для разбора `retry_after`; оставляются как есть.

---

## 3. Требования

**Инвариант поведения:** ни один пункт рефакторинга (3.1–3.2) не меняет внешний HTTP API, формат БД, текст сообщений бота, DOM-структуру и поведение UI. Любое расхождение в существующих E2E и интеграционных тестах считается дефектом.

### 3.1. Разрыв циклов импортов в Rust (`P-01`, `P-02`, `P-03`)

- **3.1.1 (`P-01`):** Вынести описание/конструктор колбэк-данных или тип действия (`CallbackAction` / форматтер `fb:take:` / `fb:rej:` / `fb:ask:`) либо в отдельный низкоуровневый модуль `src/bot/callback_data.rs`, либо в общий доменный тип, не зависящий от `src/bot/handlers/mod.rs`. `src/feedback/notify.rs` должен импортировать только его, без зависимости на `crate::bot::handlers::*`.
- **3.1.2 (`P-02`):** Вынести константы `ALLOWED_UPDATES` и `MAX_CONNECTIONS` из `src/bot/webhook.rs` в `src/bot/api.rs` (или общий `src/bot/types.rs`). Удалить обратный импорт `crate::bot::webhook` из `src/bot/api.rs:21`.
- **3.1.3 (`P-03`):** Вынести `SyncError` из `src/calendar/sync/pull.rs` в отдельный `src/calendar/sync/error.rs` (или в `src/calendar/sync/mod.rs`). Модули `config.rs` и `pull.rs` оба импортируют `SyncError` сверху вниз без взаимной ссылки.

### 3.2. Декомпозиция крупных модулей (`P-04`, `P-05`)

- **3.2.1 (`P-04`):** Разбить `src/bot/handlers/mod.rs` (1 275 строк кода) на подмодули внутри `src/bot/handlers/` без изменения публичного интерфейса `BotHandler`:

| Модуль | Ответственность | Оценка строк |
| --- | --- | --- |
| `src/bot/handlers/mod.rs` | Структура обработчика, `UpdateHandler`, маршрутизация команд/текста/колбэков | ≤ 350 |
| `src/bot/handlers/pwa_login.rs` | Обработка `start pwa_<id>`, текстовый fallback кода, approve/reject колбэки | ≤ 250 |
| `src/bot/handlers/feedback.rs` | Обработка колбэков `fb:take/rej/ask`, reply-уточнения владельца | ≤ 250 |
| `src/bot/handlers/tasks.rs` | Команды `/tasks`, колбэки задач `tk:*`, голосовой/текстовый ввод | ≤ 450 |

- **3.2.2 (`P-05`):** Вынести чистые построители секций/контроллеры из 5 переросших JS-функций так, чтобы каждая целевая функция стала ≤ 200 строк:
  - `web/src/screens/calendar/index.js` (`createCalendarScreen`, 414 → ≤ 200): вынести форму подключения и список календарей в `sections.js`;
  - `web/src/screens/settings/index.js` (`createSettingsScreen`, 414 → ≤ 200): вынести секцию устройств PWA и профиль/уведомления в подмодули;
  - `web/src/offline/sync.js` (`createSyncRunner`, 345 → ≤ 200): вынести диспетчер операций `create/update/status/delete` в `dispatch-op.js`;
  - `web/src/tma.js` (`bootstrapPage`, 340 → ≤ 200): вынести сборку оболочки/меню (`createAppShell`) в отдельный модуль;
  - `web/src/screens/feedback/index.js` (`createFeedbackScreen`, 325 → ≤ 200): вынести рендер формы и загрузку скриншота.

### 3.3. Покрытие тестами новых модулей (`P-06`)

- **3.3.1 (`P-06`):** Добавить прямые юнит-тесты в `web/test/login.test.js` (или `web/test/pending-login.test.js`) на:
  - `safeStorage` при недоступном/падающем `localStorage` (private mode Safari — без исключений);
  - `savePendingLogin` → `readPendingLogin` → `clearPendingLogin` (в т.ч. истёкший `expires_at` и битый JSON).
- **3.3.2 (`P-06`):** Экспортировать из `web/scripts/gen-icons.mjs` чистые функции `parsePng`, `resizeRGBA`, `flattenOntoBackground` (без запуска побочного `main()` при импорте — через проверку `import.meta.url`) и добавить `web/test/gen-icons.test.js` (проверка roundtrip `encodePng` → `parsePng`, сохранения альфа-углов на `resizeRGBA`, непрозрачного фона `#17181d` на `flattenOntoBackground`).

### 3.4. Инфраструктура графа и чистота рабочего дерева (`P-07`, `P-08`)

- **3.4.1 (`P-07`):** Исправить запуск MCP `code-review-graph` в `~/.hermes/config.yaml` (прописать `--with rich` в `args` для `uvx` или обновить tool-env `uv tool install --with rich code-review-graph`), пересобрать `.code-review-graph/graph.db` в корне репозитория после уборки.
- **3.4.2 (`P-08`):** Убедиться, что изменения из корневого `/home/dev/projects/planner` (ветка `planner/t_66e3e50e-0.6.3-ios-safe-area-top`) уже присутствуют в `origin/main` (проверить `git diff origin/main`), сбросить локальные хвосты и переключить корневой каталог на `main`.

---

## 4. Ограничения и риски

- **Разбивка в `src/bot/handlers/` не должна менять приватность тестов:** внутренние тесты из `mod.rs` переносятся в соответствующие подмодули с сохранением всех `#[tokio::test]`/`#[test]`.
- **Риск конфликтов с текущей очередью `0.6.2–0.6.5`:** пока идут правки по заявкам обратной связи (`c65e07f4`, `ab8a367f`, `4fc79af4`, `89f5439b`), рефакторинг `settings/index.js`, `tma.js` и `feedback/index.js` **запрещено запускать параллельно** — ставить строго после закрытия `Релиза 0.6.5`, чтобы не получить конфликты слияния.
- **Локальная верификация Rust:** тяжёлые сборки выполнять с `CARGO_TARGET_DIR=/home/dev/.cargo-targets/mcp-rs-pg` или в `systemd-run --user --scope`.

---

## 5. Этапы и оценка

Порядок вынужден: сначала наводим порядок в окружении и закрываем дыры в юнит-тестах (чтобы рефакторинг опирался на зелёную сеть тестов), затем разрываем циклы в Rust (чистая архитектура до дробления), и только после выхода `0.6.5` дробим крупные модули.

| Этап | Задачи | Зависимости | Оценка |
| --- | --- | --- | --- |
| **Этап 1.** Среда и тесты утилит | `P-07`, `P-08`, `3.3.1`, `3.3.2` | нет (можно сразу) | 0.5 дня |
| **Этап 2.** Разрыв циклов импортов Rust | `3.1.1`, `3.1.2`, `3.1.3` | после Этапа 1 | 0.5 дня |
| **Этап 3.** Декомпозиция `bot/handlers` | `3.2.1` | после Этапа 2 | 1 день |
| **Этап 4.** Декомпозиция фронтенда | `3.2.2` | после `Релиза 0.6.5` | 1.5 дня |
| **Итого** | | | **3.5 дня** |

---

## 6. Критерии приёмки

Все проверки выполняются на итоговом коммите волны в `origin/main`:

| ID | Критерий | Команда / проверка | Ожидаемое значение (было) |
| --- | --- | --- | --- |
| **A-01** | Циклы импортов в графе | `code-review-graph build` + `get_knowledge_gaps` → `import_cycles` | `0` (было `3`) |
| **A-02** | Размер `src/bot/handlers/mod.rs` | `wc -l src/bot/handlers/mod.rs` (строк до `#[cfg(test)]`) | `≤ 350` (было `1 275`) |
| **A-03** | Крупные функции JS | `code-review-graph large-functions --kind Function --min-lines 201` | `0` функций в `web/src/` > 200 строк (было `5` > 300) |
| **A-04** | Тесты утилит `pending-login` и `gen-icons` | `cd web && npm test` | Новые тесты зелёные; `fail = 0` |
| **A-05** | Поведенческий инвариант веба | `cd web && npm run build && npm run test:e2e` | `exit 0`, E2E `≥ 22/22` pass |
| **A-06** | Гейты Rust | `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --workspace` | `exit 0` по всем трём, `0` предупреждений |
| **A-07** | CI и Security на `main` | `ci-status.py --sha <merge_sha> --wait --jobs` | `VERDICT: GREEN` |
| **A-08** | Встроенный MCP и чистый корень | Вызов `mcp__code_review_graph__list_graph_stats_tool` + `git -C /home/dev/projects/planner status --short` | Статистика без ошибки `rich.traceback`; корень чистый на `main` |

---

## 7. Вне объёма

- Изменение UX, добавление новых экранов или миграций БД;
- Дробление `src/voice/extract/llm.rs` (380 строк кода) и `src/calendar/caldav.rs` (717 строк кода);
- Переделка DTO-структур, помеченных графом как `dead_code` из-за `serde`/`sqlx`.

---

## Приложение: матрица «Проблема → Требование → Критерий»

| Проблема | Требование | Критерий |
| --- | --- | --- |
| `P-01` | `3.1.1` | `A-01`, `A-06`, `A-07` |
| `P-02` | `3.1.2` | `A-01`, `A-06`, `A-07` |
| `P-03` | `3.1.3` | `A-01`, `A-06`, `A-07` |
| `P-04` | `3.2.1` | `A-02`, `A-06`, `A-07` |
| `P-05` | `3.2.2` | `A-03`, `A-05`, `A-07` |
| `P-06` | `3.3.1`, `3.3.2` | `A-04`, `A-05`, `A-07` |
| `P-07` | `3.4.1` | `A-08` |
| `P-08` | `3.4.2` | `A-08` |
