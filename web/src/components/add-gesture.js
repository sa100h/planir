// Жесты кнопки «+» (R6): тап → экран создания, удержание → запись с
// вибросигналом и пульсацией, свайп вверх → фиксация записи (замок),
// свайп влево → отмена записи. Все значки — SVG 24×24 из icons.js (0.3.0-6).
//
// `createGestureCore` — чистая машина переходов (без DOM и таймеров), её
// покрывают юнит-тесты в web/test/add-gesture.test.js. `attachAddGesture` —
// привязка к DOM-кнопке: таймер удержания, вибро, иконка «+» → 🎙 → 🔒,
// AnalyserNode, показывающий громкость сигнала. Запись уходит существующему
// потоку «Голос» (POST /api/v1/voice); отмена (свайп влево или кнопка «Отмена»
// в доке) не отправляет файл никуда. Текстовой подписи под кнопкой нет: замок
// сам показывает состояние фиксации, а док переключается на кнопку «Отмена».

import { isRecordSupported } from '../screens/voice/recorder.js';
import { createPulse } from './add-gesture-pulse.js';
import { attachClickSuppressor } from './add-gesture-click.js';
import { createButtonIcon } from './add-gesture-button.js';
import { createRecorderFlow } from './add-gesture-recorder.js';

/** Удержание длиннее этого интервала — это запись, а не тап (ранг 2 ТЗ §4). */
export const HOLD_MS = 500;

/** Сколько пикселей вверх свайп фиксирует запись (ранг 2 ТЗ §4). */
export const LOCK_DELTA_Y = 36;

/** Сколько пикселей влево свайп отменяет запись (0.3.0-5: тот же порог, что фиксация). */
export const CANCEL_DELTA_X = 36;

/** Значки кнопки по состояниям (id иконок из icons.js, 0.3.0-6). */
export const ICON_PLUS = 'plus';
export const ICON_MIC = 'mic';
export const ICON_LOCK = 'lock';

/**
 * Чистый автомат жестов без DOM и таймеров.
 *
 * Состояния: `idle` (палец не нажат) → `holding` (идёт таймер) → `recording`
 * (таймер истёк) → `locked` (свайп вверх) / `idle` (свайп влево — отмена).
 * `locked` → `stopLocked` по повторному нажатию.
 *
 * Направление свайпа определяется по доминирующей оси: горизонтальный свайп
 * (|dx| ≥ |dy|) отменяет запись, если палец прошёл `cancelDeltaX` пикселей
 * влево; свайп вправо не обрабатывается. Вертикальный свайп фиксирует запись,
 * если палец прошёл `lockDeltaY` пикселей вверх.
 *
 * @param {object} [options]
 * @param {number} [options.holdMs] длительность удержания до записи.
 * @param {number} [options.lockDeltaY] порог свайпа вверх в пикселях.
 * @param {number} [options.cancelDeltaX] порог свайпа влево в пикселях.
 */
export function createGestureCore({ holdMs = HOLD_MS, lockDeltaY = LOCK_DELTA_Y, cancelDeltaX = CANCEL_DELTA_X } = {}) {
  let state = 'idle';
  let startX = null;
  let startY = null;

  function reset() {
    state = 'idle';
    startX = null;
    startY = null;
  }

  return {
    get state() {
      return state;
    },

    /** Нажатие: `x`/`y` — координаты события pointerdown. */
    down(x, y) {
      if (state === 'locked') {
        // Палец уже отпущен — повторное нажатие останавливает запись.
        // Сбрасываем автомат: иначе кнопка остаётся мёртвой до pointercancel.
        reset();
        return { action: 'stopLocked' };
      }
      if (state === 'recording') {
        return { action: 'ignore' };
      }
      state = 'holding';
      startX = x;
      startY = y;
      return { action: 'startTimer', holdMs };
    },

    /** Таймер удержания истёк. */
    timerFire() {
      if (state !== 'holding') {
        return { action: 'ignore' };
      }
      state = 'recording';
      return { action: 'recording' };
    },

    /** Движение пальца: `x`/`y` — текущие координаты события pointermove. */
    move(x, y) {
      if (
        state !== 'recording' ||
        startX === null ||
        startY === null ||
        typeof x !== 'number' ||
        typeof y !== 'number'
      ) {
        return { action: 'ignore' };
      }
      const dx = x - startX;
      const dy = y - startY;
      if (Math.abs(dx) >= Math.abs(dy)) {
        // Ось — горизонталь. Свайп влево (x уменьшился) отменяет запись;
        // свайп вправо не обрабатывается — сценарий не ломается.
        if (dx <= -cancelDeltaX) {
          reset();
          return { action: 'cancel' };
        }
        return { action: 'ignore' };
      }
      // Ось — вертикаль. Свайп вверх фиксирует запись; вниз и мелкие движения игнорируются.
      if (dy <= -lockDeltaY) {
        state = 'locked';
        return { action: 'locked' };
      }
      return { action: 'ignore' };
    },

    /** Подъём пальца. */
    up() {
      if (state === 'holding') {
        reset();
        return { action: 'tap' };
      }
      if (state === 'recording') {
        reset();
        return { action: 'stopRecording' };
      }
      if (state === 'locked') {
        // Фиксированная запись остаётся — остановка только повторным нажатием.
        return { action: 'ignore' };
      }
      return { action: 'ignore' };
    },

    /** Прерывание от браузера (pointercancel). Возвращает исходное состояние. */
    cancel() {
      const from = state;
      reset();
      return { action: 'cancel', from };
    },

    reset,
  };
}

/** Вибросигнал: нативный, затем запасной `navigator.vibrate`. */
function haptic(style) {
  try {
    globalThis.Telegram?.WebApp?.HapticFeedback?.impactOccurred?.(style);
  } catch {
    // Игнор — это до UX-слой не критично.
  }
  try {
    const ms = style === 'heavy' ? 35 : 18;
    globalThis.navigator?.vibrate?.(ms);
  } catch {
    // Игнор — это до UX-слой не критично.
  }
}

/**
 * Привязать жесты к кнопке `+`.
 *
 * @param {HTMLElement} button кнопка, созданная `createDock` (`data-role='add'`).
 * @param {object} [options]
 * @param {() => void} [options.onText] тап — нужно открыть экран создания.
 * @param {(result: {blob: Blob, mimeType: string, seconds: number}) => void} [options.onVoiceRecorded]
 *   готовая запись — отправить через существующий поток «Голос» (вне этого модуля).
 * @param {() => void} [options.onUnsupported] запись недоступна или не началась —
 *   открыть экран «Голос» (он сам покажет запасной путь боту).
 * @param {(state: string) => void} [options.onStateChange] вызов при смене режима:
 *   'idle' | 'recording' | 'locked' — оболочка переключает док на «Отмена».
 * @param {() => boolean} [options.isSupported] поддержка записи (испытания — фейк).
 * @returns {{destroy: () => void, cancel: () => void,
 *   get state(): string}}
 *   `destroy()` отписывается от событий кнопки; `cancel()` отменяет запись и
 *   возвращает док в режим просмотра (вызывается кнопкой «Отмена»); `state` —
 *   текущий режим жеста.
 */
export function attachAddGesture(button, {
  onText = null,
  onVoiceRecorded = null,
  onUnsupported = null,
  onStateChange = null,
  isSupported = () => isRecordSupported(),
} = {}) {
  const core = createGestureCore();
  const { setIcon, restoreButton } = createButtonIcon(button, { iconPlus: ICON_PLUS });
  let pulse;
  const flow = createRecorderFlow({
    core,
    button,
    getPulse: () => pulse,
    setIcon,
    restoreButton,
    haptic,
    onStateChange,
    onVoiceRecorded,
    onUnsupported,
    isSupported,
    iconMic: ICON_MIC,
  });
  pulse = createPulse({ button, getStream: () => flow.getStream() });
  let timer = null;          // таймер удержания

  function clearHoldTimer() {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
  }

  function stopRecording() {
    clearHoldTimer();
    core.reset();
    flow.stop();
  }

  function cancelRecording() {
    clearHoldTimer();
    core.reset();
    flow.cancel();
  }

  function onPointerDown(event) {
    event.preventDefault?.();
    try {
      button.setPointerCapture?.(event.pointerId);
    } catch { /* игнор */ }
    const x = typeof event.clientX === 'number' ? event.clientX : (typeof event.pageX === 'number' ? event.pageX : 0);
    const y = typeof event.clientY === 'number' ? event.clientY : (typeof event.pageY === 'number' ? event.pageY : 0);
    const result = core.down(x, y);
    if (result.action === 'stopLocked') {
      stopRecording();
      return;
    }
    if (result.action === 'startTimer') {
      clearHoldTimer();
      timer = setTimeout(() => {
        timer = null;
        const fired = core.timerFire();
        if (fired.action === 'recording') {
          flow.begin();
        }
      }, result.holdMs);
    }
  }

  function onPointerMove(event) {
    const x = typeof event.clientX === 'number' ? event.clientX : (typeof event.pageX === 'number' ? event.pageX : null);
    const y = typeof event.clientY === 'number' ? event.clientY : (typeof event.pageY === 'number' ? event.pageY : null);
    if (x === null || y === null) {
      return;
    }
    const result = core.move(x, y);
    if (result.action === 'locked') {
      haptic('heavy');
      button.classList.remove('recording');
      button.classList.add('locked');
      setIcon(ICON_LOCK);
      onStateChange?.('locked');
    } else if (result.action === 'cancel') {
      // Свайп влево — отмена: вибро-отдача, файл не отправляется.
      haptic('light');
      cancelRecording();
    }
  }

  function onPointerUp() {
    const result = core.up();
    if (result.action === 'tap') {
      clearHoldTimer();
      onText?.();
      return;
    }
    if (result.action === 'stopRecording') {
      stopRecording();
    }
    // `locked` — запись остаётся, палец отпускается.
  }

  function onPointerCancel() {
    const prev = core.state;
    core.cancel();
    clearHoldTimer();
    if (prev === 'recording' || prev === 'locked') {
      cancelRecording();
    }
  }

  button.addEventListener('pointerdown', onPointerDown);
  button.addEventListener('pointermove', onPointerMove);
  button.addEventListener('pointerup', onPointerUp);
  button.addEventListener('pointercancel', onPointerCancel);
  function onContextMenu(event) {
    event.preventDefault?.();
  }

  button.addEventListener('contextmenu', onContextMenu);

  const detachClickSuppressor = attachClickSuppressor(button);

  return {
    destroy() {
      clearHoldTimer();
      pulse.stop();
      cancelRecording();
      button.removeEventListener('pointerdown', onPointerDown);
      button.removeEventListener('pointermove', onPointerMove);
      button.removeEventListener('pointerup', onPointerUp);
      button.removeEventListener('pointercancel', onPointerCancel);
      button.removeEventListener('contextmenu', onContextMenu);
      detachClickSuppressor();
    },
    cancel: cancelRecording,
    get state() {
      return core.state;
    },
  };
}
