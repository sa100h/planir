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
  retrieveRawInitData,
  themeParams,
  viewport,
} from '@tma.js/sdk';
import { createApiClient, DEFAULT_BASE_URL } from './api.js';
import { createOfflineStore } from './offline/store.js';
import { createDataLayer } from './offline/data.js';
import { createOutbox } from './offline/outbox.js';
import { errorBlock } from './components/states.js';
import { createLoginScreen } from './screens/login/index.js';
import { createAppShell } from './components/app-shell.js';
import { mount } from './components/dom.js';

/** Имя параметра строки запроса для локального `initData` (только dev). */
export const DEV_INIT_DATA_PARAM = 'initData';

// Единый хранитель Bearer-токена PWA (§6.1 ТЗ, 0.6.0-5).
import {
  DEVICE_TOKEN_KEY,
  getDeviceToken,
  setDeviceToken,
  clearDeviceToken,
} from './lib/device-token.js';

export { DEVICE_TOKEN_KEY, getDeviceToken, setDeviceToken, clearDeviceToken };

/** Идёт ли сборка в режиме разработки (в Node/SSR — false). */
const IS_DEV = import.meta.env?.DEV === true;

/** Мы внутри Telegram? */
export function inTelegram() {
  return isTMA();
}

/**
 * Заблокировать pinch-zoom и горизонтальный сдвиг на iOS WebKit / Android WebView:
 * iOS Safari/WKWebView игнорирует `user-scalable=no` при жесте двумя пальцами,
 * а также на `gesturestart`/`gesturechange`/`gestureend`. Блокируем только
 * многопальцевые касания и WebKit gesture-события; обычный вертикальный скролл
 * одним пальцем остаётся свободным.
 */
export function lockMobileViewportGestures() {
  if (typeof document === 'undefined' || typeof document.addEventListener !== 'function') {
    return () => {};
  }
  const prevent = (event) => {
    if (event?.cancelable) event.preventDefault();
  };
  const onMultiTouch = (event) => {
    if ((event?.touches?.length ?? 0) > 1 && event.cancelable) {
      event.preventDefault();
    }
  };
  document.addEventListener('gesturestart', prevent, { passive: false });
  document.addEventListener('gesturechange', prevent, { passive: false });
  document.addEventListener('gestureend', prevent, { passive: false });
  document.addEventListener('touchstart', onMultiTouch, { passive: false });
  document.addEventListener('touchmove', onMultiTouch, { passive: false });
  return () => {
    document.removeEventListener?.('gesturestart', prevent);
    document.removeEventListener?.('gesturechange', prevent);
    document.removeEventListener?.('gestureend', prevent);
    document.removeEventListener?.('touchstart', onMultiTouch);
    document.removeEventListener?.('touchmove', onMultiTouch);
  };
}

/**
 * Сырой `initData` для заголовка [`INIT_DATA_HEADER`](./api.js).
 *
 * @returns {string|null} строка запуска или `null`, если её нет (вне Telegram и
 *   без локальной подмены).
 */
/// Отладочный `initData`, переданный аргументом `initTelegram({ devInitData })`.
/// Живёт только в dev-сборке (ветка с `import.meta.env.DEV` вырезается в проде).
let devInitDataOverride = null;

export function getInitData() {
  // Локальная отладка: `?initData=` (только dev-сборка) имеет приоритет над SDK.
  // Так сделано после проверки на карте P7-T2: `mockTelegramEnv` из @tma.js/sdk
  // 3.3.0 **отвергает** собранную строку запуска (`InvalidLaunchParamsError`,
  // «The value doesn't match required schema») даже на примере из своей же
  // документации, и dev-режим в браузере не запускался вовсе. Для запросов к
  // серверу нужна ровно та строка, которую прислал бы Telegram, поэтому в dev
  // берём её из строки запроса напрямую, а SDK остаётся для «настоящего» пути.
  const dev = devInitDataOverride ?? devInitDataFromLocation();
  if (dev) {
    return dev;
  }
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
 * Значение из строки запроса возвращается в том виде, в каком его отдал бы клиент
 * Telegram: percent-encoded строку (`user=%7B...%7D`).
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
 * @returns {Promise<{cleanup: Function, inTelegram: boolean, hasInitData: boolean, mode: 'telegram'|'standalone', deviceToken: string|null}>}
 *   `mode` — 'telegram' внутри Telegram, 'standalone' вне его (PWA, §4.3).
 */
export async function initTelegram({ devInitData = null } = {}) {
  // Standalone (PWA, §4.3): вне браузера SDK не вызывается — обращения к `window`
  // от SDK бросают `window is not defined`, а запуск при этом должен просто
  // показать экран состояния, а не упасть. В браузере (Telegram-сессия или нет)
  // SDK вызываем всегда: вызовы `init()`/`viewport`/`miniApp` защищены
  // isAvailable()/try-catch и не бросаются вне Telegram — поэтому «настоящая»
  // сессия Telegram (где SDK детектируется по `window.TelegramWebviewProxy`,
  // без `window.Telegram.WebApp`) проходит нормальную ветку.
  if (typeof window === 'undefined') {
    return {
      cleanup: () => {},
      inTelegram: false,
      hasInitData: getInitData() !== null,
      mode: 'standalone',
      deviceToken: getDeviceToken(),
    };
  }

  // Локальная отладка: `devInitData` (или `?initData=`) отдаётся напрямую через
  // `getInitData()`, без mock-окружения SDK — почему так, сказано в `getInitData()`.
  // Аргумент `devInitData` перекрывает параметр строки запроса.
  if (IS_DEV && devInitData && !inTelegram()) {
    devInitDataOverride = devInitData;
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
  // Включаем вертикальные свайпы Telegram по возможности и глушим pinch/pan-x.
  lockMobileViewportGestures();

  // Standalone (PWA, §4.3): нет Telegram.WebApp — SDK не нужен, не бросаем.
  // `themeParams` не читаем (тема — из prefers-color-scheme / localStorage,
  // см. bootstrapPage), `viewport.expand/ready` — no-op, `HapticFeedback` —
  // no-op (в коде приложения не вызывается).
  const telegram = inTelegram();
  return {
    cleanup,
    inTelegram: telegram,
    hasInitData: getInitData() !== null,
    mode: telegram ? 'telegram' : 'standalone',
    deviceToken: getDeviceToken(),
  };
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
    getDeviceToken,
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

// ── Service worker (PWA, §4.2) ──────────────────────────────────────────────
//
// Регистрация — в точке входа (tma.js). В dev-сборке не регистрируем, чтобы
// не ломать HMR; ошибки регистрации — только console.warn (приложение не
// падает). При доступном обновлении показываем баннер «Доступно обновление —
// перезагрузить»; клик по кнопке шлёт SKIP_WAITING ожидающему SW. iOS WKWebView
// не гарантирует, что `controllerchange` придёт (а иногда `controller` на
// странице и вовсе отсутствует), поэтому после клика запускается и
// фолбэк-таймер перезагрузки: перезагрузка идёт один раз и независимо от того,
// пришёл ли controllerchange.

const UPDATE_BANNER_TEXT = 'Доступно обновление — перезагрузить';

const RELOAD_FALLBACK_MS = 800;
let reloadPending = false;

/** Перезагрузить страницу один раз (и только один раз за сеанс). */
function reloadOnce() {
  if (reloadPending) return;
  reloadPending = true;
  try {
    if (typeof window !== 'undefined' && typeof window.location?.reload === 'function') {
      window.location.reload();
    }
  } catch {
    // Перезагрузка недоступна — не падаем.
  }
}

/**
 * Стартовая перезагрузка после нажатия «Перезагрузить»: SKIP_WAITING ожидающему
 * (или устанавливающемуся) воркеру, плюс фолбэк-таймер. Клик не ждёт
 * controllerchange — на iOS он может не прийти, и пользователь увидел бы
 * «мёртвую» кнопку.
 */
function triggerUpdateReload() {
  setTimeout(reloadOnce, RELOAD_FALLBACK_MS);
  try {
    navigator.serviceWorker?.getRegistration?.()?.then?.((registration) => {
      const worker = registration?.waiting ?? registration?.installing;
      if (worker && typeof worker.postMessage === 'function') {
        worker.postMessage({ type: 'SKIP_WAITING' });
        return;
      }
      // Нет ожидающего воркера (или getRegistration отказал) — перезагружаемся
      // напрямую: кнопка «Перезагрузить» должна перезагружать и без обновления.
      reloadOnce();
    })?.catch?.(() => {
      reloadOnce();
    });
  } catch {
    reloadOnce();
  }
}

export function showUpdateBanner() {
  if (typeof document === 'undefined') return;
  if (document.querySelector?.('.pwa-update')) return;
  const btn = document.createElement('button');
  btn.className = 'pwa-update-btn';
  btn.setAttribute('type', 'button');
  btn.textContent = 'Перезагрузить';
  const banner = document.createElement('div');
  banner.className = 'pwa-update';
  banner.setAttribute('role', 'status');
  banner.setAttribute('aria-live', 'polite');
  const text = document.createElement('span');
  text.className = 'pwa-update-text';
  text.textContent = UPDATE_BANNER_TEXT;
  banner.append(text, btn);
  btn.addEventListener('click', () => {
    if (btn.disabled) return;
    btn.disabled = true;
    triggerUpdateReload();
  });
  document.body.append(banner);
}

/**
 * Зарегистрировать service worker (только в прод-сборке) и подписать баннер
 * обновления. Нет в Node/SSR и без регистрации SW — no-op.
 */
export function registerServiceWorker() {
  if (typeof navigator === 'undefined' || !('serviceWorker' in navigator)) return null;
  if (IS_DEV === true) return null;
  try {
    navigator.serviceWorker
      .register('/sw.js')
      .then((registration) => {
        // iOS: controller может отсутствовать даже при установленном воркере —
        // в этом случае баннер показываем только если воркер был активен при
        // загрузке страницы (обновление между релизами), а не при первой установке.
        const hadActiveWorkerAtLoad = !!registration?.active;
        // Уже существует ожидающий SW (новый релиз пришёл раньше этой загрузки).
        if (registration?.waiting) showUpdateBanner();
        registration?.addEventListener?.('updatefound', () => {
          const worker = registration.installing;
          if (!worker) return;
          worker.addEventListener('statechange', () => {
            if (worker.state !== 'installed') return;
            // Chromium: страница контролируется старым SW.
            if (navigator.serviceWorker.controller) {
              showUpdateBanner();
              return;
            }
            // iOS: controller может отсутствовать даже при установленном воркере,
            // поэтому баннер показываем только если воркер был активен при загрузке
            // (обновление между релизами), а не при первой установке с нуля.
            if (hadActiveWorkerAtLoad && registration.waiting) {
              showUpdateBanner();
            }
          });
        });
      })
      .catch((error) => {
        if (typeof console !== 'undefined') {
          console.warn('[pwa] service worker registration failed:', error?.message ?? error);
        }
      });
  } catch (error) {
    if (typeof console !== 'undefined') {
      console.warn('[pwa] service worker registration failed:', error?.message ?? error);
    }
  }
  // Новый SW активировался → перезагрузить страницу, чтобы подхватить его.
  // Подписываемся только если страница уже контролируется (это обновление между
  // релизами): первая загрузка страницы не должна перезагружать документ сразу
  // после установки SW — это дало бы лишний fetch и подёргивание содержимого.
  // Перезагрузка идёт через reloadOnce() (один раз за сеанс). На iOS кнопка
  // баннера перезагружает страницу через фолбэк-таймер, поэтому отсутствие
  // controllerchange здесь не ломает поток обновления.
  if (
    typeof window !== 'undefined' &&
    typeof navigator !== 'undefined' &&
    typeof navigator.serviceWorker?.controller === 'object' &&
    navigator.serviceWorker.controller
  ) {
    window.addEventListener('controllerchange', () => {
      reloadOnce();
    });
  }
  return null;
}

/** Строковая диагностика запуска для консоли (dev-сборка). */
export function diagLine(diag) {
  const user = diag.user
    ? `${diag.user.firstName ?? ''} ${diag.user.lastName ?? ''}`.trim() || diag.user.username || ''
    : '';
  return [
    `Telegram: ${diag.inTelegram ? 'да' : 'нет'}`,
    `initData: ${diag.hasInitData ? 'есть' : 'нет'}`,
    user ? `пользователь: ${user}` : '',
  ].filter(Boolean).join(' · ');
}

/** Показать диагностику запуска в консоли (dev-сборка). */
function debugStatus(diag) {
  if (IS_DEV && typeof console !== 'undefined') {
    // Поля те же, что в plannir.diag, но не логируем сырые данные пользователя.
    const consent = diag.consentAt ? 'дано' : 'не проверено';
    console.debug(`[plannir] ${diagLine(diag)} · сервер: согласие ${consent}`);
  }
}

// ── Запуск страницы ────────────────────────────────────────────────────────
//
// Запуск страницы: показать состояние (Telegram/initData/профиль) и собрать
// оболочку с нижним док (R2) в узле `#app`. Разметка берётся из `index.html`,
// текст ставится через `textContent` (никакого `innerHTML` с внешними данными —
// требование по XSS из ТЗ).
//
// Оболочка (док, меню, жесты, бейдж синхронизации) живёт в
// `components/app-shell.js` — здесь только запуск: initTelegram, диагностика,
// вход, сборка контекста, монтирование оболочки.

export async function bootstrapPage({ fetchImpl = undefined } = {}) {
  const app = document.querySelector('#app');
  const showScreenError = (error, title = 'Не удалось запустить каркас Mini App', { onRetry = true } = {}) => {
    const block = errorBlock(error, {
      title,
      onRetry: onRetry ? () => bootstrapPage({ fetchImpl }) : null,
    });
    if (app) {
      mount(app, block);
    }
  };

  let sessionExpiredHandled = false;

  const state = await initTelegram();
  const showLoginScreen = ({ notice = null } = {}) => {
    if (!app) {
      return;
    }
    // Локальный клиент: экран входа сам вызывает публичные роуты (§3.2),
    // а успешная аутентификация сохраняет токен и перезагружает экран.
    // onUnauthorized no-op: экран входа сам обрабатывает свои ошибки, а 401
    // на публичных роутах (старт/статус) не должен перезагружать страницу.
    const loginClient = createClient({
      ...(fetchImpl ? { fetchImpl } : {}),
      onUnauthorized: () => {},
    });
    createLoginScreen({
      client: loginClient,
      container: app,
      notice,
      isStandalone: state.mode === 'standalone' && !state.hasInitData,
      onAuthenticated: () => {
        // Токен сохранён в localStorage — перезагружаем, чтобы оболочка
        // перечитала его и заработала как обычное приложение.
        try {
          globalThis.location?.reload();
        } catch {
          // Перезагрузка недоступна — экран входа покажет «Вход подтверждён».
        }
      },
    });
  };

  registerServiceWorker();
  const user = displayUser();
  // Диагностический объект: доступен из консоли и автотестов как `plannir.diag`.
  const diag = {
    inTelegram: state.inTelegram,
    mode: state.mode,
    hasInitData: state.hasInitData,
    user: user ? { username: user.username, firstName: user.firstName, lastName: user.lastName } : null,
    consentAt: null,
  };
  globalThis.plannir = { diag };
  debugStatus(diag);

  // Standalone (PWA, §4.3): нет initData и нет device-токена → экран входа (§6.1).
  if (state.mode === 'standalone' && !state.hasInitData && !state.deviceToken) {
    showLoginScreen({ notice: null });
    return;
  }

  if (!state.hasInitData && state.mode === 'telegram') {
    // Без initData в Telegram приложение не может работать: штатный экран
    // состояния, а не строка статуса.
    showScreenError(
      {
        code: 'no_init_data',
        message: 'Откройте приложение через Telegram — без параметров запуска оно не работает.',
        userMessage: 'Откройте приложение через Telegram — без параметров запуска оно не работает.',
      },
      'Нет параметров запуска',
    );
    return;
  }

  // Офлайн-хранилище IndexedDB + read-through слой данных (0.6.0-3, ТЗ §5.1–5.3).
  // Без IndexedDB (private mode) деградуирует в чистый сетевой слой — экраны
  // работают как раньше.
  const offlineStore = createOfflineStore();
  const isStandalone = state.mode === 'standalone' && !state.hasInitData;
  const client = createClient({
    ...(fetchImpl ? { fetchImpl } : {}),
    onUnauthorized: () => {
      if (isStandalone) {
        // Протух Bearer-токен устройства — чистим токен и кэш и уходим
        // на экран входа (§6.4), а не перезагружаем приложение в бесконечный
        // цикл 401.
        sessionExpiredHandled = true;
        clearDeviceToken();
        try {
          void offlineStore?.clear?.();
        } catch {
          // Очистка кэша — best effort.
        }
        showLoginScreen({ notice: 'Сессия завершена, войдите снова' });
        return;
      }
      // Mini App: просроченный initData лечится только новым запуском.
      globalThis.location?.reload();
    },
  });

  // Проверка сквозного пути: `POST /api/v1/auth/whoami` отвечает по `initData`
  // и **не** требует согласия (в отличие от `/api/v1/me`, который до согласия
  // отдаёт 403 со ссылкой на политику — это отдельная ветка интерфейса, P8-T1).
  const dataLayer = createDataLayer({ api: client, store: offlineStore });

  // Оффлайн-очередь действий (ТЗ §5.4): постановка операций create/update/status/
  // delete при обрыве связи. Раннер создаётся и стартует в initApp вместе с бейджем.
  const refs = { syncRunner: null };
  const outbox = createOutbox({
    store: offlineStore,
    onChange: () => { void refs.syncRunner?.process(); },
  });

  try {
    const profile = await client.post('/auth/whoami');
    diag.consentAt = profile?.consentAt ?? null;
    // Согласие проверяет сервер: без него список ответит 403 со ссылкой на
    // политику, и экран покажет это человеку (см. `components/states.js`).

    if (app) {
      const shell = createAppShell({
        client,
        dataLayer,
        offlineStore,
        outbox,
        isStandalone,
        mode: state.mode,
        refs,
      });
      if (shell) {
        // Публикуем `plannir` после первичного показа списка: иначе внешний код
        // (кит, автотесты) успевает вызвать `show('…')` раньше, и поздний mount
        // списка перетирает открытый экран.
        await shell.show('backlog');
        globalThis.plannir = {
          diag,
          client,
          screens: shell.screens,
          show: shell.show,
          get screen() { return shell.screen; },
          get view() { return shell.view; },
        };
      }
    }
  } catch (error) {
    // При 401 клиент уже позвал `onUnauthorized` (перезагрузку Mini App),
    // поэтому здесь остаётся только показать состояние.
    showScreenError(
      error,
      error?.needsReauth ? 'Нужна повторная авторизация' : 'Не удалось запустить каркас Mini App',
    );
  }
}

if (typeof document !== 'undefined') {
  bootstrapPage().catch((error) => {
    // Каркас не должен валить страницу: не удалось — скажем об этом в консоли.
    if (typeof console !== 'undefined') {
      console.error('[plannir] bootstrap failed', error);
    }
  });
}
