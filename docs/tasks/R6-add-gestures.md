# R6 · Frontend: кнопка «+» с жестами (тап / удержание 🎙 / свайп вверх 🔒)

**Карта:** `t_3d64629e` · **Ветка:** `task/R6-add-gestures` (из `origin/rc-0.2.0`)
**Дата:** 2026-12-09 · **База и цель мержа:** `origin/rc-0.2.0` (самому НЕ мержить — мерж делает приемщик).

## Что сделано

### 1. Чистый модуль жестов (`web/src/components/add-gesture.js`)

- `createGestureCore({ holdMs = 500, lockDeltaY = 36 })` — чистая машина переходов,
  без DOM и таймеров:
  - `idle` → `pointerdown` (`holding`, таймер `holdMs`).
  - `pointerup` до истечения таймера → действие `'tap'` (до этого — `tap` → `idle`).
  - `timerFire` → `recording`.
  - `pointermove` вверх (`startY - y >= 36`) в `recording` → `locked`.
  - `pointerup` в `locked` — игнор, запись остаётся; повторный `pointerdown` в `locked`
    → `stopLocked`; при `recording` → `stopRecording`; `cancel()` (сработал
    `pointercancel`) возвращает `from` и сбрасывает состояние.
- `attachAddGesture(button, { onText, onVoiceRecorded, onUnsupported, isSupported })` —
  привязка к кнопке `data-role='add'`:
  - `pointerdown` → `preventDefault` (подавляет клик-«тап» и системный «long-press»-контекст)
    + `setPointerCapture`; таймер 500 мс.
  - таймер истёк → `recording`: вибро `HapticFeedback.impactOccurred('medium')`
    (+ fallback `navigator.vibrate(18)`), иконка `+` → `🎙`, панель `🔴 Запись аудио… свайп вверх для 🔒`
    с кнопкой «Готово».
  - `pointermove` вверх ≥36 px → `locked`: вибро `'heavy'` (+ `vibrate(35)`),
    иконка `🎙` → `🔒`, панель `🔒 Запись зафиксирована — можно отпустить палец`.
  - `pointerup` в `recording` → остановка записи → `onVoiceRecorded(result)`.
  - `pointerdown` в `locked` (или кнопка «Готово») → остановка записи → `onVoiceRecorded(result)`.
  - `pointercancel` → отмена без отправки.
  - Использует существующий `createRecorder` (без изменений поведения, только новый
    параметр `onStream`); аналитический поток через `AnalyserNode` — масштабирование
    кружка `scale(1 + min(rms × 5, 0.3))` каждый кадр через `requestAnimationFrame`.
  - Фолбэки: `isSupported()` (MediaDevices/MediaRecorder) → `onUnsupported()` → экран «Голос»
    (он сам покажет запасной путь бота); запись, не получившая потока, — тоже
    `onUnsupported()` (сброс состояния + кнопка `+`).

### 2. Интеграция с экраном «Голос»

- `web/src/screens/voice/recorder.js`: новый опциональный `onStream(stream)` в `createRecorder` —
  вызывается сразу после `getUserMedia`, пока медиапоток жив (до `finish()`). Без него
  поведение прежннее — экран записи и тесты не изменены.
- `web/src/screens/voice/index.js`: новый метод `feedRecording(result)` —
  сбрасывает состояние экрана, отменяет прежнего рекордер (если кто-то его держал)
  и прогоняет **существующим** потоком `uploadRecord(ctx, result)`
  (`POST /api/v1/voice` → опрос `GET /voice/jobs/{id}` → подтверждение).
- `web/src/tma.js`: после создания док-бара кнопка `+` получает `attachAddGesture`:
  - тап → `show('create')`;
  - `onVoiceRecorded` → `screens.voice.feedRecording(result)`;
  - `onUnsupported` → `show('voice')` (тот экран и показывает запасной путь бота).
- `web/src/styles.css`: `.sq-btn.sq-add { touch-action: none; user-select: none }`,
  `.recording`/`.locked` (зелёная/красная заливка, белые иконки), панель
  `.rec-banner` (фиксированная, над док-баром, `[data-role='rec-stop']` → остановка).

### 3. Юнит-тесты (`web/test/add-gesture.test.js`)

15 тестов состояния автомата: константы ТЗ, тап < 500 мс → `tap`,
истёкший таймер → `recording`, повторный `down` в `holding` перезапускает таймер,
`timerFire` после тапа — `ignore`, свайп < 36 px → игнор, свайп ≥ 36 px → `locked`,
свайп вниз → игнор, подъём пальца в `locked` — игнор, повторный `pointerdown` в `locked`
→ `stopLocked`, `up` в `recording` → `stopRecording`, `cancel()` от `holding`/`recording`
(исходное состояние в `from`), `move` вне записи → игнор.

## Проверка

```text
$ cd web && npm ci
added 34 packages, and audited 35 packages in 852ms
found 0 vulnerabilities

$ cd web && npm test
ℹ tests 219
ℹ pass 219
ℹ fail 0
```

(204 baseline R5 + 15 тестов автомата жестов; не использовалось внешних сервисов.)

```text
$ cd web && npm run build
✓ 171 modules transformed.
dist/assets/index-BJoLs0f6.css   16.94 kB │ gzip:  3.90 kB
dist/assets/index-QKoE8gLf.js   122.95 kB │ gzip: 37.20 kB
✓ built in 163ms
```

Smoke-анализ DOM (взглядом по коду): кнопка `+` в док-баре получает `pointerdown`/`pointermove`/
`pointerup`/`pointercancel`/`contextmenu`, панель `.rec-banner` вынесена в
`document.body` и появляется/скрывается через класс `show` (`display: flex`),
`data-role='rec-stop'` на кнопке «Готово».

## Ограничения и незакрытые пункты

- Визуальная/жеструмная приёмка в реальном Telegram WebView — за координатором (этот
  стенд не запускался; поведение жестов проверено только на чистых переходах автомата).
- `AnalyserNode`-пульс декоративен: если `AudioContext`/`requestAnimationFrame` недоступны,
  запись работает без масштабирования кружка (пульс пропускается, не блокируя запись).
- Самому НЕ мержить в `rc-0.2.0` — мерж делает приемщик после успешной приёмки.
