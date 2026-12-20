//! Общие помощники API-клиента (0.6.6-5): заголовки, ApiError, разбор тела
//! ошибки, сборка URL. Без состояния клиента — чистые модули.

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
export function parseRetryAfter(value) {
  if (!value) {
    return null;
  }
  const seconds = Number.parseInt(value, 10);
  return Number.isFinite(seconds) && seconds >= 0 ? seconds : null;
}

/** Разобрать тело ошибки: JSON сервера, иначе — фоллбек по коду ответа. */
export async function readError(response) {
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
export function buildUrl(baseUrl, path, query) {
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
