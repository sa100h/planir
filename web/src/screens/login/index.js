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
  buildDeepLink,
  clearPendingLogin,
  defaultStorage,
  readPendingLogin,
  savePendingLogin,
} from '../../lib/pending-login.js';

const DEFAULT_POLL_MS = 2000;
const DEFAULT_EXPIRES_MS = 10 * 60 * 1000;
const MAX_POLL_MS = 30 * 1000;
const MIN_POLL_MS = 250;

export { DEVICE_TOKEN_KEY, PENDING_LOGIN_KEY };

/** «482913» → «482 913». */
export function formatCode(code) {
  const digits = String(code ?? '').replace(/\D/g, '');
  if (digits.length < 4) return digits;
  return `${digits.slice(0, 3)} ${digits.slice(3)}`;
}

/** Название устройства из user-agent («iOS · Safari», «Android · Chrome»). */
export function deriveDeviceName(nav) {
  const ua = String(nav?.userAgent ?? '');
  let os = null;
  if (/iPhone|iPad|iPod/i.test(ua)) os = 'iOS';
  else if (/Android/i.test(ua)) os = 'Android';
  else if (/Mac OS X/i.test(ua)) os = 'macOS';
  else if (/Windows/i.test(ua)) os = 'Windows';
  else if (/Linux/i.test(ua)) os = 'Linux';
  let browser = null;
  if (/Edg\//i.test(ua)) browser = 'Edge';
  else if (/OPR\//i.test(ua)) browser = 'Opera';
  else if (/Chrome\//i.test(ua)) browser = 'Chrome';
  else if (/Firefox\//i.test(ua)) browser = 'Firefox';
  else if (/Safari\//i.test(ua)) browser = 'Safari';
  if (os && browser) return `${os} · ${browser}`;
  if (os) return os;
  if (browser) return browser;
  return 'Устройство';
}

/** Классифицировать статус из `GET /auth/pwa/status`. */
export function classifyStatus(status) {
  switch (status) {
    case 'pending':
      return { kind: 'pending', message: 'Ожидаем подтверждение…' };
    case 'approved':
      return { kind: 'approved', message: 'Вход подтверждён. Переходим…' };
    case 'rejected':
      return { kind: 'rejected', message: 'Вход отменён. Попробовать снова' };
    case 'expired':
      return { kind: 'expired', message: 'Код устарел. Получить новый' };
    case 'consumed':
      // Токен уже был отдан второму запросу (гонка двух опросов). Показываем
      // как устаревший код — пользователь создаёт новый запрос.
      return { kind: 'stale', message: 'Код устарел. Получить новый' };
    default:
      return { kind: 'error', message: 'Неизвестный статус ответа. Попробовать снова.' };
  }
}

function clampPollMs(interval) {
  const seconds = Number(interval);
  if (!Number.isFinite(seconds) || seconds <= 0) return DEFAULT_POLL_MS;
  return Math.min(Math.max(seconds * 1000, MIN_POLL_MS), MAX_POLL_MS);
}

/**
 * Бес-DOM контроллер экрана входа. Вызывающий код подписывается на состояния.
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
  let resuming = false;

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

  function schedule(ms) {
    clearTimer();
    timer = delay(() => {
      timer = null;
      void tick();
    }, Math.max(0, ms));
  }

  function clearPendingRecord() {
    clearPendingLogin(storage);
  }

  function buildLink(requestId, botUsername, fallbackDeepLink) {
    const tg = buildDeepLink({ requestId, botUsername, standalone: isStandalone });
    if (tg) return tg;
    // Запасной вариант — глубокую ссылку сервера (если она есть).
    if (fallbackDeepLink) return fallbackDeepLink;
    if (!isStandalone && botUsername) {
      // Тот же https-путь, но на случай, если buildDeepLink отказал.
      return buildDeepLink({ requestId, botUsername, standalone: false });
    }
    return null;
  }

  async function start({ notice = null, deviceName = null, forceFresh = false } = {}) {
    if (destroyed) return snapshot();
    clearTimer();
    resuming = false;

    // 0.6.1-4: до создания новой заявки — продолжить сохранённую.
    if (!forceFresh) {
      const saved = readPendingLogin(storage);
      if (saved && saved.expiresAt != null && saved.expiresAt > now()) {
        state.phase = 'pending';
        state.notice = notice ?? null;
        state.deviceName = deviceName ?? state.deviceName ?? deriveDeviceName(globalThis.navigator);
        state.requestId = saved.requestId;
        state.code = saved.code;
        state.botUsername = saved.botUsername ?? null;
        state.deepLink = buildLink(saved.requestId, saved.botUsername, saved.deepLink);
        state.expiresAt = saved.expiresAt;
        state.startedAt = now();
        state.pollMs = clampPollMs(saved.pollInterval);
        state.message = 'Ожидаем подтверждение…';
        resuming = true;
        notify();
        schedule(state.pollMs);
        return snapshot();
      }
      if (saved) {
        // Истекшая/битая заявка — очистить и начать новую.
        clearPendingRecord();
      }
    } else {
      clearPendingRecord();
    }

    state.phase = 'starting';
    state.message = null;
    state.notice = notice ?? null;
    state.deviceName = deviceName ?? deriveDeviceName(globalThis.navigator);
    state.code = null;
    state.deepLink = null;
    state.botUsername = null;
    state.requestId = null;
    state.startedAt = null;
    state.expiresAt = null;
    notify();

    let data;
    try {
      data = await client.startPwaLogin(state.deviceName);
    } catch (error) {
      if (destroyed) return snapshot();
      state.phase = 'error';
      state.message = error?.userMessage ?? 'Не удалось начать вход.';
      notify();
      return snapshot();
    }
    if (destroyed) return snapshot();

    state.requestId = data?.request_id ?? null;
    state.code = data?.code ?? null;
    state.botUsername = data?.bot_username ?? null;
    state.deepLink = buildLink(
      state.requestId,
      state.botUsername,
      data?.deep_link ?? null,
    );
    state.pollMs = clampPollMs(data?.poll_interval);
    state.startedAt = now();
    const expiresIn = Number(data?.expires_in);
    const expiresMs = Number.isFinite(expiresIn) && expiresIn > 0 ? expiresIn * 1000 : maxElapsedMs;
    state.expiresAt = Math.min(state.startedAt + expiresMs, state.startedAt + maxElapsedMs);
    state.phase = 'pending';
    state.message = 'Ожидаем подтверждение…';
    // 0.6.1-4: сохранить заявку, чтобы после перезагрузки resume продолжил её.
    if (state.requestId && state.code) {
      savePendingLogin(storage, {
        requestId: state.requestId,
        code: state.code,
        botUsername: state.botUsername,
        deepLink: data?.deep_link ?? null,
        expiresAt: state.expiresAt,
        pollInterval: data?.poll_interval ?? null,
      });
    }
    notify();
    schedule(state.pollMs);
    return snapshot();
  }

  async function tick() {
    if (destroyed || state.phase !== 'pending') return;
    if (!state.requestId) {
      state.phase = 'error';
      state.message = 'Не удалось получить код.';
      clearPendingRecord();
      notify();
      return;
    }
    if (now() >= state.expiresAt) {
      state.phase = 'expired';
      state.message = 'Код устарел. Получить новый';
      clearPendingRecord();
      notify();
      if (resuming) {
        // 0.6.1-4: resume истёк — очистить и начать новую заявку.
        resuming = false;
        void start();
      }
      return;
    }

    let data;
    try {
      data = await client.getPwaStatus(state.requestId);
    } catch (error) {
      // Сетевая ошибка опроса не должна ронять экран — пробуем ещё.
      if (destroyed) return;
      state.phase = 'pending';
      state.message = 'Нет ответа сервера. Повтор…';
      notify();
      schedule(Math.max(state.pollMs, 1500));
      return;
    }
    if (destroyed) return;

    const classified = classifyStatus(data?.status);
    if (classified.kind === 'approved') {
      const token = data?.token;
      if (token) {
        try {
          await persist(token);
        } catch {
          // localStorage недоступен — переход произойдёт через reload,
          // и пользователь по-прежнему попадёт в список задач.
        }
      }
      clearPendingRecord();
      state.phase = 'approved';
      state.message = classified.message;
      notify();
      try {
        onApproved?.({ token: token ?? null, requestId: state.requestId });
      } catch {
        // Подписчик не должен ронять контроллер.
      }
      return;
    }
    if (classified.kind === 'rejected' || classified.kind === 'expired' || classified.kind === 'stale') {
      clearPendingRecord();
      state.phase = classified.kind === 'stale' ? 'expired' : classified.kind;
      state.message = classified.message;
      notify();
      if (resuming) {
        // 0.6.1-4: resume показал терминальный статус — начать новую заявку.
        resuming = false;
        void start();
      }
      return;
    }
    if (classified.kind === 'error') {
      clearPendingRecord();
      state.phase = 'error';
      state.message = classified.message;
      notify();
      return;
    }
    // pending — продолжаем опрос
    state.message = classified.message;
    notify();
    schedule(state.pollMs);
  }

  function restart({ notice = state.notice, deviceName = state.deviceName } = {}) {
    // Явный «получить новый код» — всегда новая заявка, иначе resume снова
    // продолжил бы прежнюю заявку вместо создания новой.
    return start({ notice, deviceName, forceFresh: true });
  }

  /** Немедленный опрос статуса (возврат в приложение), не ждёт таймера. */
  function pollNow() {
    if (destroyed || state.phase !== 'pending') return;
    clearTimer();
    void tick();
  }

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
    start,
    restart,
    pollNow,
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
