# Планир 0.3.8 — обратная связь при разборе голосового: этапы и спиннер

0.3.8 — релиз поверх v0.3.7: экран «Голос» показывает прогресс обработки голосовой заметки —
этапы (записываю → отправляю → распознаю речь → разбираю задачу → готово/ошибка) со
спиннером, текстом этапа и таймером; этапы приходят с сервера (опрос
`GET /api/v1/voice/jobs/{job_id}` каждые 800 мс).

## Что вошло (сборка из `v0.3.7..HEAD`)

**0.3.0-7 · Обратная связь при разборе голосового: этапы и спиннер (t_2c70c04c, ревью и приёмка t_c0ef291c)**
- `web/src/screens/voice/logic.js` — машине состояний выдаются этапы
  `uploading → recognizing → parsing`, держание этапа ≥ 300 мс (`MIN_STAGE_MS`),
  опрос `GET /api/v1/voice/jobs/{job_id}` каждые 800 мс (POLL_INTERVAL_MS = 800,
  POLL_ATTEMPTS = 150); `stageForPayload`: без транскрипта — «recognizing»,
  с транскриптом/`done` — «parsing».
- `web/src/screens/voice/flow.js` — переходы через машину (`holdStage`/`setStage`),
  `uploadRecord` (`recording/idle → uploading`, `failed → uploading` повтор),
  `pollJob` (`recognizing → parsing → done`, холд ≥ 300 мс); запись в памяти для
  «Повторить» (`setLastResult`/`getLastResult`).
- `web/src/screens/voice/views.js` — `progressView`: `role="status"`, `aria-busy`,
  спиннер (`aria-hidden`), текст этапа + таймер (`.processing-elapsed`, тикает каждые
  500 мс без перерисовки), заблокированная кнопка; `failedView` с `onRetry`.
- `web/src/screens/voice/index.js` — `viewForPhase` (uploading/recognizing/parsing →
  `progressView`), `elapsedTimer` (тик каждые 500 мс), `onRetry` из памяти.
- `web/src/styles.css` — `@keyframes voice-spin`, `.spinner` (рамка `--border` + дуга
  `--accent`), `.processing-stage`, `.processing-elapsed`.
- `web/test/voice-logic.test.js`, `web/test/voice-progress.test.js` — 301 строка
  проверок этапов (+ 11 строк в voice-logic).

## Проверка

- `main` @ 780449f: `CI` и `Security` — **success** (прогоны по голове main после мержа).
- Локально карта (web @ 265/265, build ok, `cargo fmt --check` чисто — по приёмке t_c0ef291c).
- Предыдущая версия 0.3.7: `npm test` 251/251, `vite build` ok (запись в релиз-ноутсах v0.3.7).

## Раскатка

Образ публикуется автоматически по тегу (`release.yml` → `publish-image`) в
`ghcr.io/sa100h/planir`; прод обновляется вручную. Откат — предыдущий тег (v0.3.7).
