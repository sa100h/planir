// Экран «Голос» — запись и подтверждение голосовой задачи (P7-T3).
//
// Путь: запись (`recorder.js`) → `POST /api/v1/voice` (multipart) → опрос
// `GET /api/v1/voice/jobs/{id}` → экран подтверждения извлечённых полей →
// `POST /api/v1/confirmations/{id}/confirm`. Подтверждение живёт 30 минут
// (`PENDING_TTL_MINUTES`), правка формулировки — не больше двух раз
// (`MAX_EDIT_ATTEMPTS`); и то, и другое приходит с сервера, в интерфейсе не
// выдумывается.
//
// Клиент без `MediaDevices` (Telegram Desktop на части сборок, старые WebView)
// получает запасной путь: тот же разбор делает бот, если отправить голосовое
// прямо в чат. Ссылка на бота берётся из `VITE_BOT_USERNAME` — при сборке без неё
// показываем подсказку без ссылки, а не «мёртвую» кнопку.
//
// Разделение (карта t_5c4354b1): решения — `logic.js`, разметка — `views.js`,
// шаги потока — `flow.js`; здесь остаётся связывание — состояние, рекордер,
// контекст для шагов и выбор экрана по фазе. Каждый шаг объявлен на уровне
// модуля, поэтому CRAP самого конструктора низкий, а логика покрывается тестами.

import { mount } from '../../components/dom.js';
import { isRecordSupported } from './recorder.js';
import { initialState, POLL_INTERVAL_MS } from './logic.js';
import {
  cancelConfirm,
  cancelRecording,
  confirmTask,
  editFields,
  pollJob,
  startRecording,
  stopRecording,
  uploadRecord,
} from './flow.js';
import {
  botFallbackView,
  confirmView,
  createdView,
  failedView,
  idleView,
  progressView,
  recordingView,
} from './views.js';

/** Имя бота для запасного пути (`https://t.me/<имя>`), задаётся при сборке. */
const BOT_USERNAME = (import.meta.env?.VITE_BOT_USERNAME ?? '').trim();

/**
 * Идентификатор разбора из строки запроса — **только в dev-сборке**.
 *
 * Нужен, чтобы проверять экран подтверждения без микрофона: `?voiceJob=<id>`
 * открывает уже идущий разбор. В прод-сборке ветка вырезается вместе с
 * `import.meta.env.DEV` (как `?initData=`), поэтому параметр ни на что не влияет.
 *
 * @returns {string|null}
 */
function devJobFromLocation() {
  if (import.meta.env?.DEV !== true) {
    return null;
  }
  return new URLSearchParams(globalThis.location?.search ?? '').get('voiceJob');
}

/** Экран по текущей фазе. Обработчики — общий набор для всех отрисовок. */
function viewForPhase(state, handlers, { onApproved, botUsername }) {
  const byPhase = {
    idle: () => idleView(state, handlers),
    // Запись: отмена — cancelRecording (снять запись и вернуться в idle).
    recording: () => recordingView(state, { onCancel: handlers.onCancel, onStop: handlers.onStop }),
    uploading: () => progressView(state),
    recognizing: () => progressView(state),
    parsing: () => progressView(state),
    // Подтверждение: отмена — cancelConfirm (не дублирует запись, а закрывает
    // подтверждение). Раньше сюда прокидывался handlers целиком, и кнопка
    // «Отменить» вешалась на onCancel → cancelRecording; получался ложный рекордер.
    confirm: () => confirmView(state, {
      onConfirm: handlers.onConfirm,
      onEdit: handlers.onEdit,
      onCancel: handlers.onCancelConfirm,
      onEditInput: handlers.onEditInput,
    }),
    created: () => createdView(state, { onAgain: handlers.onReset, onApproved }),
    failed: () => failedView(state, { onRetry: handlers.onRetry, botUsername }),
  };
  return (byPhase[state.phase] ?? byPhase.idle)();
}

/**
 * Создать экран голосового ввода.
 *
 * @param {object} options
 * @param {{post: Function, get: Function, upload: Function}} options.client клиент API.
 * @param {HTMLElement} options.container узел для отрисовки.
 * @param {() => void} [options.onApproved] позвать после создания задачи.
 * @param {string} [options.botUsername] имя бота для запасного пути.
 * @param {number} [options.pollIntervalMs] период опроса (испытания).
 * @returns {{mount: () => Promise<void>, reset: () => void, feedRecording: (result: object) => Promise<void>}}
 */
export function createVoiceScreen({
  client,
  container,
  onApproved = null,
  botUsername = BOT_USERNAME,
  pollIntervalMs = POLL_INTERVAL_MS,
}) {
  const state = initialState();
  const flags = { cancelled: false };
  let recorder = null;
  // Последняя отправка — чтобы «Повторить» мог переотправить её без записи заново.
  let lastResult = null;

  const ctx = {
    client,
    state,
    pause: (ms) => new Promise((resolve) => setTimeout(resolve, ms)),
    pollIntervalMs,
    getRecorder: () => recorder,
    setRecorder: (next) => {
      recorder = next;
    },
    isCancelled: () => flags.cancelled,
    setCancelled: (value) => {
      flags.cancelled = value;
    },
    render,
    failWith,
    now: () => Date.now(),
    stageSince: null,
    getLastResult: () => lastResult,
    setLastResult: (result) => {
      lastResult = result;
    },
    clearLastResult: () => {
      lastResult = null;
    },
  };

  const handlers = {
    onStart: () => startRecording(ctx),
    onStop: () => stopRecording(ctx),
    onCancel: () => cancelRecording(ctx),
    onConfirm: () => confirmTask(ctx),
    onEdit: () => editFields(ctx),
    onCancelConfirm: () => cancelConfirm(ctx),
    onClearError: () => {
      state.error = null;
      render();
    },
    onRetry: () => {
      // Ошибка разбора: запись осталась в памяти — отправляем её заново.
      // Если записи нет, возвращаемся в простое.
      const saved = ctx.getLastResult();
      if (!saved) {
        reset();
        return;
      }
      flags.cancelled = false;
      uploadRecord(ctx, saved);
    },
    onEditInput: (event) => {
      state.editText = event.target.value;
    },
    onReset: () => reset(),
  };

  function failWith(error) {
    state.phase = 'failed';
    state.error = error;
    render();
  }

  function render() {
    if (!isRecordSupported()) {
      mount(container, botFallbackView(botUsername));
      return;
    }
    mount(container, viewForPhase(state, handlers, { onApproved, botUsername }));
  }

  function reset() {
    flags.cancelled = true;
    recorder?.cancel();
    recorder = null;
    lastResult = null;
    Object.assign(state, initialState());
    flags.cancelled = false;
    render();
  }

  // Тик таймера этапов: текст `.processing-elapsed` обновляется прямо в DOM,
  // без перерисовки экрана — спиннер не перезапускается.
  const elapsedTimer = setInterval(() => {
    if (!['uploading', 'recognizing', 'parsing'].includes(state.phase)) {
      return;
    }
    const startedAt = state.processingStartedAt ?? Date.now();
    state.elapsedSec = Math.floor((Date.now() - startedAt) / 1000);
    const node = container.querySelector('.processing-elapsed');
    if (node) {
      node.textContent = `Уже идёт ${state.elapsedSec} с…`;
    }
  }, 500);
  // Не должен удерживать процесс Node (тесты): в браузере unref нет — no-op.
  elapsedTimer?.unref?.();

  // `reset` не пересоздаёт таймер — он сам гаснет, пока фазы не обрабатываемы.

  /**
   * Принять готовую запись, сделанную жестами кнопки «+» (R6), и прогнать её
   * уже существующим потоком: upload → опрос → подтверждение.
   *
   * @param {{blob: Blob, mimeType: string, seconds: number}} result
   */
  async function feedRecording(result) {
    flags.cancelled = false;
    recorder?.cancel();
    recorder = null;
    Object.assign(state, initialState());
    await uploadRecord(ctx, result);
  }

  return {
    /** Показать экран. */
    async mount() {
      flags.cancelled = false;
      // Локальная отладка: `?voiceJob=<id>` открывает идущий разбор (см.
      // `devJobFromLocation`) — так проверяется экран подтверждения без микрофона.
      const devJob = devJobFromLocation();
      if (!devJob) {
        render();
        return;
      }
      state.jobId = devJob;
      state.phase = 'recognizing';
      state.jobStatus = 'pending';
      state.processingStartedAt = Date.now();
      ctx.stageSince = state.processingStartedAt;
      render();
      await pollJob(ctx, devJob);
    },
    reset,
    feedRecording,
  };
}
