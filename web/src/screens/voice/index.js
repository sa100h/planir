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
// получает запасной путь: тот же разбор делает бот, если отправить ему голосовое
// прямо в чат. Ссылка на бота берётся из `VITE_BOT_USERNAME` — при сборке без неё
// показываем подсказку без ссылки, а не «мёртвую» кнопку.

import { el, formatFull, mount } from '../../components/dom.js';
import { errorBlock } from '../../components/states.js';
import { priorityLabel } from '../../components/statuses.js';
import {
  createRecorder,
  isRecordSupported,
  MAX_DURATION_SECS,
  microphoneErrorText,
  WARNING_AT_SECS,
} from './recorder.js';

/** Как часто спрашиваем состояние разбора. */
const POLL_INTERVAL_MS = 2_000;

/** Сколько раз спрашиваем, прежде чем сдаться (≈2 минуты). */
const POLL_ATTEMPTS = 60;

/** Имя бота для запасного пути (`https://t.me/<имя>`), задаётся при сборке. */
const BOT_USERNAME = (import.meta.env?.VITE_BOT_USERNAME ?? '').trim();

/** Сколько подряд ответов `unknown` считаем «задачи разбора нет». */
const UNKNOWN_ATTEMPTS = 5;

/**
 * Перевести причину отказа разбора на понятный язык.
 *
 * Сервер отдаёт служебную цепочку («постоянный отказ обработчика: перманентная
 * ошибка STT: провайдер вернул пустой транскрипт») — человеку она ничего не
 * объясняет и не подсказывает, что делать дальше. Известные случаи переводим, а
 * исходный текст остаётся на экране отдельной строкой «техническая причина».
 *
 * @param {string|null|undefined} reason причина из `GET /api/v1/voice/jobs/{id}`.
 * @returns {string} фраза для человека.
 */
export function sttFailureText(reason) {
  const raw = String(reason ?? '').trim();
  if (/пуст(ой|ая|ую)\s+(транскрипт|запись)/i.test(raw)) {
    return 'В записи не распознана речь. Проверьте микрофон и запишите задачу ещё раз — ближе к микрофону и без лишнего шума.';
  }
  if (/коротк|too short/i.test(raw)) {
    return 'Запись слишком короткая. Скажите фразу целиком: «напомни позвонить маме завтра в шесть».';
  }
  if (/недоступ|таймаут|timeout|соединени|unavailable/i.test(raw)) {
    return 'Сервис распознавания не ответил. Попробуйте ещё раз через минуту или отправьте голосовое боту.';
  }
  return 'Запись не удалось разобрать. Попробуйте ещё раз или отправьте голосовое боту.';
}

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

/** Расширение файла по MIME: серверу важен MIME, но имя читаемо. */
function extensionFor(mimeType) {
  const map = {
    'audio/webm': 'webm',
    'audio/ogg': 'ogg',
    'audio/mp4': 'm4a',
    'audio/x-m4a': 'm4a',
    'audio/mpeg': 'mp3',
    'audio/wav': 'wav',
  };
  return map[mimeType] ?? 'webm';
}

/** Секунды в «1:05» — для секундомера записи. */
function clock(seconds) {
  const safe = Math.max(0, Math.floor(seconds));
  const minutes = Math.floor(safe / 60);
  return `${minutes}:${String(safe % 60).padStart(2, '0')}`;
}

/** Проценты уверенности распознавания: 0.91 → «91 %». */
function confidenceText(value) {
  const number = Number(value);
  if (!Number.isFinite(number)) {
    return null;
  }
  const percent = number <= 1 ? number * 100 : number;
  return `${Math.round(percent)} %`;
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
 * @returns {{mount: () => Promise<void>, reset: () => void}}
 */
export function createVoiceScreen({
  client,
  container,
  onApproved = null,
  botUsername = BOT_USERNAME,
  pollIntervalMs = POLL_INTERVAL_MS,
}) {
  const state = {
    phase: 'idle',
    seconds: 0,
    size: 0,
    jobId: null,
    jobStatus: null,
    pendingId: null,
    fields: null,
    attemptsLeft: null,
    editText: '',
    error: null,
    hint: null,
    created: null,
    busy: false,
  };

  const supported = isRecordSupported();
  let recorder = null;
  let cancelled = false;

  const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

  // ── отрисовка ────────────────────────────────────────────────────────────

  function botFallback() {
    const children = [
      el('h2', { className: 'screen-title', text: 'Голосовая задача' }),
      el('p', {
        className: 'state-hint',
        text: 'В этом клиенте запись из Mini App недоступна. Отправьте голосовое сообщение прямо в чат с ботом — разбор и подтверждение придут там же.',
      }),
    ];
    if (botUsername) {
      children.push(
        el('a', {
          className: 'button button-primary',
          text: 'Открыть бота',
          attrs: { href: `https://t.me/${botUsername}`, target: '_blank', rel: 'noopener' },
        }),
      );
    } else {
      children.push(
        el('p', {
          className: 'state-hint',
          text: 'Откройте чат с ботом и отправьте голосовое сообщение.',
        }),
      );
    }
    return el('div', { className: 'screen', children });
  }

  function idleView() {
    return el('div', {
      className: 'screen',
      children: [
        el('h2', { className: 'screen-title', text: 'Голосовая задача' }),
        state.hint ? el('p', { className: 'state-hint', text: state.hint }) : null,
        el('p', {
          className: 'state-hint',
          text: `Нажмите «Начать запись» и назовите задачу. До ${Math.round(MAX_DURATION_SECS / 60)} минут.`,
        }),
        state.error
          ? errorBlock(state.error, { title: 'Запись не началась', onRetry: () => { state.error = null; render(); } })
          : null,
        el('button', {
          className: 'button button-primary button-record',
          text: 'Начать запись',
          attrs: { type: 'button' },
          on: { click: () => startRecording() },
        }),
      ].filter(Boolean),
    });
  }

  function recordingView() {
    const nearLimit = state.seconds >= WARNING_AT_SECS;
    return el('div', {
      className: 'screen',
      children: [
        el('h2', { className: 'screen-title', text: 'Запись' }),
        el('p', { className: 'recorder-timer', text: clock(state.seconds) }),
        nearLimit
          ? el('p', {
              className: 'state-hint state-warn',
              text: `Осталось ${clock(MAX_DURATION_SECS - state.seconds)} — запись остановится сама.`,
            })
          : null,
        el('div', {
          className: 'actions',
          children: [
            el('button', {
              className: 'button button-primary',
              text: 'Остановить и разобрать',
              attrs: { type: 'button' },
              on: { click: () => stopRecording() },
            }),
            el('button', {
              className: 'button button-ghost',
              text: 'Отменить',
              attrs: { type: 'button' },
              on: { click: () => cancelRecording() },
            }),
          ],
        }),
      ].filter(Boolean),
    });
  }

  function progressView() {
    const texts = {
      uploading: `Загружаю запись (${Math.round(state.size / 1024)} КБ)…`,
      processing: state.jobStatus === 'running' ? 'Распознаю запись…' : 'Разбор в очереди…',
    };
    return el('div', {
      className: 'screen',
      children: [
        el('h2', { className: 'screen-title', text: 'Голосовая задача' }),
        el('p', { className: 'state-hint', text: texts[state.phase] ?? 'Обрабатываю…' }),
        el('p', { className: 'state-hint', text: 'Можно не закрывать экран — обычно это занимает несколько секунд.' }),
      ],
    });
  }

  function fieldRow(label, value) {
    return el('div', {
      className: 'field',
      children: [
        el('span', { className: 'field-label', text: label }),
        el('span', { className: 'field-value', text: value }),
      ],
    });
  }

  function confirmView() {
    const fields = state.fields ?? {};
    const confidence = confidenceText(fields.confidence);
    const tags = Array.isArray(fields.tags) ? fields.tags : [];
    return el('div', {
      className: 'screen',
      children: [
        el('h2', { className: 'screen-title', text: 'Проверьте задачу' }),
        state.error ? errorBlock(state.error, { title: 'Не удалось подтвердить' }) : null,
        fieldRow('Заголовок', String(fields.title ?? '—')),
        fieldRow('Срок', fields.due_at ? formatFull(fields.due_at) : 'без срока'),
        fieldRow('Напомнить', fields.remind_at ? formatFull(fields.remind_at) : 'по настройкам профиля'),
        fieldRow('Приоритет', priorityLabel(fields.priority ?? 1)),
        fieldRow('Теги', tags.length > 0 ? tags.map((tag) => `#${tag}`).join(' ') : 'нет'),
        confidence ? fieldRow('Уверенность разбора', confidence) : null,
        fields.transcript
          ? fieldRow('Распознано', String(fields.transcript))
          : null,
        el('div', {
          className: 'field',
          children: [
            el('span', { className: 'field-label', text: 'Изменить формулировку' }),
            el('textarea', {
              className: 'input input-area',
              attrs: { name: 'edit', rows: '3', placeholder: 'Скажите иначе: «завтра в 10 позвонить маме»' },
              text: state.editText,
              on: { input: (event) => { state.editText = event.target.value; } },
            }),
            state.attemptsLeft !== null
              ? el('span', {
                  className: 'state-hint',
                  text: state.attemptsLeft > 0
                    ? `Попыток правки осталось: ${state.attemptsLeft}.`
                    : 'Попытки правки исчерпаны — подтвердите или отмените.',
                })
              : null,
          ].filter(Boolean),
        }),
        el('div', {
          className: 'actions',
          children: [
            el('button', {
              className: 'button button-primary',
              text: state.busy ? 'Создаю…' : 'Подтвердить',
              attrs: { type: 'button', disabled: state.busy ? 'disabled' : null },
              on: { click: () => confirmTask() },
            }),
            el('button', {
              className: 'button',
              text: 'Пересчитать',
              attrs: {
                type: 'button',
                disabled: state.busy || state.attemptsLeft === 0 ? 'disabled' : null,
              },
              on: { click: () => editFields() },
            }),
            el('button', {
              className: 'button button-ghost',
              text: 'Отменить',
              attrs: { type: 'button' },
              on: { click: () => cancelConfirm() },
            }),
          ],
        }),
      ].filter(Boolean),
    });
  }

  function createdView() {
    return el('div', {
      className: 'screen',
      children: [
        el('h2', { className: 'screen-title', text: 'Задача создана' }),
        el('p', { className: 'state-hint', text: String(state.created?.title ?? '') }),
        state.created?.calendarSync
          ? el('p', { className: 'state-hint', text: 'Отправлена в календарь.' })
          : null,
        el('div', {
          className: 'actions',
          children: [
            el('button', {
              className: 'button',
              text: 'Записать ещё',
              attrs: { type: 'button' },
              on: { click: () => reset() },
            }),
            onApproved
              ? el('button', {
                  className: 'button button-ghost',
                  text: 'К списку',
                  attrs: { type: 'button' },
                  on: { click: () => onApproved() },
                })
              : null,
          ].filter(Boolean),
        }),
      ].filter(Boolean),
    });
  }

  function failedView() {
  return el('div', {
    className: 'screen',
    children: [
      el('h2', { className: 'screen-title', text: 'Не удалось разобрать' }),
      state.error ? errorBlock(state.error, { title: 'Что случилось', onRetry: () => reset() }) : null,
      state.error?.userMessage && state.error?.message
        ? el('p', {
            className: 'state-hint',
            text: `Техническая причина: ${state.error.message}`,
          })
        : null,
        botUsername
          ? el('a', {
              className: 'button',
              text: 'Отправить голосовое боту',
              attrs: { href: `https://t.me/${botUsername}`, target: '_blank', rel: 'noopener' },
            })
          : null,
      ].filter(Boolean),
    });
  }

  function render() {
    if (!supported) {
      mount(container, botFallback());
      return;
    }
    const byPhase = {
      idle: idleView,
      recording: recordingView,
      uploading: progressView,
      processing: progressView,
      confirm: confirmView,
      created: createdView,
      failed: failedView,
    };
    mount(container, (byPhase[state.phase] ?? idleView)());
  }

  // ── запись ───────────────────────────────────────────────────────────────

  async function startRecording() {
    state.error = null;
    state.hint = null;
    cancelled = false;
    recorder = createRecorder({
      onTick: (seconds) => {
        state.seconds = seconds;
        render();
      },
      onAutoStop: (result) => {
        // Предел 15 минут: сервер такую запись отвергнет (422), поэтому
        // отправляем то, что успели, — это честнее, чем потерять диктовку.
        upload(result);
      },
    });
    try {
      await recorder.start();
      state.phase = 'recording';
      state.seconds = 0;
      render();
    } catch (error) {
      recorder = null;
      state.error = {
        status: 0,
        code: 'microphone',
        message: microphoneErrorText(error),
      };
      state.phase = 'idle';
      render();
    }
  }

  async function stopRecording() {
    if (!recorder) {
      return;
    }
    const result = await recorder.stop();
    recorder = null;
    await upload(result);
  }

  function cancelRecording() {
    recorder?.cancel();
    recorder = null;
    state.seconds = 0;
    state.phase = 'idle';
    state.hint = 'Запись отменена.';
    render();
  }

  // ── загрузка и разбор ────────────────────────────────────────────────────

  async function upload(result) {
    if (cancelled) {
      return;
    }
    state.phase = 'uploading';
    state.size = result.blob.size;
    state.seconds = 0;
    render();

    const form = new FormData();
    form.append('file', result.blob, `voice.${extensionFor(result.mimeType)}`);
    form.append('duration', String(Math.max(1, Math.round(result.seconds))));
    form.append('mimeType', result.mimeType);
    form.append('fileName', `voice.${extensionFor(result.mimeType)}`);

    let job;
    try {
      job = await client.upload('/voice', form);
    } catch (error) {
      state.phase = 'failed';
      state.error = error;
      render();
      return;
    }

    state.jobId = job?.id ?? null;
    state.phase = 'processing';
    state.jobStatus = 'pending';
    render();
    await pollJob(state.jobId);
  }

  async function pollJob(jobId) {
    if (!jobId) {
      state.phase = 'failed';
      state.error = { status: 0, code: 'no_job', message: 'Сервер не вернул идентификатор загрузки.' };
      render();
      return;
    }
    let unknownStreak = 0;
    for (let attempt = 0; attempt < POLL_ATTEMPTS; attempt += 1) {
      if (cancelled) {
        return;
      }
      await pause(pollIntervalMs);
      let statePayload;
      try {
        statePayload = await client.get(`/voice/jobs/${jobId}`);
      } catch (error) {
        state.phase = 'failed';
        state.error = error;
        render();
        return;
      }

      state.jobStatus = statePayload?.status ?? 'unknown';
      // `unknown` — задачи ещё нет (или её идентификатор не наш). Ждать её две
      // минуты бессмысленно: сервер отвечает так и на чужой идентификатор.
      if (state.jobStatus === 'unknown') {
        unknownStreak += 1;
        if (unknownStreak >= UNKNOWN_ATTEMPTS) {
          state.phase = 'failed';
          state.error = {
            status: 0,
            code: 'not_found',
            message: 'Разбор с таким идентификатором не найден. Запишите задачу заново.',
          };
          render();
          return;
        }
      } else {
        unknownStreak = 0;
      }
      if (statePayload?.status === 'done') {
        if (statePayload.pendingId) {
          state.pendingId = statePayload.pendingId;
          state.fields = statePayload.fields ?? {};
          state.editText = String(statePayload.fields?.transcript ?? '');
          state.attemptsLeft = null;
          state.phase = 'confirm';
          render();
        } else {
          state.phase = 'failed';
          state.error = {
            status: 0,
            code: 'expired',
            message: 'Разбор закончился, но подтверждение уже не активно (оно живёт 30 минут). Запишите задачу заново.',
          };
          render();
        }
        return;
      }
      if (statePayload?.status === 'failed') {
        state.phase = 'failed';
        const reason = statePayload.error ?? null;
        state.error = {
          status: 0,
          code: 'stt_failed',
          // Человеку — понятная фраза с подсказкой, что делать; служебную
          // цепочку сервера показываем отдельной строкой (см. `failedView`).
          userMessage: sttFailureText(reason),
          message: reason ? `Распознавание не удалось: ${reason}` : 'Распознавание не удалось.',
        };
        render();
        return;
      }
      state.phase = 'processing';
      render();
    }

    state.phase = 'failed';
    state.error = {
      status: 0,
      code: 'timeout',
      message: 'Разбор идёт дольше двух минут. Попробуйте позже или отправьте голосовое боту.',
    };
    render();
  }

  // ── подтверждение ────────────────────────────────────────────────────────

  async function confirmTask() {
    if (state.busy || !state.pendingId) {
      return;
    }
    state.busy = true;
    state.error = null;
    render();
    try {
      const result = await client.post(`/confirmations/${state.pendingId}/confirm`);
      state.created = { taskId: result?.taskId, title: state.fields?.title, calendarSync: result?.calendarSync };
      state.phase = 'created';
    } catch (error) {
      state.error = error;
    }
    state.busy = false;
    render();
  }

  async function editFields() {
    const text = state.editText.trim();
    if (state.busy || !state.pendingId || !text) {
      return;
    }
    state.busy = true;
    state.error = null;
    render();
    try {
      const result = await client.post(`/confirmations/${state.pendingId}/fields`, { text });
      state.fields = result?.fields ?? state.fields;
      state.attemptsLeft = Number.isFinite(result?.limit) && Number.isFinite(result?.attempt)
        ? Math.max(0, result.limit - result.attempt)
        : state.attemptsLeft;
      state.editText = String(result?.fields?.transcript ?? text);
    } catch (error) {
      if (error.status === 409) {
        state.attemptsLeft = 0;
        state.error = {
          status: 409,
          code: 'edit_limit',
          message: 'Попытки правки исчерпаны — подтвердите задачу или отмените её.',
        };
      } else {
        state.error = error;
      }
    }
    state.busy = false;
    render();
  }

  function cancelConfirm() {
    // Отмены на сервере нет: строка подтверждения просто истечёт по TTL (30 мин),
    // задача при этом не создаётся — говорим об этом честно.
    state.phase = 'idle';
    state.hint = 'Задача не создана. Подтверждение истечёт само через 30 минут.';
    state.pendingId = null;
    state.fields = null;
    render();
  }

  function reset() {
    cancelled = true;
    recorder?.cancel();
    recorder = null;
    Object.assign(state, {
      phase: 'idle',
      seconds: 0,
      size: 0,
      jobId: null,
      jobStatus: null,
      pendingId: null,
      fields: null,
      attemptsLeft: null,
      editText: '',
      error: null,
      hint: null,
      created: null,
      busy: false,
    });
    cancelled = false;
    render();
  }

  return {
    /** Показать экран. */
    async mount() {
      cancelled = false;
      // Локальная отладка: `?voiceJob=<id>` открывает идущий разбор (см.
      // `devJobFromLocation`) — так проверяется экран подтверждения без микрофона.
      const devJob = devJobFromLocation();
      if (devJob) {
        state.jobId = devJob;
        state.phase = 'processing';
        state.jobStatus = 'pending';
        render();
        await pollJob(devJob);
        return;
      }
      render();
    },
    reset,
  };
}
