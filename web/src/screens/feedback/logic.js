//! Логика экрана «Обратная связь» (0.5.0-2).
//!
//! Здесь — чистые решения: константы формы (§2.2), валидация (§2.3),
//! сборка автоконтекста (§4), буферы действий и ошибок. DOM и canvas
//! — в index.js/views.js; всё, что тестируется в Node, живёт здесь.

/**
 * Версия приложения для автоконтекста (§4).
 * В сборке Vite подставляется из ../Cargo.toml через `__APP_VERSION__`.
 * В Node-тестах (`node --test`) глобала нет — читаем версию напрямую из Cargo.toml.
 */
async function resolveNodeAppVersion() {
  try {
    if (typeof process === 'undefined' || !process.versions?.node) return '0.0.0';
    const { readFileSync } = await import('node:fs');
    const raw = readFileSync(new URL('../../../Cargo.toml', import.meta.url), 'utf8');
    const m = raw.match(/^\s*version\s*=\s*"([^"]+)"/m);
    return m ? m[1] : '0.0.0';
  } catch {
    return '0.0.0';
  }
}

export const APP_VERSION =
  typeof __APP_VERSION__ !== 'undefined' ? __APP_VERSION__ : await resolveNodeAppVersion();

/** Типы заявок (§2.2, шаг 1). */
export const KINDS = [
  { id: 'bug', label: 'Не работает' },
  { id: 'ux', label: 'Неудобно' },
  { id: 'feature', label: 'Хочу функцию' },
];

/** Важность (§2.2, шаг 5). */
export const IMPORTANCES = [
  { id: 'daily', label: 'Мешает каждый день' },
  { id: 'sometimes', label: 'Иногда' },
  { id: 'minor', label: 'Мелочь' },
];

/** Экраны для «Где» (§2.2, шаг 2). */
export const SCREENS = [
  { id: 'backlog', label: 'Список' },
  { id: 'matrix', label: 'Матрица' },
  { id: 'calendar', label: 'Календарь' },
  { id: 'settings', label: 'Настройки' },
  { id: 'voice', label: 'Новый голосовой' },
  { id: 'create', label: 'Создание' },
  { id: 'feedback', label: 'Обратная связь' },
];

export const TITLE_MIN = 3;
export const TITLE_MAX = 120;
export const BODY_MIN = 20;
export const BODY_MAX = 2000;

/** Максимальный размер сжатого скриншота (сервер принимает ≤ 5 МБ, §1). */
export const MAX_SCREENSHOT_BYTES = 5 * 1024 * 1024;
/** Сжатие на клиенте: 1600 px по длинной стороне, JPEG 0.8 (§1). */
export const MAX_DIMENSION = 1600;
export const JPEG_QUALITY = 0.8;

export const ALLOWED_IMAGE_TYPES = ['image/jpeg', 'image/png', 'image/webp'];

/** Поиск по id для справочников. */
function lookup(list, id) {
  return list.find((item) => item.id === id) ?? null;
}

/** Подпись типа/важности/экрана по id или null. */
export function kindLabel(id) { return lookup(KINDS, id)?.label ?? null; }
export function importanceLabel(id) { return lookup(IMPORTANCES, id)?.label ?? null; }
export function screenLabel(id) { return lookup(SCREENS, id)?.label ?? null; }

/**
 * Проверить форму (§2.3): тип, заголовок, описание.
 *
 * @param {{kind?: string, title?: string, body?: string}} form
 * @returns {{ok: boolean, errors: {kind?: string, title?: string, body?: string}}}
 */
export function validateForm(form = {}) {
  const errors = {};
  const kind = String(form.kind ?? '').trim();
  const title = String(form.title ?? '').trim();
  const body = String(form.body ?? '').trim();

  if (!kind) {
    errors.kind = 'Выберите тип заявки.';
  } else if (!lookup(KINDS, kind)) {
    errors.kind = 'Неизвестный тип заявки.';
  }

  if (title.length < TITLE_MIN) {
    errors.title = `Заголовок — минимум ${TITLE_MIN} символа.`;
  } else if (title.length > TITLE_MAX) {
    errors.title = `Заголовок — не более ${TITLE_MAX} символов.`;
  }

  if (body.length < BODY_MIN) {
    errors.body = `Описание — минимум ${BODY_MIN} символов.`;
  } else if (body.length > BODY_MAX) {
    errors.body = `Описание — не более ${BODY_MAX} символов.`;
  }

  return { ok: Object.keys(errors).length === 0, errors };
}

/**
 * Можно ли отправить форму (§2.2, шаг 7).
 *
 * @param {object} state форма + отправка.
 * @returns {boolean}
 */
export function isSubmittable(state = {}) {
  if (state.sending || state.sent) {
    return false;
  }
  return validateForm(state).ok;
}

/**
 * Кольцевой буфер последних N значимых действий (§4).
 * В памяти вкладки, не в localStorage.
 *
 * @param {number} [limit=5]
 * @returns {{push: (action: string) => void, list: () => string[], clear: () => void}}
 */
export function createActionBuffer(limit = 5) {
  const items = [];
  return {
    push(action) {
      const value = String(action ?? '').trim();
      if (!value) {
        return;
      }
      items.push(value);
      if (items.length > limit) {
        items.splice(0, items.length - limit);
      }
    },
    list() {
      return [...items];
    },
    clear() {
      items.length = 0;
    },
  };
}

/**
 * Буфер последних ошибок API (§4): только статус, путь, время.
 *
 * @param {number} [limit=3]
 * @returns {{push: (error: {status: number|null, path: string, at: string}) => void,
 *   list: () => Array<{status: number|null, path: string, at: string}>, clear: () => void}}
 */
export function createApiErrorLog(limit = 3) {
  const items = [];
  return {
    push(error) {
      const status = Number.isInteger(error?.status) ? error.status : null;
      const path = String(error?.path ?? '').trim();
      if (!path) {
        return;
      }
      const at = error?.at && !Number.isNaN(new Date(error.at).getTime())
        ? new Date(error.at).toISOString()
        : new Date().toISOString();
      items.push({ status, path, at });
      if (items.length > limit) {
        items.splice(0, items.length - limit);
      }
    },
    list() {
      return items.map((entry) => ({ ...entry }));
    },
    clear() {
      items.length = 0;
    },
  };
}

/**
 * Определить платформу по user-agent (best-effort; §4).
 *
 * @param {string} [ua] строка user-agent; по умолчанию — текущая.
 * @returns {'ios'|'android'|'web'}
 */
export function detectPlatform(ua) {
  const value = String(ua ?? (typeof navigator !== 'undefined' ? navigator.userAgent : '') ?? '');
  if (/iPhone|iPad|iPod/i.test(value)) {
    return 'ios';
  }
  if (/Android/i.test(value)) {
    return 'android';
  }
  return 'web';
}

/**
 * Собрать автоконтекст (§4). Обязательные поля: app_version, platform, screen, ts.
 *
 * @param {object} input
 * @param {string} input.screen id экрана (§2.2).
 * @param {string} [input.route] маршрут для диагностики (по умолчанию — screen).
 * @param {string} [input.platform] ios|android|web (по умолчанию — detectPlatform()).
 * @param {string|null} [input.tgVersion] версия приложения Telegram (если известна).
 * @param {string|null} [input.theme] тема (dark|light|compact).
 * @param {{w: number, h: number, dpr: number}} [input.viewport]
 * @param {string[]} [input.recent] последние действия (≤5).
 * @param {Array<{status: number|null, path: string, at: string}>} [input.apiErrors] последние ошибки (≤3).
 * @param {Date|string} [input.ts] метка времени (по умолчанию — сейчас).
 * @returns {object}
 */
export function buildContext(input = {}) {
  const ts = input.ts ? new Date(input.ts).toISOString() : new Date().toISOString();
  const recent = Array.isArray(input.recent) ? input.recent.filter(Boolean).slice(-5) : [];
  const apiErrors = Array.isArray(input.apiErrors) ? input.apiErrors.slice(-3) : [];

  return {
    app_version: APP_VERSION,
    platform: input.platform || detectPlatform(),
    ...(input.tgVersion ? { tg_version: input.tgVersion } : {}),
    ...(input.theme ? { theme: input.theme } : {}),
    viewport: input.viewport ?? {
      w: typeof window !== 'undefined' ? window.innerWidth : 0,
      h: typeof window !== 'undefined' ? window.innerHeight : 0,
      dpr: typeof window !== 'undefined' ? (window.devicePixelRatio || 1) : 1,
    },
    screen: String(input.screen ?? ''),
    route: String(input.route ?? input.screen ?? ''),
    ts,
    ...(recent.length ? { recent } : {}),
    ...(apiErrors.length ? { api_errors: apiErrors } : {}),
  };
}

/**
 * Сериализовать контекст в строку для multipart-поля `context` (§4).
 * Сервер отклоняет больше 8 КБ — клиент держит ≤ 4 КБ (§4): молча править
 * контекст нельзя, поэтому при превышении возвращаем отказ, а не «обрезанную» историю.
 *
 * @param {object} context
 * @returns {{ok: true, value: string, bytes: number} | {ok: false, message: string}}
 */
export function serializeContext(context) {
  const value = JSON.stringify(context ?? {});
  const bytes = new TextEncoder().encode(value).length;
  const LIMIT = 4 * 1024;
  if (bytes > LIMIT) {
    return { ok: false, message: 'Контекст слишком большой.' };
  }
  return { ok: true, value, bytes };
}

/**
 * Сжатие скриншота на клиенте (§1): макс. 1600 px по длинной стороне, JPEG 0.8.
 * Canvas — только в браузере; в Node (испытания) выбрасывает понятную ошибку.
 *
 * @param {Blob} file исходное изображение.
 * @returns {Promise<Blob>} сжатый JPEG.
 */
export async function compressScreenshot(file) {
  if (!file) {
    throw new Error('Файл не выбран.');
  }
  // Canvas-окружение проверяется напрямую: фейковая модель в испытаниях
  // (document.createElement разрешён, но getContext — нет) обязана честно
  // выбросить «недоступно», а не падать в неизвестном месте.
  if (typeof document === 'undefined' || typeof URL.createObjectURL !== 'function') {
    throw new Error('Сжатие скриншота недоступно в текущем окружении.');
  }
  let probeCanvas = null;
  try {
    probeCanvas = document.createElement('canvas');
  } catch {
    probeCanvas = null;
  }
  if (!probeCanvas || typeof probeCanvas.getContext !== 'function') {
    throw new Error('Сжатие скриншота недоступно в текущем окружении.');
  }
  const url = URL.createObjectURL(file);
  try {
    const img = await new Promise((resolve, reject) => {
      const image = new Image();
      image.onload = () => resolve(image);
      image.onerror = () => reject(new Error('Не удалось разобрать изображение.'));
      image.src = url;
    });
    const scale = Math.min(1, MAX_DIMENSION / Math.max(img.width, img.height));
    const width = Math.max(1, Math.round(img.width * scale));
    const height = Math.max(1, Math.round(img.height * scale));
    const canvas = document.createElement('canvas');
    canvas.width = width;
    canvas.height = height;
    const ctx = canvas.getContext('2d');
    ctx.drawImage(img, 0, 0, width, height);
    const blob = await new Promise((resolve, reject) => {
      canvas.toBlob(
        (result) => (result ? resolve(result) : reject(new Error('Не удалось сжать скриншот.'))),
        'image/jpeg',
        JPEG_QUALITY,
      );
    });
    return blob;
  } finally {
    URL.revokeObjectURL(url);
  }
}
