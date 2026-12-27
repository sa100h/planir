// Чистая логика экрана «Голос» (вынесена из конструктора — карта t_5c4354b1).
//
// Здесь нет DOM и нет клиента API: только решения. Каждая функция — чистая,
// поэтому её можно покрыть юнит-тестом в Node без поддельного `document`.
// Отрисовка — `views.js`, связывание с API — `index.js`.

/** Как часто спрашиваем состояние разбора. */
export const POLL_INTERVAL_MS = 800;

/**
 * Сколько раз спрашиваем, прежде чем сдаться (≈5 минут при 0.8 с интервале).
 * Холодный LLM — до ~143 с, так что 2-минутный предел вызывал фантомную ошибку.
 */
export const POLL_ATTEMPTS = 375;

/** Предел опроса разбора, мс — единственный источник «сколько ждём». */
export const PARSE_TIMEOUT_MS = POLL_ATTEMPTS * POLL_INTERVAL_MS;

/** Минут в пределе опроса, для сообщений человеку. */
export const PARSE_TIMEOUT_MIN = Math.round(PARSE_TIMEOUT_MS / 60_000);

/** Минимальная длительность этапа: состояния не мелькают быстрее этой. */
export const MIN_STAGE_MS = 300;

/** Сколько подряд ответов `unknown` считаем «задачи разбора нет». */
export const UNKNOWN_ATTEMPTS = 5;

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

/** Расширение файла по MIME: серверу важен MIME, но имя читаемо. */
export function extensionFor(mimeType) {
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
export function clock(seconds) {
  const safe = Math.max(0, Math.floor(Number(seconds) || 0));
  const minutes = Math.floor(safe / 60);
  return `${minutes}:${String(safe % 60).padStart(2, '0')}`;
}

/** Проценты уверенности распознавания: 0.91 → «91 %». */
export function confidenceText(value) {
  const number = Number(value);
  if (!Number.isFinite(number)) {
    return null;
  }
  const percent = number <= 1 ? number * 100 : number;
  return `${Math.round(percent)} %`;
}

/**
 * Строки экрана подтверждения: подпись → значение.
 *
 * @param {object|null} fields поля, извлечённые из записи.
 * @param {{formatFull: Function, priorityLabel: Function}} format зависимости
 *   форматирования (передаются снаружи, чтобы функция осталась проверяемой).
 * @returns {Array<{label: string, value: string}>}
 */
export function confirmRows(fields, { formatFull, priorityLabel }) {
  const source = fields ?? {};
  const tags = Array.isArray(source.tags) ? source.tags : [];
  const rows = [
    { label: 'Заголовок', value: String(source.title ?? '—') },
    { label: 'Срок', value: source.due_at ? formatFull(source.due_at, source.due_has_time !== false) : 'без срока' },
    {
      label: 'Напомнить',
      value: source.remind_at ? formatFull(source.remind_at) : 'по настройкам профиля',
    },
    { label: 'Приоритет', value: priorityLabel(source.priority ?? 1) },
    { label: 'Теги', value: tags.length > 0 ? tags.map((tag) => `#${tag}`).join(' ') : 'нет' },
  ];
  const confidence = confidenceText(source.confidence);
  if (confidence) {
    rows.push({ label: 'Уверенность разбора', value: confidence });
  }
  if (source.transcript) {
    rows.push({ label: 'Распознано', value: String(source.transcript) });
  }
  return rows;
}

/** Сколько попыток правки осталось по ответу `POST /confirmations/{id}/fields`. */
export function editAttemptsLeft(result, current = null) {
  const limit = result?.limit;
  const attempt = result?.attempt;
  if (!Number.isFinite(limit) || !Number.isFinite(attempt)) {
    return current;
  }
  return Math.max(0, limit - attempt);
}

/** Ошибки экрана — собираются здесь, чтобы тексты не разъезжались. */
export const voiceErrors = {
  noJob: () => ({
    status: 0,
    code: 'no_job',
    message: 'Сервер не вернул идентификатор загрузки.',
  }),
  notFound: () => ({
    status: 0,
    code: 'not_found',
    message: 'Разбор с таким идентификатором не найден. Запишите задачу заново.',
  }),
  expired: () => ({
    status: 0,
    code: 'expired',
    message: 'Разбор закончился, но подтверждение уже не активно (оно живёт 30 минут). Запишите задачу заново.',
  }),
  timeout: () => ({
    status: 0,
    code: 'timeout',
    message: `Разбор идёт дольше ${PARSE_TIMEOUT_MIN} минут. Попробуйте позже или отправьте голосовое боту.`,
  }),
  editLimit: () => ({
    status: 409,
    code: 'edit_limit',
    message: 'Попытки правки исчерпаны — подтвердите задачу или отмените её.',
  }),
  microphone: (error) => ({
    status: 0,
    code: 'microphone',
    message: 'Не удалось получить доступ к микрофону. Проверьте разрешение в настройках клиента.',
    cause: error ?? null,
  }),
  stt: (reason) => ({
    status: 0,
    code: 'stt_failed',
    // Человеку — понятная фраза с подсказкой, что делать; служебную цепочку
    // сервера показываем отдельной строкой (см. `failedView`).
    userMessage: sttFailureText(reason),
    message: reason ? `Распознавание не удалось: ${reason}` : 'Распознавание не удалось.',
  }),
};

/**
 * Что делать с ответом опроса `GET /voice/jobs/{id}`.
 *
 * Чистое решение вместо ветвлений внутри цикла: цикл в `index.js` только
 * применяет результат. `unknown` — задачи ещё нет (или её идентификатор не
 * наш); ждать её две минуты бессмысленно, поэтому сдаёмся после
 * `UNKNOWN_ATTEMPTS` подряд.
 *
 * @param {{status?: string|null, pendingId?: string|null, error?: string|null,
 *   unknownStreak: number}} payload состояние разбора и текущая серия `unknown`.
 * @returns {{kind: 'wait'|'confirm'|'failed', streak?: number, error?: object}}
 */
export function pollOutcome({ status = 'unknown', pendingId = null, error = null, unknownStreak = 0 }) {
  if (status === 'done') {
    return pendingId ? { kind: 'confirm' } : { kind: 'failed', error: voiceErrors.expired() };
  }
  if (status === 'failed') {
    return { kind: 'failed', error: voiceErrors.stt(error) };
  }
  if (status === 'unknown') {
    const streak = unknownStreak + 1;
    if (streak >= UNKNOWN_ATTEMPTS) {
      return { kind: 'failed', error: voiceErrors.notFound() };
    }
    return { kind: 'wait', streak };
  }
  return { kind: 'wait', streak: 0 };
}

/** Начальное состояние экрана (и то, к чему возвращает `reset`). */
export function initialState() {
  return {
    phase: 'idle',
    seconds: 0,
    size: 0,
    jobId: null,
    elapsedSec: 0,
    processingStartedAt: null,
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
}

/** Текст большой подсказки на экране простоя. */
export function idleHint(maxSecs, seconds = 0) {
  return `Нажмите «Начать запись» и назовите задачу. До ${Math.round(maxSecs / 60)} минут.`;
}

/** Пора предупреждать о приближении к пределу записи? */
export function isNearLimit(seconds, warningAtSecs) {
  return seconds >= warningAtSecs;
}

/**
 * Машина состояний этапов разбора голосового (ТЗ 0.3.0-7, пункт 5).
 *
 * Состояния: `idle → recording → uploading → recognizing → parsing → done`,
 * с откатом в `failed → retry → uploading`. Переход зафиксирован таблицей,
 * не строками в коде: тест обходит все переходы и проверяет запрещённые.
 *
 * События:
 *  - `start` — начать запись;
 *  - `send` — остановить запись и начать загрузку;
 *  - `upload-ok` — сервер принял загрузку (задание создано);
 *  - `transcript` — появились поля с транскриптом (разбор идёт);
 *  - `done` — разбор завершён (подтверждение доступно);
 *  - `error` — ошибка (upload либо polling);
 *  - `retry` — повторить разбор;
 *  - `cancel` — отменить запись.
 */
export const STAGE_TRANSITIONS = {
  'idle:start': 'recording',
  'idle:send': 'uploading',
  'recording:send': 'uploading',
  'recording:cancel': 'idle',
  'uploading:upload-ok': 'recognizing',
  'uploading:error': 'failed',
  'recognizing:transcript': 'parsing',
  'recognizing:done': 'done',
  'parsing:done': 'done',
  'recognizing:error': 'failed',
  'parsing:error': 'failed',
  'recognizing:timeout': 'failed',
  'parsing:timeout': 'failed',
  'failed:retry': 'uploading',
};

/** Обрабатываемые фазы (экран «Разбор», спиннер и таймер). */
export const PROCESSING_STAGES = ['uploading', 'recognizing', 'parsing'];

/** Следующее состояние по событию; null — переход запрещён. */
export function nextStage(current, event) {
  return STAGE_TRANSITIONS[`${current}:${event}`] ?? null;
}

/** Экран «Голос» не может переключиться раньше, чем за MIN_STAGE_MS. */
export function stageHoldMs(now, stageSince, minMs = MIN_STAGE_MS) {
  const elapsed = Math.max(0, now - stageSince);
  return Math.max(0, minMs - elapsed);
}

/** Текст этапа для экрана прогресса. */
export function stageText(phase, { size = 0 } = {}) {
  switch (phase) {
    case 'recording':
      return 'Слушаю…';
    case 'uploading':
      return `Отправляю запись (${Math.round(size / 1024)} КБ)…`;
    case 'recognizing':
      return 'Распознаю речь…';
    case 'parsing':
      return 'Разбираю задачу…';
    default:
      return 'Обрабатываю…';
  }
}

/**
 * Этап по ответу опроса. Транскрипт появляется в `fields` — это и есть
 * «распознаю речь» → «разбираю задачу».
 */
export function stageForPayload({ status = 'unknown', transcript = null } = {}) {
  if (status === 'done') {
    return 'parsing'; // холд ≥ MIN_STAGE_MS перед подтверждением
  }
  if (transcript) {
    return 'parsing';
  }
  return 'recognizing';
}

/** Подпись счётчика оставшихся попыток правки. */
export function attemptsHint(attemptsLeft) {
  if (attemptsLeft === null || attemptsLeft === undefined) {
    return null;
  }
  return attemptsLeft > 0
    ? `Попыток правки осталось: ${attemptsLeft}.`
    : 'Попытки правки исчерпаны — подтвердите или отмените.';
}
