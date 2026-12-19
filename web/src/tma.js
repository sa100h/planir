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
import { el, mount } from './components/dom.js';
import { createDock } from './components/nav.js';
import { createMenuSheet } from './components/menu-sheet.js';
import { attachAddGesture } from './components/add-gesture.js';
import { createBacklogScreen, VIEW_IDS } from './screens/backlog/index.js';
import { createCreateScreen } from './screens/create/index.js';
import { createOutbox } from './offline/outbox.js';
import { createSyncRunner } from './offline/sync.js';
import { createSyncBadge } from './components/sync-badge.js';
import { conflictAction } from './components/conflict.js';
import { networkGuard, NETWORK_GUARD_SCREENS } from './components/network-guard.js';
import { createVoiceScreen } from './screens/voice/index.js';
import { createCalendarScreen } from './screens/calendar/index.js';
import { createSettingsScreen } from './screens/settings/index.js';
import { createLoginScreen } from './screens/login/index.js';
import { createFeedbackScreen } from './screens/feedback/index.js';
import { createFeedbackListScreen } from './screens/feedback/list.js';
import { createActionBuffer } from './screens/feedback/logic.js';
import { errorBlock } from './components/states.js';

/** Имя параметра строки запроса для локального `initData` (только dev). */
export const DEV_INIT_DATA_PARAM = 'initData';

// Единый хранитель Bearer-токена PWA (§6.1 ТЗ, 0.6.0-5).
import {
  DEVICE_TOKEN_KEY,
  getDeviceToken,
  setDeviceToken,
  clearDeviceToken,
} from './lib/device-token.js';

import { clearPendingLogin } from './lib/pending-login.js';

export { DEVICE_TOKEN_KEY, getDeviceToken, setDeviceToken, clearDeviceToken };

/** Прочитать сохранённую тему (или `null`, если пользователь ничего не выбрал). */
function loadSavedTheme() {
  try {
    return globalThis.localStorage?.getItem('plannir.theme') ?? null;
  } catch {
    return null;
  }
}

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
// перезагрузить»; клик по кнопке вызывает SKIP_WAITING, новый SW активируется,
// загоняет `controllerchange`, и страница перезагружается.

const UPDATE_BANNER_TEXT = 'Доступно обновление — перезагрузить';

function showUpdateBanner() {
  if (typeof document === 'undefined') return;
  if (document.querySelector?.('.pwa-update')) return;
  const btn = el('button', {
    className: 'pwa-update-btn',
    attrs: { type: 'button' },
    text: 'Перезагрузить',
  });
  const banner = el('div', {
    className: 'pwa-update',
    attrs: { role: 'status', 'aria-live': 'polite' },
    children: [el('span', { className: 'pwa-update-text', text: UPDATE_BANNER_TEXT }), btn],
  });
  btn.addEventListener('click', () => {
    // getRegistration() возвращает Promise — ждём его, иначе postMessage
    // умирает на Promise-обёртке и пользовательский поток обновления мёртв.
    navigator.serviceWorker?.getRegistration?.()?.then?.((r) => {
      r?.waiting?.postMessage?.({ type: 'SKIP_WAITING' });
    })?.catch?.(() => {});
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
        // Уже существует ожидающий SW (новый релиз пришёл раньше этой загрузки).
        if (registration?.waiting) showUpdateBanner();
        registration?.addEventListener?.('updatefound', () => {
          const worker = registration.installing;
          if (!worker) return;
          worker.addEventListener('statechange', () => {
            if (worker.state === 'installed' && navigator.serviceWorker.controller) {
              // Новый SW установлен, старый ещё держит страницу — предложить обновление.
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
  // Только если страница уже контролируется (это обновление между релизами):
  // первая загрузка страницы не должна перезагружать документ сразу после
  // установки SW — это дало бы лишний fetch и подёргивание содержимого.
  if (
    typeof window !== 'undefined' &&
    typeof navigator !== 'undefined' &&
    typeof navigator.serviceWorker?.controller === 'object' &&
    navigator.serviceWorker.controller
  ) {
    window.addEventListener('controllerchange', () => {
      if (typeof window.location?.reload === 'function') window.location.reload();
    });
  }
  return null;
}

// ── Запуск страницы ────────────────────────────────────────────────────────
//
// Запуск страницы: показать состояние (Telegram/initData/профиль) и собрать
// оболочку с нижним док (R2) в узле `#app`. Разметка берётся из `index.html`,
// текст ставится через `textContent` (никакого `innerHTML` с внешними данными —
// требование по XSS из ТЗ).
//
// Внизу док: ☰ (меню-лист) слева, переключатель 4 видов (Список / Матрица / Гант /
// Календ.) по центру, `+` справа (короткий тап → «Создать»; жест удержания — R6).
// Вид и тема сохраняются в localStorage (`plannir.view` / `plannir.theme`) и
// применяются к `body` классами `theme-light` и `compact`. Жест удержания `+` —
// R6 (сейчас короткий тап открывает «Создать»).
//
// Оболочка (какой экран показан) живёт здесь, а не в экранах: экраны не знают
// друг о друге, переходы делаются через `show()`.

const THEME_KEY = 'plannir.theme';
const VIEW_KEY = 'plannir.view';

/** Сопоставить id вида док-переключателя с id экрана для автозаполнения «Где». */
function screenIdFromView(view) {
  if (view === 'matrix') return 'matrix';
  if (view === 'cal') return 'calendar';
  if (view === 'gantt' || view === 'list') return 'backlog';
  return 'backlog';
}

/** Прочитать сохранённую тему/вид. Вне localStorage (SSR, старые вкладки) — дефолты. */
function loadPrefs() {
  try {
    return {
      theme: globalThis.localStorage?.getItem(THEME_KEY) ?? 'dark',
      view: globalThis.localStorage?.getItem(VIEW_KEY) ?? 'list',
    };
  } catch {
    return { theme: 'dark', view: 'list' };
  }
}

function savePref(key, value) {
  try {
    globalThis.localStorage?.setItem(key, value);
  } catch {
    // Хранилище недоступно (приватный режим) — тема/вид просто не сохраняются.
  }
}

/** Применить тему к body (класс `theme-light`) и сохранить её. */
function applyTheme(mode) {
  if (typeof document === 'undefined' || !document.body) return;
  document.body.classList.remove('theme-light', 'compact');
  if (mode === 'light') document.body.classList.add('theme-light');
  if (mode === 'compact') document.body.classList.add('compact');
  savePref(THEME_KEY, mode);
}

function isValidView(id) {
  // Единый источник правды — VIEW_IDS из экрана «Задачи» (nav.js лишь рисует кнопки).
  return VIEW_IDS.includes(id);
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

/** Показать состояние запуска на странице каркаса (сквозной путь и диагностика). */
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

  const state = await initTelegram();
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
  let syncRunner = null;
  const outbox = createOutbox({
    store: offlineStore,
    onChange: () => { void syncRunner?.process(); },
  });
  try {
    const profile = await client.post('/auth/whoami');
    diag.consentAt = profile?.consentAt ?? null;
    // Согласие проверяет сервер: без него список ответит 403 со ссылкой на
    // политику, и экран покажет это человеку (см. `components/states.js`).

    if (app) {
      const { view: savedView } = loadPrefs();
      const savedTheme = loadSavedTheme();
      const prefersDark = globalThis.matchMedia?.('(prefers-color-scheme: dark)')?.matches;
      let currentTheme = savedTheme ?? (state.mode === 'standalone' ? (prefersDark === false ? 'light' : 'dark') : 'dark');
      applyTheme(currentTheme);
      let view = isValidView(savedView) ? savedView : 'list';

      // Буфер последних 5 действий (§4) — общий для экрана обратной связи
      // и оболочки; оболочка пишет переходы, сам экран — свои действия.
      const actionBuffer = createActionBuffer(5);

      // Кнопка установки PWA (card t_5fcec58f): Chromium/Android генерирует
      // beforeinstallprompt, который оболочка перехватывает, а экран настроек
      // вызывает prompt() по кнопке. iOS событие не отдаёт — там подсказка
      // Share → Add to Home Screen (см. settings/index.js).
      let deferredInstallPrompt = null;
      if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
        window.addEventListener('beforeinstallprompt', (event) => {
          if (event && typeof event.preventDefault === 'function') {
            event.preventDefault();
          }
          deferredInstallPrompt = event;
        });
        window.addEventListener('appinstalled', () => {
          deferredInstallPrompt = null;
        });
      }

      const body = el('div', { className: 'shell-body' });
      const screens = {
        backlog: createBacklogScreen({
          client,
          data: dataLayer,
          container: body,
          outbox,
          view: isValidView(savedView) ? savedView : 'list',
        }),
        // После создания задачи показываем список: он и есть ответ на «что
        // получилось» (и обновление тянет свежие данные).
        create: createCreateScreen({ client, container: body, outbox, onCreated: () => show('backlog') }),
        voice: createVoiceScreen({ client, container: body, onApproved: () => show('backlog') }),
        calendar: createCalendarScreen({ client, data: dataLayer, container: body }),
        settings: createSettingsScreen({
          client,
          data: dataLayer,
          container: body,
          onFeedback: () => show('feedback-list'),
          standalone: isStandalone,
          getDeferredPrompt: () => deferredInstallPrompt,
          onLogout: async () => {
            clearDeviceToken();
            // 0.6.1-4: выход — заявка на вход тоже не нужна.
            clearPendingLogin();
            try {
              void offlineStore?.clear?.();
            } catch {
              // Очистка кэша — best effort.
            }
            if (typeof window !== 'undefined' && typeof window.location?.reload === 'function') {
              window.location.reload();
            }
          },
        }),
        feedback: createFeedbackScreen({
          client,
          mountNode: body,
          getCurrentScreen: () => screenIdFromView(view),
          currentRoute: () => `#${screenIdFromView(view)}`,
          getTheme: () => currentTheme,
          getViewport: () => ({
            w: globalThis.innerWidth ?? 0,
            h: globalThis.innerHeight ?? 0,
            dpr: globalThis.devicePixelRatio ?? 1,
          }),
          recentActions: actionBuffer,
          onBack: () => show('feedback-list'),
          onShowList: () => show('feedback-list'),
        }),
        'feedback-list': createFeedbackListScreen({
          client,
          mountNode: body,
          onBack: () => show('backlog'),
          onNew: () => show('feedback'),
        }),
      };

      // Листь — по одному на сессию: onClose и переходы в экраны закрывают его.
      let sheet = null;
      function closeSheet() {
        if (sheet) {
          sheet.close();
          sheet = null;
        }
      }

      function openMenuSheet() {
        closeSheet();
        const created = createMenuSheet({
          theme: currentTheme,
          onTheme: (mode) => {
            currentTheme = mode;
            applyTheme(mode);
          },
          onProfile: () => {
            closeSheet();
            show('settings');
          },
          onEmail: () => {
            closeSheet();
            show('calendar');
          },
          onFeedback: () => {
            closeSheet();
            show('feedback-list');
          },
          onClose: () => {
            sheet = null;
          },
        });
        sheet = created;
        document.body.append(created.root);
      }

      // R6: жесты кнопки «+» (тап / удержание 🎙 + пульс / свайп вверх 🔒).
      // Сперва пробный док, затем жесты — док нужна ссылка на жесты, а
      // жесты — ссылка на док (переключение режима «Отмена»).
      let gesture = null;
      const dock = createDock({
        view,
        onMenu: () => openMenuSheet(),
        onSelectView: (id) => {
          view = id;
          savePref(VIEW_KEY, id);
          dock.refresh(id);
          screens.backlog.setView?.(id);
        },
        // Кнопка «+» открывается жестом (onText → show('create')), а НЕ через
        // dock-onAdd: нативный click по кнопке после записи/отмены открывать
        // экран не должен (регресс 0.4.3).
        onCancel: () => gesture?.cancel(),
      });

      const addButton = dock.root.querySelector('[data-role="add"]');
      if (addButton) {
        gesture = attachAddGesture(addButton, {
          onText: () => show('create'),
          onVoiceRecorded: (result) => screens.voice.feedRecording(result),
          onUnsupported: () => show('voice'),
          onStateChange: (state) => dock.setRecording(state !== 'idle'),
        });
      }

      // ── Оффлайн-бейдж и FIFO-синхронизация (ТЗ §5.4–5.5) ───────────────
      const syncBadge = createSyncBadge();
      syncRunner = createSyncRunner({
        store: offlineStore,
        api: client,
        isOnline: () => (typeof navigator === 'undefined' || navigator.onLine !== false),
        onBadge: (state) => syncBadge.set(state),
        onConflict: async (conflict) => {
          const choice = await conflictAction({
            title: 'Задача изменилась на сервере',
            text: `Локальное изменение не применено — сервер уже отдал «${conflict.title}». Как поступить?`,
            serverUpdatedAt: conflict.serverUpdatedAt,
          });
          return choice; // 'keep-mine' | 'accept-server' | 'cancel'
        },
        onTaskSynced: async () => {
          // Свежая копия из кэша — перечитать список, показывая новые данные.
          try {
            await screens.backlog?.reload();
          } catch {
            // перезагрузка списка — best effort
          }
        },
      });
      syncRunner.start({ poll: true });
      void syncRunner.process();

      // «Нужна сеть»: экраны, требующие сети, показывают заглушку, а не экран
      // (ТЗ §5.4). При возврате сети — вернуться к нему.
      let currentScreenId = null;
      const onlineListener = () => {
        if (currentScreenId && NETWORK_GUARD_SCREENS.has(currentScreenId)) {
          show(currentScreenId).catch(() => {});
        }
      };
      if (typeof globalThis.addEventListener === 'function') {
        globalThis.addEventListener('online', onlineListener);
      }

      const shell = el('div', { className: 'shell', children: [syncBadge.root, body, dock.root] });
      mount(app, shell);

      // Standalone (PWA, §4.3): системный «Назад»/popstate — в «Список задач».
      // В Telegram — существующее поведение, не перехватываем.
      if (state.mode === 'standalone' && typeof window !== 'undefined' && typeof window.history?.pushState === 'function') {
        window.history.pushState({ plannir: 'standalone' }, '', window.location?.href ?? '/');
        window.addEventListener('popstate', () => {
          show('backlog').catch(() => {});
        });
      }

      async function show(id) {
        currentScreenId = id;
        actionBuffer.push(`nav:${id}`);
        const active = screens[id] ?? screens.backlog;
        if (NETWORK_GUARD_SCREENS.has(id) && typeof navigator !== 'undefined' && navigator.onLine === false) {
          // Экраны, требующие сети (голос, вложения, обратная связь, календарь,
          // профиль): «Нужна сеть» вместо экрана (ТЗ §5.4).
          const guard = networkGuard({ onRetry: () => show(id) });
          body.replaceChildren(guard.root);
          return;
        }
        await active.mount();
      }

      globalThis.plannir = {
        diag,
        client,
        screens,
        show,
        get screen() { return screens.backlog; },
        get view() { return view; },
      };
      await show('backlog');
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
