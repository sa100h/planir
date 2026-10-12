// Обвязка Telegram Mini App (tma.js) — P7-T1.
//
// Модуль даёт экранам (P7-T2…P7-T4) три вещи: инициализированный SDK, сырой
// `initData` для заголовка запроса и данные пользователя **для отображения**.
//
// Границы доверия (гайд, § «Mini App»): решения принимает сервер — он проверяет
// HMAC-подпись `initData` и срок `auth_date` (TTL 1 час). Всё, что клиент читает
// локально (`initDataUnsafe`, поля подписанной строки), — подсказка для
// интерфейса, а не основание для доступа. Поэтому `displayUser()` используется
// только для текста, а не для проверок.
//
// Локальный запуск без телефона: если приложение открыто не в Telegram и это
// **dev-сборка**, `initData` можно передать параметром строки запроса
// (`?initData=<сырая строка>`) или явным аргументом `initTelegram({ devInitData })`.
// В прод-сборке эта ветка не существует: Vite подменяет `import.meta.env.DEV`
// статическим `false`, и код вырезается целиком — проверяется грепом по `dist`.

import {
  init,
  isTMA,
  miniApp,
  mockTelegramEnv,
  retrieveRawInitData,
  themeParams,
  viewport,
} from '@tma.js/sdk';
import { createApiClient, DEFAULT_BASE_URL } from './api.js';

/** Имя параметра строки запроса для локального `initData` (только dev). */
export const DEV_INIT_DATA_PARAM = 'initData';

/** Версия клиента, которой «представляемся» при локальной подмене окружения. */
const DEV_CLIENT_VERSION = '8.0';

/** Идёт ли сборка в режиме разработки (в Node/SSR — false). */
const IS_DEV = import.meta.env?.DEV === true;

/** Мы внутри Telegram? */
export function inTelegram() {
  return isTMA();
}

/**
 * Сырой `initData` для заголовка [`INIT_DATA_HEADER`](./api.js).
 *
 * @returns {string|null} строка запуска или `null`, если её нет (вне Telegram и
 *   без локальной подмены).
 */
export function getInitData() {
  try {
    return retrieveRawInitData() ?? null;
  } catch {
    // Нет параметров запуска — это нормальный случай для обычного браузера.
    return null;
  }
}

/**
 * `initData` из строки запроса — **только в dev-сборке**.
 *
 * @returns {string|null}
 */
export function devInitDataFromLocation() {
  if (!IS_DEV) {
    return null;
  }
  return new URLSearchParams(globalThis.location?.search ?? '').get(DEV_INIT_DATA_PARAM);
}

/**
 * Инициализировать SDK и развернуть Mini App.
 *
 * @param {object} [options]
 * @param {string|null} [options.devInitData] подставить это `initData` вне
 *   Telegram (локальная отладка). В прод-сборке аргумент не действует.
 * @returns {Promise<{cleanup: Function, inTelegram: boolean, hasInitData: boolean}>}
 */
export async function initTelegram({ devInitData = null } = {}) {
  const fallback = (IS_DEV && (devInitData ?? devInitDataFromLocation())) || null;
  if (fallback && !inTelegram()) {
    // Локальная отладка: SDK думает, что мы в Telegram, и отдаёт `initData` как обычно.
    mockTelegramEnv({
      launchParams: {
        tgWebAppData: fallback,
        tgWebAppVersion: DEV_CLIENT_VERSION,
        tgWebAppPlatform: 'tdesktop',
      },
    });
  }

  let cleanup = () => {};
  try {
    cleanup = init();
  } catch {
    // Параметров запуска нет: SDK инициализировать нечем, страница всё равно
    // должна показать состояние (а не упасть в белый экран).
  }

  // Разворот на весь экран — но только там, где методы доступны: вне Telegram
  // вызовы бросают исключение, а `isAvailable()` для этого и существует.
  if (viewport.mount.isAvailable()) {
    await viewport.mount();
  }
  if (miniApp.ready.isAvailable()) {
    miniApp.ready();
  }
  if (viewport.expand.isAvailable()) {
    viewport.expand();
  }

  return { cleanup, inTelegram: inTelegram(), hasInitData: getInitData() !== null };
}

/**
 * Данные пользователя для интерфейса (не для решений!).
 *
 * @param {string|null} [raw] сырой `initData`; по умолчанию — текущий.
 * @returns {{id: number|undefined, username: string|undefined,
 *   firstName: string|undefined, lastName: string|undefined}|null}
 *   `null`, если данных нет или они не разбираются.
 */
export function displayUser(raw = getInitData()) {
  if (!raw) {
    return null;
  }
  try {
    const params = new URLSearchParams(raw);
    const user = JSON.parse(params.get('user') ?? 'null');
    if (!user || typeof user !== 'object') {
      return null;
    }
    return {
      id: typeof user.id === 'number' ? user.id : undefined,
      username: typeof user.username === 'string' ? user.username : undefined,
      firstName: typeof user.first_name === 'string' ? user.first_name : undefined,
      lastName: typeof user.last_name === 'string' ? user.last_name : undefined,
    };
  } catch {
    return null;
  }
}

/**
 * Готовый клиент API, связанный с текущей обвязкой.
 *
 * @param {object} [options] см. [`createApiClient`](./api.js); `getInitData`
 *   подставляется этот, `onUnauthorized` — перезагрузка Mini App.
 * @returns {ReturnType<typeof createApiClient>}
 */
export function createClient(options = {}) {
  return createApiClient({
    baseUrl: options.baseUrl ?? DEFAULT_BASE_URL,
    getInitData,
    // Просроченный `initData` лечится только новым запуском: перезагружаем Mini App.
    onUnauthorized: () => {
      globalThis.location?.reload();
    },
    ...options,
  });
}

/**
 * Настройки темы Telegram (для экранов): `null` вне Mini App.
 *
 * @returns {Record<string, string>|null}
 */
export function theme() {
  try {
    return themeParams.state() ?? null;
  } catch {
    return null;
  }
}

// ── Запуск страницы ────────────────────────────────────────────────────────
//
// Каркас (экраны — задача P7-T2): показать состояние запуска и проверить
// сквозной путь «Mini App → сервер с initData». Разметка берётся из `index.html`,
// текст ставится через `textContent` (никакого `innerHTML` с внешними данными —
// требование по XSS из ТЗ).

/** Показать состояние запуска на странице каркаса. */
async function bootstrapPage() {
  const status = document.querySelector('#app-status');
  const lines = (text) => {
    if (status) {
      status.textContent = text;
    }
  };

  const state = await initTelegram();
  const user = displayUser();
  const parts = [
    `Telegram: ${state.inTelegram ? 'да' : 'нет'}`,
    `initData: ${state.hasInitData ? 'есть' : 'нет'}`,
    user ? `пользователь: ${user.firstName ?? ''} ${user.lastName ?? ''}`.trim() : '',
  ].filter(Boolean);
  lines(parts.join(' · '));

  if (!state.hasInitData) {
    return;
  }

  // Проверка сквозного пути: `POST /api/v1/auth/whoami` отвечает по `initData`
  // и **не** требует согласия (в отличие от `/api/v1/me`, который до согласия
  // отдаёт 403 со ссылкой на политику — это отдельная ветка интерфейса, P8-T1).
  const client = createClient();
  try {
    const profile = await client.post('/auth/whoami');
    const consent = profile?.consentAt ? 'дано' : 'не дано (нужен экран согласия)';
    lines(`${parts.join(' · ')} · сервер: профиль получен, согласие ${consent}`);
    globalThis.plannir = { client }; // отладка из консоли разработчика
  } catch (error) {
    // При 401 клиент уже позвал `onUnauthorized` (перезагрузку Mini App),
    // поэтому здесь остаётся только показать состояние.
    const hint = error.needsReauth ? 'нужна повторная авторизация' : error.code;
    lines(`${parts.join(' · ')} · сервер: ${hint}`);
  }
}

if (typeof document !== 'undefined') {
  bootstrapPage().catch(() => {
    // Каркас не должен валить страницу: не удалось — скажем об этом в разметке.
    const status = document.querySelector('#app-status');
    if (status) {
      status.textContent = 'Не удалось запустить каркас Mini App.';
    }
  });
}
