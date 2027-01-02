# Ревью t_fec91ac8: 0.8.0-4 · Mini App / PWA (карта t_323f5a29)

**ВЕРДИКТ: нужны правки (блокирующих 2)**

Проверена ветка `origin/planner/t_323f5a29-0.8.0-4-mini-app-pwa` (tip `0b4f56e`,
4 коммита) против `origin/main`. Дифф — только `web/` + `docs/design/DESIGN.md` +
`docs/tasks/t_323f5a29.md`; Rust, ТЗ и версия не тронуты. В отчёте исполнителя
`grep -cF '[пропуск]'` = 0.

## Гейты (прогнаны ревьюером на tip ветки)

```
cargo fmt --check                                        → exit 0
cargo clippy --all-targets -- -D warnings                → Finished (warnings только future-incompat proc-macro-error2)
env -u TELEGRAM_BOT_TOKEN DATABASE_URL=... REDIS_URL=... cargo test --workspace
                                                          → все suites ok, 0 failed
python3 scripts/privacy-guard.py                          → OK (716 файлов)
cd web && npm test                                        → tests 701, pass 701, fail 0
npm run build                                             → built, sw.js 8 ассетов
npm run test:e2e                                          → E2E: 42/42; ui0.7.16/17/19, ui0.8.0 — все пройдены
npm run test:kit                                          → UI-KIT: 6/6
```

Подтверждено чтением кода: `DB_VERSION = 2`, store `subtasks` (ключ `id`, индекс
`taskId`) в `onupgradeneeded` без потери данных; `subtask_add/patch/delete` в
`outbox` + `dispatchOperation` с идемпотентным client id; кэш/дочитывание
подзадач при офлайне и подпись «Список шагов загрузится при появлении сети»;
`patchAccess` → `PATCH /calendars/{id}` через `api.patchCalendar`;
`listBusy`/`listSubtasks`/`createSubtask`/`patchSubtask`/`deleteSubtask` в
`api.js`; блоки «Занято: …» и `timeRange` (интервал) уже были в `main`
(`backlog/calendar-view.js`, `components/task-item.js`) и не менялись.
`startHasTime`/`recurrenceRule`/`recurrenceMode` в кэше и outbox — через
общий `putTask`/`enqueueUpdate` (spread всего объекта), отдельного
сохранения полей нет, но они доходят, если вызывающий их передаёт.

## Блокеры

### 1. E2E `web/e2e/ui0.8.0.mjs:103–114` — раздел «Календарь» пустой
Ожидалось (тело карты, п. 4): интервал `09:00–18:00` в календаре, блоки
«Занято: …», выбор `read` уходит в тело `connectCalendar`.
Фактически раздел завёрнут в `if (await calTab.count())` и содержит
единственное утверждение `assert.ok(cal.list >= 0)` — тавтологию; собранные
`busy`/`readRadio` только в объекте, без assert; форма подключения не
заполняется, `connectCalls` (мок уже собирает тела POST /calendars)
никогда не проверяется, интервал 09:00–18:00 не проверяется.
Отчёт исполнителя («календарь: список, права») фактическому покрытию не
соответствует. Как проверить: после фикса раздел должен безусловно
(без `if`) утверждать: наличие `.cal-busy-item`/«Занято: …»,
`[data-role="access-read"]`, текст `09:00–18:00` в дневном списке,
`connectCalls` содержит `accessMode: 'read'`.

### 2. Подтверждение понижения прав отсутствует для `write → read`
`web/src/screens/calendar/index.js:186`:
`const downgrade = current === 'read_write' && (nextMode === 'read' || nextMode === 'write');`
Тело карты (п. 2) и ТЗ §3.4 требуют подтверждение при понижении до `read`
(в т.ч. `write → read`: задачи перестанут записываться). Сейчас
`write → read` меняется без подтверждения. Как проверить: выбрать
`write`-подключение, сменить на `read` — должен появиться `confirmAction`
с пояснением, что события на сервере не удаляются; отмена не шлёт PATCH.

## Некритичные замечания

- `web/src/offline/data.js`: `putSubtasks`/`loadSubtasks` при пустом списке
  молча не пишут кэш — после онлайн-удаления последней подзадачи кэш
  может остаться со старым списком до следующего `loadSubtasks` с данными.
- В отчёте исполнителя нет вывода `grep -c '[пропуск]'` и `privacy-guard`
  дословно (значения ревьюер проверил сам: 0 и OK).

## Действие

Заведена карта фикса для `ornith-agent` (родитель — эта карта) с блокерами
1–2; повторное ревью — отдельной картой после фикса.
