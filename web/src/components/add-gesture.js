// Жесты кнопки «+» (R6): тап → экран создания, удержание → запись с вибросигналом
// и пульсацией, свайп вверх → фиксация записи (🔒).
//
// `createGestureCore` — чистая машина переходов (без DOM и таймеров), её
// покрывают юнит-тесты в web/test/add-gesture.test.js. `attachAddGesture` —
// привязка к DOM-кнопке: таймер удержания, вибро, иконка «+» → 🎙 → 🔒,
// AnalyserNode, показывающий громкость сигнала, и панель «🔴 Запись…» с кнопкой
// «Готово». Запись уходит существующему потоку «Голос» (POST /api/v1/voice).

import { createRecorder, isRecordSupported } from '../screens/voice/recorder.js';
import { el } from './dom.js';

/** Удержание длиннее этого интервала — это запись, а не тап (ранг 2 ТЗ §4). */
export const HOLD_MS = 500;

/** Сколько пикселей вверх свайп фиксирует запись (ранг 2 ТЗ §4). */
export const LOCK_DELTA_Y = 36;

/** Значки кнопки по состояниям. */
export const ICON_PLUS = '+';
export const ICON_MIC = '🎙';
export const ICON_LOCK = '🔒';

/**
 * Чистый автомат жестов без DOM и таймеров.
 *
 * Состояния: `idle` (палец не нажат) → `holding` (идёт таймер) → `recording`
 * (таймер истёк) → `locked` (палец свайпнул вверх). `locked` → `stopLocked`
 * по нажатию или `Готово`.
 *
 * @param {object} [options]
 * @param {number} [options.holdMs] длительность удержания до записи.
 * @param {number} [options.lockDeltaY] порог свайпа вверх в пикселях.
 */
export function createGestureCore({ holdMs = HOLD_MS, lockDeltaY = LOCK_DELTA_Y } = {}) {
  let state = 'idle';
  let startY = null;

  function reset() {
    state = 'idle';
    startY = null;
  }

  return {
    get state() {
      return state;
    },

    /** Нажатие: `y` — координата события pointerdown. */
    down(y) {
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

    /** Движение пальца: `y` — текущая координата. */
    move(y) {
      if (state !== 'recording' || startY === null || typeof y !== 'number') {
        return { action: 'ignore' };
      }
      if (startY - y >= lockDeltaY) {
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
        // Фиксированная запись остаётся — остановка только повторным нажатием
        // или кнопкой «Готово».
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
 * @returns {{destroy: () => void}} отписка от событий кнопки и панели.
 */
export function attachAddGesture(button, {
  onText = null,
  onVoiceRecorded = null,
  onUnsupported = null,
  isSupported = () => isRecordSupported(),
} = {}) {
  const core = createGestureCore();
  let timer = null;          // таймер удержания
  let recorder = null;       // текущий записывающий прибор
  let stream = null;         // поток для AnalyserNode
  let recordingStarted = false;
  let analyserCtx = null;
  let analyser = null;
  let analyserRaf = null;
  let banner = null;
  let bannerText = null;

  function clearHoldTimer() {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
  }

  function setIcon(symbol) {
    button.textContent = symbol;
  }

  function restoreButton() {
    button.classList.remove('recording', 'locked');
    button.style.transform = '';
    setIcon(ICON_PLUS);
  }

  function ensureBanner() {
    if (banner || typeof document === 'undefined') {
      return banner;
    }
    bannerText = el('span', { className: 'rec-text', text: '' });
    banner = el('div', {
      className: 'rec-banner',
      attrs: { role: 'status', 'aria-live': 'polite' },
      children: [
        bannerText,
        el('button', {
          className: 'rec-stop',
          text: 'Готово',
          attrs: { type: 'button', 'data-role': 'rec-stop' },
          on: { click: () => stopRecording() },
        }),
      ],
    });
    document.body.append(banner);
    return banner;
  }

  function showBanner(kind) {
    if (!ensureBanner()) {
      return;
    }
    bannerText.textContent = kind === 'locked'
      ? `${ICON_LOCK} Запись зафиксирована — можно отпустить палец`
      : `🔴 Запись аудио… свайп вверх для ${ICON_LOCK}`;
    banner.classList.add('show');
  }

  function hideBanner() {
    if (banner) {
      banner.classList.remove('show');
    }
  }

  function stopPulse() {
    if (analyserRaf !== null) {
      cancelAnimationFrame(analyserRaf);
      analyserRaf = null;
    }
    if (analyserCtx) {
      try { analyserCtx.close(); } catch { /* игнор */ }
      analyserCtx = null;
    }
    analyser = null;
  }

  function startPulse() {
    const Ctor = globalThis.AudioContext || globalThis.webkitAudioContext;
    if (!Ctor || !stream || typeof globalThis.requestAnimationFrame !== 'function') {
      return; // пульс — декоративная надстройка, не блокируем запись
    }
    try {
      analyserCtx = new Ctor();
      const source = analyserCtx.createMediaStreamSource(stream);
      analyser = analyserCtx.createAnalyser();
      analyser.fftSize = 256;
      source.connect(analyser);
      const data = new Float32Array(analyser.frequencyBinCount);
      const tick = () => {
        if (!analyser) {
          return;
        }
        analyser.getFloatTimeDomainData(data);
        let sum = 0;
        for (let i = 0; i < data.length; i++) {
          sum += data[i] * data[i];
        }
        const rms = Math.sqrt(sum / data.length);
        const scale = 1 + Math.min(rms * 5, 0.3);
        button.style.transform = `scale(${scale.toFixed(3)})`;
        analyserRaf = globalThis.requestAnimationFrame(tick);
      };
      tick();
    } catch {
      stopPulse();
    }
  }

  async function beginRecording() {
    haptic('medium');
    button.classList.add('recording');
    setIcon(ICON_MIC);
    showBanner('recording');

    if (!isSupported()) {
      core.reset();
      restoreButton();
      hideBanner();
      onUnsupported?.();
      return;
    }

    recorder = createRecorder({
      onStream: (s) => {
        stream = s;
        startPulse();
      },
    });
    try {
      await recorder.start();
      recordingStarted = true;
    } catch {
      recorder?.cancel();
      recorder = null;
      stream = null;
      recordingStarted = false;
      core.reset();
      stopPulse();
      restoreButton();
      hideBanner();
      onUnsupported?.();
    }
  }

  function stopRecording() {
    clearHoldTimer();
    core.reset();
    const current = recorder;
    const wasStarted = recordingStarted;
    recorder = null;
    stream = null;
    recordingStarted = false;
    stopPulse();
    hideBanner();
    restoreButton();
    if (!current || !wasStarted) {
      return;
    }
    current.stop().then((result) => {
      if (result?.blob) {
        onVoiceRecorded?.(result);
      }
    }).catch(() => {});
  }

  function cancelRecording() {
    clearHoldTimer();
    const current = recorder;
    recorder = null;
    stream = null;
    recordingStarted = false;
    stopPulse();
    hideBanner();
    restoreButton();
    current?.cancel();
  }

  function onPointerDown(event) {
    event.preventDefault?.();
    try {
      button.setPointerCapture?.(event.pointerId);
    } catch { /* игнор */ }
    const y = typeof event.clientY === 'number' ? event.clientY : (typeof event.pageY === 'number' ? event.pageY : 0);
    const result = core.down(y);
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
          beginRecording();
        }
      }, result.holdMs);
    }
  }

  function onPointerMove(event) {
    const y = typeof event.clientY === 'number' ? event.clientY : (typeof event.pageY === 'number' ? event.pageY : null);
    if (y === null) {
      return;
    }
    const result = core.move(y);
    if (result.action === 'locked') {
      haptic('heavy');
      button.classList.remove('recording');
      button.classList.add('locked');
      setIcon(ICON_LOCK);
      showBanner('locked');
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

  return {
    destroy() {
      clearHoldTimer();
      stopPulse();
      cancelRecording();
      if (banner && banner.parentNode) {
        banner.remove();
      }
      banner = null;
      button.removeEventListener('pointerdown', onPointerDown);
      button.removeEventListener('pointermove', onPointerMove);
      button.removeEventListener('pointerup', onPointerUp);
      button.removeEventListener('pointercancel', onPointerCancel);
      button.removeEventListener('contextmenu', onContextMenu);
    },
  };
}
