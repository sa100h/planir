// API-клиент Mini App «Планир» (P7-T1).
//
// Задача — один безопасный путь к серверу для всех экранов (P7-T2…P7-T4) и
// единая обработка отказов. Решения, зафиксированные здесь:
//
//  * **Заголовок `x-telegram-init-data`.** Именно так читает `initData` сервер
//    (`src/auth/extractor.rs::INIT_DATA_HEADER`, карта P1-T2). ТЗ (§ «Доставка
//    токена в запрос») и декомпозиция упоминают `Authorization: …` — расхождение
//    известно и записано в отчёте карты: клиент обязан слать то, что принимает
//    сервер, иначе требование «запрос с валидным initData доходит» невыполнимо.
//
//  * **`initData` не попадает никуда, кроме заголовка.** Ни в URL, ни в тело, ни
//    в текст ошибки, ни в лог. Поэтому сообщения об отказах печатают код и
//    сообщение сервера, но не сам заголовок.
//
//  * **401 — не повод крутить повтор.** Просроченный `auth_date` (TTL 1 час) не
//    «исправится» вторым запросом: клиент один раз зовёт `onUnauthorized`
//    (экраны перезапросят `initData`/перечитают Mini App) и отдаёт ошибку наверх.
//
//  * **Формат ошибок сервера** (`src/error.rs::IntoResponse`):
//    `{"error":{"code","message"}}` плюс `error.fields` для 422 и
//    `error.consentUrl` для 403; у 429 срок ждать приходит заголовком
//    `Retry-After` в секундах — клиент читает и заголовок, и тело.

/** Заголовок с сырым `initData` — контракт сервера (P1-T2). */
export const INIT_DATA_HEADER = 'x-telegram-init-data';

/** Префикс Mini App API: маршруты объявлены полными путями (`/api/v1/...`). */
export const DEFAULT_BASE_URL = '/api/v1';

/** Сколько ждём ответа по умолчанию. */
export const DEFAULT_TIMEOUT_MS = 15_000;

/**
 * Сколько ждём ответа на загрузку аудио.
 *
 * Отдельный предел: до 50 МБ по мобильной сети не укладываются в 15 с, а
 * таймаут здесь означал бы «запись потеряна» — человеку пришлось бы диктовать
 * заново.
 */
export const DEFAULT_UPLOAD_TIMEOUT_MS = 120_000;

/**
 * Отказ API: HTTP-код, машинный код сервера и подсказки для интерфейса.
 */
export class ApiError extends Error {
  /**
   * @param {object} init
   * @param {number} init.status HTTP-код (0 — запрос не дошёл).
   * @param {string} init.code машинный код (`error.code` сервера или локальный).
   * @param {string} init.message человекочитаемое сообщение.
   * @param {Record<string, string>|null} [init.fields] причины отказа по полям (422).
   * @param {string|null} [init.consentUrl] ссылка на политику (403).
   * @param {number|null} [init.retryAfter] секунды до повтора (429).
   */
  constructor({ status, code, message, fields = null, consentUrl = null, retryAfter = null }) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.code = code;
    this.fields = fields;
    this.consentUrl = consentUrl;
    this.retryAfter = retryAfter;
  }

  /** Нужна повторная авторизация (нет или протух `initData`). */
  get needsReauth() {
    return this.status === 401;
  }

  /** Нужно согласие на обработку данных: показать политику по `consentUrl`. */
  get needsConsent() {
    return this.status === 403;
  }

  /** Слишком много запросов: показать «повторить через N с» (`retryAfter`). */
  get isRateLimited() {
    return this.status === 429;
  }

  /** Поля отклонены валидацией — `fields` годятся для разметки формы. */
  get isValidation() {
    return this.status === 422;
  }

  /** Сервер неисправен/не готов — повтор возможен, но не мгновенно. */
  get isServerFault() {
    return this.status >= 500;
  }

  /** Что показать человеку: текст сервера, иначе — разбор по коду/состоянию. */
  get userMessage() {
    if (this.message) {
      return this.message;
    }
    if (this.isRateLimited) {
      return `Слишком много запросов. Повторите через ${this.retryAfter ?? '—'} с.`;
    }
    if (this.needsReauth) {
      return 'Сессия Mini App недействительна: откройте приложение заново.';
    }
    if (this.status === 0) {
      return 'Сервер недоступен: проверьте соединение.';
    }
    return 'Не удалось выполнить запрос.';
  }
}

/** Разобрать `Retry-After` (секунды) в число; `null` — заголовка нет/не разобран. */
function parseRetryAfter(value) {
  if (!value) {
    return null;
  }
  const seconds = Number.parseInt(value, 10);
  return Number.isFinite(seconds) && seconds >= 0 ? seconds : null;
}

/** Разобрать тело ошибки: JSON сервера, иначе — фоллбек по коду ответа. */
async function readError(response) {
  let payload = null;
  try {
    payload = await response.json();
  } catch {
    payload = null;
  }
  const error = payload?.error ?? {};
  return {
    status: response.status,
    code: typeof error.code === 'string' ? error.code : `http_${response.status}`,
    message: typeof error.message === 'string' ? error.message : '',
    fields: error.fields && typeof error.fields === 'object' ? error.fields : null,
    consentUrl: typeof error.consentUrl === 'string' ? error.consentUrl : null,
    retryAfter: parseRetryAfter(response.headers.get('retry-after')),
  };
}

/** Собрать URL с параметрами запроса (пустые значения не попадают в строку). */
function buildUrl(baseUrl, path, query) {
  const url = new URL(`${baseUrl}${path}`, globalThis.location?.origin ?? 'http://localhost');
  if (query) {
    for (const [key, value] of Object.entries(query)) {
      if (value === undefined || value === null || value === '') {
        continue;
      }
      url.searchParams.set(key, String(value));
    }
  }
  return url;
}

/**
 * Создать клиент API.
 *
 * @param {object} [options]
 * @param {string} [options.baseUrl] префикс API (`DEFAULT_BASE_URL`).
 * @param {() => (string|null)} [options.getInitData] откуда брать сырой `initData`
 *   (обычно `getInitData` из `./tma.js`).
 * @param {(error: ApiError) => void|Promise<void>} [options.onUnauthorized] что
 *   делать при 401 (перечитать `initData`, перезагрузить Mini App). Зовётся один
 *   раз на ответ; сам запрос не повторяется.
 * @param {typeof fetch} [options.fetchImpl] подмена `fetch` (испытания, SSR).
 * @param {number} [options.timeoutMs] предел ожидания ответа.
 * @param {number} [options.uploadTimeoutMs] предел ожидания загрузки файла.
 * @returns {{request: Function, get: Function, post: Function, put: Function,
 *   patch: Function, del: Function, upload: Function, baseUrl: string}}
 */
export function createApiClient({
  baseUrl = DEFAULT_BASE_URL,
  getInitData = () => null,
  onUnauthorized = null,
  fetchImpl = globalThis.fetch,
  timeoutMs = DEFAULT_TIMEOUT_MS,
  uploadTimeoutMs = DEFAULT_UPLOAD_TIMEOUT_MS,
} = {}) {
  if (typeof fetchImpl !== 'function') {
    throw new Error('createApiClient: нужен fetch (браузер или подмена в испытаниях)');
  }

  /**
   * Выполнить запрос к API.
   *
   * @param {string} method HTTP-метод.
   * @param {string} path путь относительно `baseUrl` (например `/tasks`).
   * @param {object} [options]
   * @param {object} [options.body] тело запроса (JSON).
   * @param {object} [options.query] параметры строки запроса.
   * @param {FormData} [options.form] тело `multipart/form-data` (`file`, `duration`…).
   * @param {AbortSignal} [options.signal] внешняя отмена.
   * @returns {Promise<any>} разобранный JSON (или `null` при пустом теле).
   * @throws {ApiError} любой отказ: HTTP, сеть, таймаут, не-JSON ответ.
   */
  async function request(method, path, { body, query, signal, form } = {}) {
    const url = buildUrl(baseUrl, path, query);
    const headers = { accept: 'application/json' };
    const initData = getInitData?.();
    if (initData) {
      headers[INIT_DATA_HEADER] = initData;
    }
    const init = { method, headers, credentials: 'omit', redirect: 'error' };
    if (form !== undefined) {
      // Границу `multipart/form-data` ставит браузер: заданный руками
      // `content-type` без boundary сервер разберёт как «multipart не читается».
      init.body = form;
    } else if (body !== undefined) {
      headers['content-type'] = 'application/json';
      init.body = JSON.stringify(body);
    }
    if (signal) {
      init.signal = signal;
    }

    const limit = form !== undefined ? uploadTimeoutMs : timeoutMs;
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), limit);
    if (!init.signal) {
      init.signal = controller.signal;
    }

    let response;
    try {
      response = await fetchImpl(url, init);
    } catch (cause) {
      const aborted = cause?.name === 'AbortError';
      throw new ApiError({
        status: 0,
        code: aborted ? 'timeout' : 'network_error',
        message: aborted
          ? `Сервер не ответил за ${Math.round(limit / 1000)} с.`
          : 'Сеть недоступна: запрос не дошёл до сервера.',
      });
    } finally {
      clearTimeout(timer);
    }

    if (!response.ok) {
      const error = await readError(response);
      const apiError = new ApiError(error);
      if (apiError.needsReauth && typeof onUnauthorized === 'function') {
        // Один вызов на отказ: повтор запроса — решение вызывающего кода, иначе
        // протухший `initData` превращается в цикл запросов.
        await onUnauthorized(apiError);
      }
      throw apiError;
    }

    if (response.status === 204 || response.headers.get('content-length') === '0') {
      return null;
    }
    const text = await response.text();
    if (!text) {
      return null;
    }
    try {
      return JSON.parse(text);
    } catch {
      throw new ApiError({
        status: response.status,
        code: 'invalid_json',
        message: 'Сервер вернул не JSON.',
      });
    }
  }

  return {
    request,
    baseUrl,
    get: (path, options) => request('GET', path, options),
    post: (path, body, options) => request('POST', path, { ...options, body }),
    put: (path, body, options) => request('PUT', path, { ...options, body }),
    patch: (path, body, options) => request('PATCH', path, { ...options, body }),
    del: (path, options) => request('DELETE', path, options),
    /** Загрузка файла: тело — `FormData`, Content-Type ставит браузер. */
    upload: (path, form, options) => request('POST', path, { ...options, form }),
    // ── Календарь и профиль (P7-T4) ──────────────────────────────────────────
    //
    // Все методы наследуют общую обработку отказов (`ApiError`). Клиенты экранов
    // (settings/…) реагируют на статусы напрямую: `401/403` —[`ApiError#needsReauth`]/
    // [`ApiError#needsConsent`], `409` — отключённое подключение, `422` — [`ApiError#isValidation`].
    /**
     * Подключить календарь (`POST /api/v1/calendars`), 201 + подключение.
     *
     * @param {object} value `{ provider, baseUrl, username, secret, folder? }`.
     * @returns {Promise<object>} подключение без секретов.
     */
    connectCalendar: (value) => {
      const body = {
        provider: value.provider,
        baseUrl: value.baseUrl,
        username: value.username,
        secret: value.secret,
        ...(value.folder ? { folder: value.folder } : {}),
      };
      return client.post('/calendars', body);
    },
    /**
     * Получить подключения пользователя (`GET /api/v1/calendars`), 200 + список.
     *
     * @returns {Promise<Array<object>|null>} массив подключений (пустой — `[]`).
     */
    listCalendars: async () => {
      const data = await client.get('/calendars');
      return data?.calendars ?? [];
    },
    /**
     * Поставить синхронизацию вручную (`POST /api/v1/calendars/{id}/sync`), 202.
     *
     * @param {string} id UUID подключения.
     * @returns {Promise<{jobId: string, queued: boolean}>}.
     */
    syncCalendar: (id) => client.post(`/calendars/${id}/sync`),
    /**
     * Отключить календарь (`DELETE /api/v1/calendars/{id}`), 202.
     *
     * @param {string} id UUID подключения.
     * @returns {Promise<{jobId: string, queued: boolean}>}.
     */
    deleteCalendar: (id) => client.del(`/calendars/${id}`),
    /** Получить профиль и настройки (`GET /api/v1/me`), 200. */
    getMe: () => client.get('/me'),
    /**
     * Обновить настройки (`PUT /api/v1/me`). Поля отправляются только если они
     * отличны от дефолта: пустое тело — валидный no-op (см. карту P5-T6).
     *
     * @param {object} value `{ reminderOffsetMin?, notifyEnabled? }`.
     * @returns {Promise<object>} обновлённый профиль.
     */
    updateMe: (value) => {
      const body = {};
      if (value.reminderOffsetMin !== undefined) {
        body.reminderOffsetMin = value.reminderOffsetMin;
      }
      if (value.notifyEnabled !== undefined) {
        body.notifyEnabled = value.notifyEnabled;
      }
      return client.put('/me', body);
    },
    /**
     * Удалить данные пользователя (`DELETE /api/v1/me`), 202 + `deletionId`.
     *
     * @returns {Promise<object|null>} тело ответа или `null` (204 / nothing_to_delete).
     */
    deleteMe: () => client.del('/me'),
  };
}
