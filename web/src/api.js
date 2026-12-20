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

import {
  INIT_DATA_HEADER,
  DEVICE_TOKEN_HEADER,
  DEFAULT_BASE_URL,
  DEFAULT_TIMEOUT_MS,
  DEFAULT_UPLOAD_TIMEOUT_MS,
  ApiError,
  pickAuthHeader,
  readError,
  buildUrl,
} from './api-shared.js';
import { createErrorBuffer } from './api-errors.js';
import { createFeedbackMethods } from './api-feedback.js';

export {
  INIT_DATA_HEADER,
  DEVICE_TOKEN_HEADER,
  DEFAULT_BASE_URL,
  DEFAULT_TIMEOUT_MS,
  DEFAULT_UPLOAD_TIMEOUT_MS,
  ApiError,
  pickAuthHeader,
};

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

  const { recentErrors, recordRecentError } = createErrorBuffer();

  const feedback = createFeedbackMethods({
    request,
    baseUrl,
    getInitData,
    getDeviceToken,
    fetchImpl,
    timeoutMs,
    recordRecentError,
  });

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
    syncCalendar: (id, options) =>
      request('POST', `/calendars/${id}/sync`, options),
    deleteCalendar: (id, options) => request('DELETE', `/calendars/${id}`, options),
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

    recentErrors,

    ...feedback,
  };
}
