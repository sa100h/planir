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

/** Заголовок Bearer-токена устройства (PWA-вход, §3.3). */
export const DEVICE_TOKEN_HEADER = 'authorization';

/**
 * Выбор заголовка авторизации по наличию путей входа (PWA, §4.3).
 * Явный `initData` (Mini App) побеждает Bearer-токен устройства; если ни то
 * ни другое нет — возвращает `null` (сигнал «нужен вход», §4.3).
 *
 * @param {{initData?: string|null, deviceToken?: string|null}} auth
 * @returns {{name: string, value: string} | null}
 */
export function pickAuthHeader({ initData = null, deviceToken = null } = {}) {
  const init = typeof initData === 'string' ? initData.trim() : '';
  if (init) {
    return { name: INIT_DATA_HEADER, value: init };
  }
  const token = typeof deviceToken === 'string' ? deviceToken.trim() : '';
  if (token) {
    return { name: DEVICE_TOKEN_HEADER, value: `Bearer ${token}` };
  }
  return null;
}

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
   * @param {object|null} [init.task] задача из ответа 409 (ТЗ §5.3, §5.4).
   */
  constructor({ status, code, message, fields = null, consentUrl = null, retryAfter = null, task = null }) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.code = code;
    this.fields = fields;
    this.consentUrl = consentUrl;
    this.retryAfter = retryAfter;
    this.task = task;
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
    task: error.task && typeof error.task === 'object' ? error.task : null,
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
 * @param {() => (string|null)} [options.getDeviceToken] откуда брать Bearer-токен
 *   устройства (PWA, §4.3; обычно читается из localStorage в standalone-режиме).
 * @param {(error: ApiError) => void|Promise<void>} [options.onUnauthorized] что
 *   делать при 401 (перечитать `initData`, перезагрузить Mini App). Зовётся один
 *   раз на ответ; сам запрос не повторяется.
 * @param {typeof fetch} [options.fetchImpl] подмена `fetch` (испытания, SSR).
 * @param {number} [options.timeoutMs] предел ожидания ответа.
 * @param {number} [options.uploadTimeoutMs] предел ожидания загрузки файла.
 * @returns {{request: Function, get: Function, post: Function, put: Function,
 *   patch: Function, del: Function, upload: Function, baseUrl: string,
 *   getMe: Function, updateMe: Function, deleteMe: Function,
 *   listCalendars: Function, connectCalendar: Function,
 *   syncCalendar: Function, deleteCalendar: Function,
 *   startPwaLogin: Function, getPwaStatus: Function, logoutPwa: Function,
 *   listDevices: Function, deleteDevice: Function}}
 */
export function createApiClient({
  baseUrl = DEFAULT_BASE_URL,
  getInitData = () => null,
  getDeviceToken = () => null,
  onUnauthorized = null,
  fetchImpl = globalThis.fetch,
  timeoutMs = DEFAULT_TIMEOUT_MS,
  uploadTimeoutMs = DEFAULT_UPLOAD_TIMEOUT_MS,
} = {}) {
  if (typeof fetchImpl !== 'function') {
    throw new Error('createApiClient: нужен fetch (браузер или подмена в испытаниях)');
  }

  /**
   * Буфер последних ошибок транспорта (§4): только статус, путь и время.
   * Без тел запросов/ответов и персональных данных — только то, что нужно
   * для диагностики, и не больше 3 записей (кольцевой буфер).
   */
  const recentErrors = [];

  function recordRecentError(path, status) {
    const value = String(path ?? '').trim();
    if (!value) {
      return;
    }
    recentErrors.push({ status: Number.isInteger(status) ? status : 0, path: value, at: new Date().toISOString() });
    while (recentErrors.length > 3) {
      recentErrors.shift();
    }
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
   * @param {boolean} [options.skipAuth] явно не требовать авторизацию (публичные
   *   роуты PWA, §3.2: `/auth/pwa/start` и `/auth/pwa/status`).
   * @returns {Promise<any>} разобранный JSON (или `null` при пустом теле).
   * @throws {ApiError} любой отказ: HTTP, сеть, таймаут, не-JSON ответ.
   */
  async function request(method, path, { body, query, signal, form, skipAuth = false } = {}) {
    const url = buildUrl(baseUrl, path, query);
    const headers = { accept: 'application/json' };
    const auth = pickAuthHeader({ initData: getInitData?.(), deviceToken: getDeviceToken?.() });
    if (!auth) {
      if (!skipAuth) {
        // Нет ни initData, ни токена устройства — экран входа выше (§4.3),
        // а не бесконечный цикл 401.
        recordRecentError(path, 401);
        throw new ApiError({
          status: 401,
          code: 'sign_in_required',
          message: 'Нужен вход в приложение.',
        });
      }
      // Публичные роуты PWA (§3.2): авторизация не требуется и не отправляется.
    } else if (!skipAuth) {
      headers[auth.name] = auth.value;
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
      recordRecentError(path, 0);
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
      recordRecentError(path, error.status);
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
    /**
     * Клиентские именованные методы (P7-T4a2). Каждый вызов несёт HTTP-метод
     * первым аргументом — `method` не теряется в `options`, иначе тело уходит
     * в `path`. Тело PUT/POST уходит JSON-объектом.
     */
    getMe: (options) => request('GET', '/me', options),
    updateMe: (patch, options) => request('PUT', '/me', { ...options, body: patch }),
    deleteMe: (options) => request('DELETE', '/me', options),
    listCalendars: (options) => request('GET', '/calendars', options),
    connectCalendar: (payload, options) =>
      request('POST', '/calendars', { ...options, body: payload }),
    /** 0.8.0: сменить права/имя у существующего подключения (ТЗ §3.4). */
    patchCalendar: (id, patch, options = {}) =>
      request('PATCH', `/calendars/${encodeURIComponent(String(id ?? ''))}`, { ...options, body: patch }),
    /** 0.8.0: занятость пользователя в окне from/to (ТЗ §3.4, v0.8.0-3). */
    listBusy: (query = {}, options = {}) => request('GET', '/calendars/busy', { ...options, query }),
    syncCalendar: (id, options) =>
      request('POST', `/calendars/${id}/sync`, options),
    deleteCalendar: (id, options) => request('DELETE', `/calendars/${id}`, options),
    /** 0.8.0: подзадачи (чек-лист) карточки (ТЗ §3.3). */
    listSubtasks: (taskId, options) =>
      request('GET', `/tasks/${encodeURIComponent(String(taskId ?? ''))}/subtasks`, options),
    createSubtask: (taskId, payload, options) =>
      request('POST', `/tasks/${encodeURIComponent(String(taskId ?? ''))}/subtasks`, { ...options, body: payload }),
    patchSubtask: (taskId, subtaskId, patch, options) =>
      request('PATCH', `/tasks/${encodeURIComponent(String(taskId ?? ''))}/subtasks/${encodeURIComponent(String(subtaskId ?? ''))}`, { ...options, body: patch }),
    deleteSubtask: (taskId, subtaskId, options) =>
      request('DELETE', `/tasks/${encodeURIComponent(String(taskId ?? ''))}/subtasks/${encodeURIComponent(String(subtaskId ?? ''))}`, options),
    /**
     * PWA-вход (§3.2–3.3). `startPwaLogin`/`getPwaStatus` — публичные роуты
     * (без авторизации); остальное — обычные API с существующей авторизацией.
     */
    startPwaLogin: (deviceName, options = {}) =>
      request('POST', '/auth/pwa/start', {
        ...options,
        body: deviceName ? { device_name: deviceName } : {},
        skipAuth: true,
      }),
    getPwaStatus: (requestId, options = {}) =>
      request('GET', '/auth/pwa/status', { ...options, query: { request_id: requestId }, skipAuth: true }),
    logoutPwa: (options) => request('POST', '/auth/pwa/logout', options),
    listDevices: (options) => request('GET', '/auth/pwa/devices', options),
    deleteDevice: (id, options) => request('DELETE', `/auth/pwa/devices/${encodeURIComponent(id)}`, options),
    /** Справочник категорий пользователя (0.4.1). */
    listCategories: (options) => request('GET', '/categories', options),
    /** Справочник пользовательских приоритетов (две оси) — 0.7.3. */
    listPriorities: (options) => request('GET', '/priorities', options),

    /**
     * Последние ≤3 ошибок транспорта/API (§4): только статус, путь, время.
     * Копия массива — вызывающий код не может испортить буфер.
     */
    recentErrors: () => recentErrors.map((entry) => ({ ...entry })),

    /**
     * 0.5.0-2. Отправка заявки об обратной связи (multipart, §6.1).
     * `form`: {kind, screen, title, body, importance, context?: string, file?: Blob}.
     */
    postFeedback: (form, options) => {
      const fd = new FormData();
      if (form && typeof form === 'object') {
        for (const [key, value] of Object.entries(form)) {
          if (key === 'file' || value === undefined || value === null) {
            continue;
          }
          if (typeof value === 'string') {
            fd.append(key, value);
          } else {
            fd.append(key, String(value));
          }
        }
        if (form.file !== undefined && form.file !== null) {
          fd.append('file', form.file, form.file?.name ?? 'screenshot.jpg');
        }
      }
      return request('POST', '/feedback', { ...options, form: fd }).then((res) => res?.data ?? res);
    },

    /** 0.5.0-2. Свои заявки (§6.2) — {items, total}. */
    getMyFeedback: (query = {}, options) =>
      request('GET', '/me/feedback', { ...options, query }).then((res) => res?.data ?? res),

    /** 0.5.0-2. URL скриншота заявки (§6.3) — только путь; нужен auth-заголовок, см. getMyFeedbackScreenshot. */
    feedbackScreenshotUrl: (id) => `/me/feedback/${encodeURIComponent(String(id ?? ''))}/screenshot`,

    /**
     * 0.5.0-2. Своё скриншот-изображение заявки (§6.3).
     * Возвращает Blob с реальным Content-Type сервера; не проходит через JSON-request.
     * Чужая заявка → 404 у сервера — сервис не раскрывает существование.
     */
    getMyFeedbackScreenshot: async (id, options = {}) => {
      const path = `/me/feedback/${encodeURIComponent(String(id ?? ''))}/screenshot`;
      const url = buildUrl(baseUrl, path);
      const headers = { accept: 'image/*' };
      const auth = pickAuthHeader({ initData: getInitData?.(), deviceToken: getDeviceToken?.() });
      if (!auth) {
        recordRecentError(path, 401);
        throw new ApiError({
          status: 401,
          code: 'sign_in_required',
          message: 'Нужен вход в приложение.',
        });
      }
      headers[auth.name] = auth.value;
      const init = { method: 'GET', headers, credentials: 'omit', redirect: 'error' };
      const controller = new AbortController();
      const timer = setTimeout(() => controller.abort(), options.timeoutMs ?? timeoutMs);
      let response;
      try {
        response = await fetchImpl(url, { ...init, signal: controller.signal });
      } catch (cause) {
        const aborted = cause?.name === 'AbortError';
        recordRecentError(path, 0);
        throw new ApiError({
          status: 0,
          code: aborted ? 'timeout' : 'network_error',
          message: aborted ? 'Сервер не ответил.' : 'Сеть недоступна: запрос не дошёл до сервера.',
        });
      } finally {
        clearTimeout(timer);
      }
      if (!response.ok) {
        const error = await readError(response);
        recordRecentError(path, error.status);
        throw new ApiError(error);
      }
      return response.blob();
    },
  };
}
