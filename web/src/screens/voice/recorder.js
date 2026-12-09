// Запись голоса из Mini App (P7-T3).
//
// Тонкая обёртка над `getUserMedia` + `MediaRecorder`: экран не знает ни про
// треки, ни про таймслайсы, а получает готовый `Blob` с длительностью. Выбор MIME
// — только из белого списка сервера (`src/voice/intake.rs::ALLOWED_MIME_TYPES`),
// иначе загрузка вернёт 415 уже после того, как человек продиктовал.

/** Что сервер принимает (`ALLOWED_MIME_TYPES`). */
export const ALLOWED_MIME_TYPES = [
  'audio/ogg',
  'audio/mpeg',
  'audio/mp4',
  'audio/x-m4a',
  'audio/wav',
  'audio/webm',
];

/** Предел длительности записи (`MAX_DURATION_SECS`, 15 минут). */
export const MAX_DURATION_SECS = 15 * 60;

/** Момент, с которого предупреждаем о близком пределе (за минуту до конца). */
export const WARNING_AT_SECS = MAX_DURATION_SECS - 60;

/**
 * Доступна ли запись в этом клиенте.
 *
 * @returns {boolean}
 */
export function isRecordSupported() {
  return (
    typeof globalThis.MediaRecorder !== 'undefined' &&
    typeof globalThis.navigator?.mediaDevices?.getUserMedia === 'function'
  );
}

/**
 * Выбрать MIME для записи из белого списка сервера.
 *
 * Chrome/Android дают `audio/webm`, iOS/Safari — `audio/mp4`; кодеки указываем
 * как предпочтение, но проверяем через `isTypeSupported`, потому что список
 * поддержки в WebView отличается от настольного браузера.
 *
 * @returns {string|null} MIME или `null` — оставляем выбор браузеру.
 */
export function pickMimeType() {
  const candidates = [
    'audio/webm;codecs=opus',
    'audio/webm',
    'audio/ogg;codecs=opus',
    'audio/ogg',
    'audio/mp4',
    'audio/x-m4a',
    'audio/mpeg',
  ];
  if (typeof globalThis.MediaRecorder?.isTypeSupported !== 'function') {
    return null;
  }
  return candidates.find((type) => globalThis.MediaRecorder.isTypeSupported(type)) ?? null;
}

/** Человеческое объяснение отказа микрофона. */
export function microphoneErrorText(error) {
  const name = error?.name ?? '';
  if (name === 'NotAllowedError' || name === 'SecurityError') {
    return 'Доступ к микрофону запрещён. Разрешите его в настройках Telegram и попробуйте снова.';
  }
  if (name === 'NotFoundError' || name === 'OverconstrainedError') {
    return 'Микрофон не найден: запишите голосовое прямо в чате с ботом.';
  }
  if (name === 'NotReadableError') {
    return 'Микрофон занят другим приложением. Закройте его и попробуйте снова.';
  }
  return 'Не удалось начать запись. Попробуйте ещё раз или отправьте голосовое боту.';
}

/**
 * Создать записывающее устройство.
 *
 * @param {object} [options]
 * @param {(seconds: number) => void} [options.onTick] тик секундомера (раз в 0.5 с).
 * @param {(stream: MediaStream) => void} [options.onStream] поток только что
 *   пошёл в работу MediaRecorder (до первого `finish`/`stop`). Нужен жестам
 *   кнопки «+» (R6) для AnalyserNode над живым потоком.
 * @param {(result: {blob: Blob, mimeType: string, seconds: number}) => void} [options.onAutoStop]
 *   запись остановлена пределом длительности.
 * @returns {{start: Function, stop: Function, cancel: Function, seconds: Function,
 *   isActive: Function}}
 */
export function createRecorder({ onTick = null, onStream = null, onAutoStop = null } = {}) {
  let stream = null;
  let recorder = null;
  let chunks = [];
  let startedAt = 0;
  let timer = null;
  let mimeType = null;
  let stopped = false;

  function clearTimer() {
    if (timer !== null) {
      clearInterval(timer);
      timer = null;
    }
  }

  function releaseStream() {
    if (stream) {
      for (const track of stream.getTracks()) {
        track.stop();
      }
      stream = null;
    }
  }

  function seconds() {
    if (!startedAt) {
      return 0;
    }
    return Math.min(MAX_DURATION_SECS, Math.round((Date.now() - startedAt) / 1000));
  }

  async function start() {
    const picked = pickMimeType();
    mimeType = picked;
    stream = await globalThis.navigator.mediaDevices.getUserMedia({ audio: true });
    // Жесты кнопки «+» (R6) строят AnalyserNode поверх живого потока.
    onStream?.(stream);
    try {
      recorder = picked ? new globalThis.MediaRecorder(stream, { mimeType: picked }) : new globalThis.MediaRecorder(stream);
    } catch {
      // Браузер отказался от заявленного типа — пишем тем, что даёт сам.
      mimeType = null;
      recorder = new globalThis.MediaRecorder(stream);
    }
    chunks = [];
    stopped = false;
    recorder.addEventListener('dataavailable', (event) => {
      if (event.data && event.data.size > 0) {
        chunks.push(event.data);
      }
    });
    recorder.start(1000);
    startedAt = Date.now();
    timer = setInterval(() => {
      const passed = seconds();
      onTick?.(passed);
      if (passed >= MAX_DURATION_SECS && recorder?.state === 'recording') {
        // Предел сервера: останавливаем сами, чтобы запись не уехала как 422.
        const result = finish();
        onAutoStop?.(result);
      }
    }, 500);
    return { mimeType, maxSeconds: MAX_DURATION_SECS };
  }

  function finish() {
    const type = recorder?.mimeType || mimeType || 'audio/webm';
    const blob = new Blob(chunks, { type });
    const result = { blob, mimeType: type, seconds: seconds() };
    clearTimer();
    releaseStream();
    return result;
  }

  /** Остановить запись и получить данные. */
  function stop() {
    return new Promise((resolve) => {
      if (!recorder || stopped) {
        resolve(finish());
        return;
      }
      stopped = true;
      recorder.addEventListener('stop', () => resolve(finish()), { once: true });
      recorder.stop();
    });
  }

  /** Прервать запись без отправки. */
  function cancel() {
    stopped = true;
    clearTimer();
    try {
      if (recorder && recorder.state !== 'inactive') {
        recorder.stop();
      }
    } catch {
      // Уже остановлен — ничего не делаем.
    }
    releaseStream();
  }

  return {
    start,
    stop,
    cancel,
    seconds,
    isActive: () => recorder?.state === 'recording',
  };
}
