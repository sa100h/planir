//! Именованные методы обратной связи (0.5.0-2, 0.6.6-5): отправка заявки,
//! свои заявки, URL скриншота и сам скриншот. Вынесено из `createApiClient`.

import { ApiError, buildUrl, pickAuthHeader, readError } from './api-shared.js';

/**
 * Создать методы обратной связи.
 *
 * @param {object} deps
 * @param {(method: string, path: string, options?: object) => Promise<any>} deps.request
 *   базовый метод `request` клиента.
 * @param {string} deps.baseUrl префикс API.
 * @param {() => (string|null)} deps.getInitData откуда брать сырой `initData`.
 * @param {() => (string|null)} deps.getDeviceToken откуда брать Bearer-токен.
 * @param {typeof fetch} deps.fetchImpl подмена `fetch` (испытания, SSR).
 * @param {number} deps.timeoutMs предел ожидания ответа.
 * @param {(path: string, status: number) => void} deps.recordRecentError
 */
export function createFeedbackMethods({
  request,
  baseUrl,
  getInitData,
  getDeviceToken,
  fetchImpl,
  timeoutMs,
  recordRecentError,
}) {
  /**
   * Отправка заявки об обратной связи (multipart, §6.1).
   * `form`: {kind, screen, title, body, importance, context?: string, file?: Blob}.
   */
  function postFeedback(form, options) {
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
  }

  /** Свои заявки (§6.2) — {items, total}. */
  function getMyFeedback(query = {}, options) {
    return request('GET', '/me/feedback', { ...options, query }).then((res) => res?.data ?? res);
  }

  /** URL скриншота заявки (§6.3) — только путь; нужен auth-заголовок. */
  function feedbackScreenshotUrl(id) {
    return `/me/feedback/${encodeURIComponent(String(id ?? ''))}/screenshot`;
  }

  /**
   * Своё скриншот-изображение заявки (§6.3).
   * Возвращает Blob с реальным Content-Type сервера; не проходит через JSON-request.
   * Чужая заявка → 404 у сервера — сервис не раскрывает существование.
   */
  async function getMyFeedbackScreenshot(id, options = {}) {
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
  }

  return { postFeedback, getMyFeedback, feedbackScreenshotUrl, getMyFeedbackScreenshot };
}
