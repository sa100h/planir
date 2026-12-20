# t_aeb4f4ed — Декомпозиция 7 функций фронтенда > 200 строк (P-05, остаток)

## Что сделано

Все 7 функций фронтенда, оставшихся после карты t_aa36f809 (0.6.6-4), разбиты до ≤ 200 строк. Новые модули вынесены рядом с исходником; DOM-классы, тексты, поведение UI, API-контракты и CSP не менялись; Rust не трогали.

| Функция | Файл | Было | Стало |
|---|---|---|---|
| `attachAddGesture` | `web/src/components/add-gesture.js` | 296 | 141 |
| `createLoginController` | `web/src/screens/login/index.js` | 291 | 113 |
| `createTaskEditSheet` | `web/src/components/task-edit.js` | 265 | 167 |
| `createApiClient` | `web/src/api.js` | 256 | 173 |
| `createBacklogScreen` | `web/src/screens/backlog/index.js` | 234 | 83 |
| `createOfflineStore` | `web/src/offline/store.js` | 222 | 30 |
| `attachTaskDrag` | `web/src/components/drag-overlay.js` | 220 | 175 |

### Новые модули

- `web/src/components/drag-overlay-builder.js` — `buildOverlay(task)` (зоны/призрак).
- `web/src/components/add-gesture-pulse.js` — `createPulse({ button, getStream })`.
- `web/src/components/add-gesture-click.js` — `attachClickSuppressor(button)`.
- `web/src/components/add-gesture-button.js` — `createButtonIcon(button, { iconPlus })`.
- `web/src/components/add-gesture-recorder.js` — `createRecorderFlow({ ... })` (запись/опрос).
- `web/src/screens/login/login-format.js` — константы + `formatCode`/`deriveDeviceName`/`classifyStatus`/`clampPollMs`/`buildLink`.
- `web/src/screens/login/login-poll.js` — `createLoginPoll({ ... })` (жизненный цикл заявки).
- `web/src/screens/login/login-tick.js` — `createLoginTick({ ... })` (один тик опроса).
- `web/src/components/task-edit-inputs.js` — `createEditInputs` + `noTimeCheckboxWrapper`.
- `web/src/components/task-edit-tags.js` — `cleanTags` + `createTagsField`.
- `web/src/api-shared.js` — заголовки/`pickAuthHeader`/`DEFAULT_BASE_URL`/`DEFAULT_TIMEOUT_MS`/`DEFAULT_UPLOAD_TIMEOUT_MS`/`ApiError`/`parseRetryAfter`/`readError`/`buildUrl`.
- `web/src/api-errors.js` — `createErrorBuffer()` (кольцевой буфер последних ошибок).
- `web/src/api-feedback.js` — `createFeedbackMethods({ ... })` (`postFeedback`/`getMyFeedback`/`feedbackScreenshotUrl`/`getMyFeedbackScreenshot`).
- `web/src/screens/backlog/backlog-handlers.js` — `createBacklogHandlers({ ... })`.
- `web/src/screens/backlog/backlog-render.js` — `createBacklogRenderer({ ... })`.
- `web/src/offline/offline-core.js` — `createWarnOnce`/`createOpener`/`tx`/`safe`.
- `web/src/offline/offline-real.js` — `createRealStore({ ... })` (readAll/put/putAll/delete/enqueue/outbox/meta/clear).

`cleanTags` и константы/хелперы API ре-экспортируются из исходных модулей (`task-edit.js`, `api.js`) — публичные контракты не менялись.

## Команды и вывод

```
cd web && npm ci                      # exit 0, found 0 vulnerabilities
cd web && npm test                    # ℹ tests 471, ℹ pass 471, ℹ fail 0
cd web && npm run build               # exit 0, ✓ built in 233ms, [pwa] sw.js: 8 ассетов
cd web && npm run test:e2e            # E2E: 23/23 проверок прошло
uvx --with rich code-review-graph build --repo .
                                       # Full build: 325 files, 5030 nodes, 49170 edges (postprocess=full)
uvx --with rich code-review-graph large-functions --repo . --kind Function --min-lines 201
                                       # total_found: 0
```

Проверка границ (через code-review-graph, min-lines 201): 0 функций в `web/src/`.

## Ограничения и незакрытые пункты

Нет. Все 7 функций разбиты; гейты зелёные.

## Статус

Готово. Ветка: `p_b5776a59/t_aeb4f4ed-0.6.6-5-7-200-p-05`.
