# R6-R2 · Фикс сброса автомата после остановки записи

## Что сделано
- `web/src/components/add-gesture.js`:
  - `createGestureCore().down()` при `state === 'locked'` теперь вызывает `reset()` перед возвратом `stopLocked` — кнопка «+» не встаёт мёртвой после фиксации записи.
  - `attachAddGesture().stopRecording()` вызывает `core.reset()` в начале — покрывает и второй вход остановки (кнопка «Готово»).
- `web/test/add-gesture.test.js`: регресс-тест R6-R2 — `down → timerFire → move(260) → down` (`stopLocked`), затем следующий `down` → `startTimer`, `up` → `tap` (кнопка жива); второй прогон удержания/свайпа работает без перезагрузки.

## Команды и вывод
- `cd web && npm test` → `tests 220, pass 220, fail 0` (база 219 + новый регресс).
- `cd web && npm run build` → `✓ built in 210ms`, exit 0.

## Ограничения
- CI по rc-0.2.0 — приёмщик (скрипт ci-verdict.py); мерж в main — приёмщик.
