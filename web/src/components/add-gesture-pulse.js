//! Пульсация кнопки при записи (0.5.x): AnalyserNode + requestAnimationFrame.
//!
//! Вынесено из `add-gesture.js` — пульс — декоративная надстройка, не блокирующая
//! запись. `getStream` читается в момент старта, когда поток уже создан.

/**
 * Создать пульс-анимацию кнопки.
 *
 * @param {object} deps
 * @param {HTMLElement} deps.button кнопка, которую масштабируем.
 * @param {() => MediaStream|null} deps.getStream текущий поток для AnalyserNode.
 * @returns {{ start: () => void, stop: () => void }}
 */
export function createPulse({ button, getStream }) {
  let analyserCtx = null;
  let analyser = null;
  let analyserRaf = null;

  function stop() {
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

  function start() {
    const Ctor = globalThis.AudioContext || globalThis.webkitAudioContext;
    const stream = getStream();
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
      stop();
    }
  }

  return { start, stop };
}
