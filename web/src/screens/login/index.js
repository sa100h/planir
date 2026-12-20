//! Экран входа в PWA (0.6.0-5, ТЗ §6.1; 0.6.1-4 — возобновление заявки на iOS).
//!
//! Тонкий DOM-слой над бес-DOM контроллером `createLoginController`:
//! - клиент сам вызывает `/auth/pwa/start` (публичные роуты §3.2), получает
//!   код из бота, глубокая ссылка и `poll_interval`;
//! - опросит `getPwaStatus` через `setTimeout` по `poll_interval`;
//! - при `approved` сохраняет токен в `localStorage` (`planir.device_token`)
//!   и переходит на список задач (через `onAuthenticated` → перезагрузка);
//! - статусы pending/approved/rejected/expired — отдельные состояния.
//!
//! 0.6.1-4: заявка сохраняется в `localStorage` (`planir.pwa_pending`), чтобы
//! после выгрузки страницы на iOS (переход в Telegram) экран входа продолжил
//! опрос той же заявки — вход без нового кода. Deep link в standalone-режиме
//! строится как `tg://resolve?domain=…&start=pwa_<id>` (App-Handoff, не уводит
//! webview). Возврат в приложение (visibilitychange/pageshow/focus) немедлен-
//! но опрашивает статус.
//!
//! Контроллер не знает о DOM и `window` — его можно гонять в Node без jsdom,
//! поэтому unit-тесты проверяют логику (состояния, тайминги, вызовы API),
//! а DOM-рендер — через `createLoginScreen`.

import { el, mount } from '../../components/dom.js';
import { DEVICE_TOKEN_KEY, setDeviceToken } from '../../lib/device-token.js';
import {
  PENDING_LOGIN_KEY,
  clearPendingLogin,
  defaultStorage,
} from '../../lib/pending-login.js';
import {
  DEFAULT_POLL_MS,
  DEFAULT_EXPIRES_MS,
  classifyStatus,
  deriveDeviceName,
  formatCode,
} from './login-format.js';
import { createLoginPoll } from './login-poll.js';

export { DEVICE_TOKEN_KEY, PENDING_LOGIN_KEY };

export { formatCode, deriveDeviceName, classifyStatus };

/**
 * Бес-DOM контроллер экрана входа. Вызывающий код подписывается на состояния.
 *
 * Тонкая оболочка: состояние, подписчики, таймер и очистка хранилища живут здесь;
 * жизненный цикл заявки (start/tick/restart/pollNow) — в `login-poll.js`,
 * чистые помощники — в `login-format.js`.
 *
 * @param {object} deps
 * @param {object} deps.client клиент с `startPwaLogin` и `getPwaStatus`.
 * @param {(payload: {token?: string}) => void} [deps.onApproved] вызывается после
 *   `approved` (токен сохранён в localStorage перед вызовом).
 * @param {(token: string) => Promise<void>|void} [deps.persistToken] сохраняет токен
 *   (по умолчанию — `localStorage.setItem(planir.device_token, token)`).
 * @param {() => number} [deps.now] часы (для испытаний).
 * @param {typeof setTimeout} [deps.setTimeoutImpl] (для испытаний).
 * @param {typeof clearTimeout} [deps.clearTimeoutImpl] (для испытаний).
 * @param {number} [deps.maxElapsedMs] предел опроса (по ТЗ — 10 минут).
 * @param {object|null} [deps.storage] хранилище заявки на вход
 *   (`planir.pwa_pending`); по умолчанию `localStorage`, в Node — null.
 * @param {boolean} [deps.isStandalone] standalone-режим (PWA вне Telegram) —
 *   deep link строится как `tg://` вместо `https://t.me`.
 */
export function createLoginController({
  client,
  onApproved = null,
  persistToken = null,
  now = () => Date.now(),
  setTimeoutImpl = null,
  clearTimeoutImpl = null,
  maxElapsedMs = DEFAULT_EXPIRES_MS,
  storage = defaultStorage(),
  isStandalone = false,
} = {}) {
  if (!client || typeof client.startPwaLogin !== 'function' || typeof client.getPwaStatus !== 'function') {
    throw new Error('createLoginController: нужен клиент с startPwaLogin/getPwaStatus');
  }
  const delay = setTimeoutImpl ?? ((fn, ms) => globalThis.setTimeout(fn, ms));
  const cancel = clearTimeoutImpl ?? ((id) => globalThis.clearTimeout(id));
  const defaultPersist = (token) => {
    setDeviceToken(token); // Прогрев в private mode — не роняем экран.
  };
  const persist = persistToken ?? defaultPersist;

  const state = {
    phase: 'idle', // idle | starting | pending | approved | rejected | expired | stale | error
    code: null,
    deepLink: null,
    botUsername: null,
    requestId: null,
    pollMs: DEFAULT_POLL_MS,
    startedAt: null,
    expiresAt: null,
    message: null,
    notice: null,
    deviceName: null,
  };

  const listeners = new Set();
  let timer = null;
  let destroyed = false;

  const snapshot = () => ({ ...state });
  function notify() {
    const snap = snapshot();
    for (const fn of listeners) {
      try {
        fn(snap);
      } catch {
        // Подписчик не должен ронять незаметно контроллер.
      }
    }
  }

  function clearTimer() {
    if (timer !== null) {
      cancel(timer);
      timer = null;
    }
  }

  function clearPendingRecord() {
    clearPendingLogin(storage);
  }

  let tickFn = null;
  function schedule(ms) {
    clearTimer();
    timer = delay(() => {
      timer = null;
      void tickFn?.();
    }, Math.max(0, ms));
  }

  const poll = createLoginPoll({
    state,
    client,
    now,
    maxElapsedMs,
    storage,
    isStandalone,
    persist,
    onApproved,
    snapshot,
    notify,
    schedule,
    clearTimer,
    clearPendingRecord,
    isDestroyed: () => destroyed,
  });
  tickFn = poll.tick;

  function destroy() {
    destroyed = true;
    clearTimer();
    listeners.clear();
  }

  return {
    state,
    snapshot,
    subscribe(fn) {
      listeners.add(fn);
      try {
        fn(snapshot());
      } catch {
        // Подписчик не должен ронять стадию.
      }
      return () => listeners.delete(fn);
    },
    start: poll.start,
    restart: poll.restart,
    pollNow: poll.pollNow,
    destroy,
  };
}

/**
 * DOM-обёртка над контроллером: рисует экран и подписывает подписчика.
 *
 * @param {object} deps
 * @param {object} deps.client клиент API (с `startPwaLogin`/`getPwaStatus`).
 * @param {HTMLElement} deps.container контейнер, в который монтируется экран.
 * @param {string|null} [deps.notice] нотис над кодом (например «Сессия завершена…»).
 * @param {() => void} [deps.onAuthenticated] вызывается после `approved`
 *   (обычно — перезагрузка страницы).
 * @param {(token: string) => Promise<void>|void} [deps.persistToken]
 * @param {string|null} [deps.deviceName]
 * @param {() => number} [deps.now]
 * @param {typeof setTimeout} [deps.setTimeoutImpl]
 * @param {typeof clearTimeout} [deps.clearTimeoutImpl]
 * @param {boolean} [deps.isStandalone] standalone-режим (PWA вне Telegram).
 *   По умолчанию — автодетект `navigator.standalone`/`display-mode: standalone`.
 * @param {object|null} [deps.storage] хранилище заявки на вход
 *   (`planir.pwa_pending`); по умолчанию `localStorage`.
 */
export function createLoginScreen({
  client,
  container,
  notice = null,
  onAuthenticated = null,
  persistToken = null,
  deviceName = null,
  now = () => Date.now(),
  setTimeoutImpl = null,
  clearTimeoutImpl = null,
  isStandalone = null,
  storage = defaultStorage(),
} = {}) {
  if (!container) {
    throw new Error('createLoginScreen: нужен контейнер');
  }
  const standalone = isStandalone ?? (
    typeof window !== 'undefined' && (
      window.navigator?.standalone === true ||
      (typeof window.matchMedia === 'function' && window.matchMedia('(display-mode: standalone)')?.matches === true)
    )
  );
  const fallbackPersist = (token) => {
    setDeviceToken(token); // Приватный режим — не критично.
  };
  const controller = createLoginController({
    client,
    now,
    setTimeoutImpl,
    clearTimeoutImpl,
    isStandalone: standalone,
    storage,
    onApproved: () => {
      try {
        onAuthenticated?.();
      } catch {
        // Подписчик не должен ронять экран.
      }
    },
    persistToken: persistToken ?? fallbackPersist,
  });

  // ── Статическая каркас-структура ──────────────────────────────────────
  const titleEl = el('h1', { className: 'login-title', text: 'Планир' });
  const subtitleEl = el('p', { className: 'login-subtitle state-hint', text: 'Вход по коду из Telegram' });
  const noticeEl = el('p', { className: 'login-notice', attrs: { role: 'status', 'aria-live': 'polite' } });
  noticeEl.hidden = true;
  const codeEl = el('div', { className: 'login-code', attrs: { 'aria-live': 'polite' }, text: '—— ——' });
  const codeHintEl = el('p', { className: 'login-code-hint state-hint' });
  const statusEl = el('p', { className: 'login-status state-hint' });
  const botBtn = el('a', {
    className: 'login-bot button button-primary',
    text: 'Открыть бота в Telegram',
    attrs: { target: '_blank', rel: 'noopener noreferrer', type: 'button', role: 'button' },
  });
  const retryBtn = el('button', {
    className: 'login-retry button button-ghost',
    text: 'Получить новый код',
    attrs: { type: 'button' },
  });
  const footnoteEl = el('p', { className: 'login-footnote state-hint' });
  const card = el('div', {
    className: 'login-card',
    children: [titleEl, subtitleEl, noticeEl, codeEl, codeHintEl, statusEl, botBtn, retryBtn, footnoteEl],
  });

  retryBtn.addEventListener('click', () => {
    void controller.restart();
  });

  // 0.6.1-4: возврат в приложение — немедленный опрос (а не ждать poll_interval).
  const onVisible = () => {
    if (typeof document === 'undefined' || document.visibilityState !== 'visible') return;
    controller.pollNow();
  };
  const onPageShow = () => controller.pollNow();
  const onFocus = () => controller.pollNow();
  if (typeof document !== 'undefined' && typeof document.addEventListener === 'function') {
    document.addEventListener('visibilitychange', onVisible);
  }
  if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
    window.addEventListener('pageshow', onPageShow);
    window.addEventListener('focus', onFocus);
  }

  let lastDeepLink = null;
  function renderState(snap) {
    codeEl.textContent = snap.code ? formatCode(snap.code) : '—— ——';
    codeHintEl.textContent = snap.code
      ? `Введите этот код боту или нажмите «Войти» в сообщении бота`
        + (snap.botUsername ? `. Или отправьте код боту @${snap.botUsername} вручную` : '')
      : '';
    if (snap.notice) {
      noticeEl.textContent = snap.notice;
      noticeEl.hidden = false;
    } else {
      noticeEl.hidden = true;
      noticeEl.textContent = '';
    }
    statusEl.textContent = snap.message ?? '';
    titleEl.textContent = 'Планир';
    subtitleEl.textContent = 'Вход по коду из Telegram';
    codeHintEl.hidden = !(snap.code && snap.phase !== 'starting' && snap.phase !== 'approved');
    footnoteEl.textContent = snap.phase === 'pending'
      ? 'Откройте бота, нажмите «Одобрить» — затем вернитесь в приложение.'
      : snap.phase === 'approved'
        ? 'Вход в PWA — переходим…'
        : 'Код действителен 10 минут. Попросите новый, если устарел.';
    if (snap.deepLink) {
      lastDeepLink = snap.deepLink;
      botBtn.setAttribute('href', snap.deepLink);
      botBtn.setAttribute('target', '_blank');
      botBtn.setAttribute('rel', 'noopener noreferrer');
      botBtn.hidden = false;
    } else {
      botBtn.hidden = true;
    }
    const canRetry = snap.phase === 'pending' || snap.phase === 'rejected' || snap.phase === 'expired' || snap.phase === 'error';
    retryBtn.hidden = !canRetry;
    botBtn.hidden = !snap.deepLink || snap.phase === 'approved' || snap.phase === 'starting';
  }

  const root = el('div', { className: 'screen screen-login', children: [card] });
  mount(container, root);
  const unsubscribe = controller.subscribe(renderState);
  void controller.start({ notice, deviceName });

  return {
    reload() {
      return controller.restart({ notice, deviceName });
    },
    restart() {
      return controller.restart();
    },
    pollNow() {
      return controller.pollNow();
    },
    destroy() {
      if (typeof document !== 'undefined' && typeof document.removeEventListener === 'function') {
        document.removeEventListener('visibilitychange', onVisible);
      }
      if (typeof window !== 'undefined' && typeof window.removeEventListener === 'function') {
        window.removeEventListener('pageshow', onPageShow);
        window.removeEventListener('focus', onFocus);
      }
      unsubscribe();
      controller.destroy();
    },
    controller,
    root,
  };
}
