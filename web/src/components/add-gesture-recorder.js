//! Поток записи записи голоса (0.5.x): begin/stop/cancel + поток для пульса.
//!
//! Вынесено из `add-gesture.js` — `attachAddGesture` должен остаться ≤200 строк.
//! Поток управляет внутренними `recorder`/`stream`/`recordingStarted`; внешнему
//! коду остаётся только `begin`/`stop`/`cancel` и `getStream` для пульса.

import { createRecorder } from '../screens/voice/recorder.js';

/**
 * Создать поток записи.
 *
 * @param {object} deps
 * @param {{ reset: () => void }} deps.core автомат жестов.
 * @param {HTMLElement} deps.button
 * @param {() => { start: () => void, stop: () => void }} deps.getPulse пульс (создаётся после flow).
 * @param {(icon: string) => void} deps.setIcon
 * @param {() => void} deps.restoreButton
 * @param {(style: string) => void} deps.haptic
 * @param {(state: string) => void} [deps.onStateChange]
 * @param {(result: {blob: Blob, mimeType: string, seconds: number}) => void} [deps.onVoiceRecorded]
 * @param {() => void} [deps.onUnsupported]
 * @param {() => boolean} deps.isSupported
 * @param {string} deps.iconMic id иконки записи (ICON_MIC).
 */
export function createRecorderFlow({
  core,
  button,
  getPulse,
  setIcon,
  restoreButton,
  haptic,
  onStateChange = null,
  onVoiceRecorded = null,
  onUnsupported = null,
  isSupported,
  iconMic,
}) {
  let recorder = null;
  let stream = null;
  let recordingStarted = false;

  async function begin() {
    haptic('medium');
    button.classList.add('recording');
    button.setAttribute?.('aria-label', 'Остановить');
    button.setAttribute?.('title', 'Остановить');
    setIcon(iconMic);
    onStateChange?.('recording');

    if (!isSupported()) {
      core.reset();
      restoreButton();
      onStateChange?.('idle');
      onUnsupported?.();
      return;
    }

    const current = createRecorder({
      onStream: (s) => {
        stream = s;
        getPulse()?.start();
      },
    });
    recorder = current;
    try {
      await current.start();
    } catch {
      current.cancel();
      if (recorder === current) {
        recorder = null;
        stream = null;
        recordingStarted = false;
        core.reset();
        getPulse()?.stop();
        restoreButton();
        onStateChange?.('idle');
        onUnsupported?.();
      }
      return;
    }
    // cancelRecording() мог сработать, пока start() был в ожидании getUserMedia.
    // Тогда внешний recorder уже очищен — гасим пульс и внутренний рекордер/поток,
    // и не выставляем recordingStarted.
    if (recorder !== current) {
      current.cancel();
      stream = null;
      getPulse()?.stop();
      return;
    }
    recordingStarted = true;
  }

  function stop() {
    const current = recorder;
    const wasStarted = recordingStarted;
    recorder = null;
    stream = null;
    recordingStarted = false;
    getPulse()?.stop();
    restoreButton();
    onStateChange?.('idle');
    if (!current || !wasStarted) {
      return;
    }
    current.stop().then((result) => {
      if (result?.blob) {
        onVoiceRecorded?.(result);
      }
    }).catch(() => {});
  }

  function cancel() {
    const current = recorder;
    recorder = null;
    stream = null;
    recordingStarted = false;
    getPulse()?.stop();
    restoreButton();
    onStateChange?.('idle');
    current?.cancel();
  }

  return {
    begin,
    stop,
    cancel,
    getStream: () => stream,
  };
}
