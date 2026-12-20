//! Жизненный цикл заявки на вход (0.6.6-5): старт/resume заявки, опрос статуса
//! по таймеру, завершение и рестарт. Всё это — вне `createLoginController`,
//! который остаётся тонкой оболочкой над чистым состоянием и подписчиками.

import {
  readPendingLogin,
  savePendingLogin,
} from '../../lib/pending-login.js';
import {
  buildLink,
  clampPollMs,
  deriveDeviceName,
} from './login-format.js';
import { createLoginTick } from './login-tick.js';

/**
 * Создать жизненный цикл заявки на вход.
 *
 * @param {object} deps
 * @param {object} deps.state разделяемое состояние контроллера (мутируется на месте).
 * @param {object} deps.client клиент с `startPwaLogin` и `getPwaStatus`.
 * @param {() => number} deps.now часы (для испытаний).
 * @param {number} deps.maxElapsedMs предел опроса (по ТЗ — 10 минут).
 * @param {object|null} deps.storage хранилище заявки на вход.
 * @param {boolean} deps.isStandalone standalone-режим (PWA вне Telegram).
 * @param {(token: string) => Promise<void>|void} deps.persist сохраняет токен.
 * @param {(payload: {token?: string}) => void} [deps.onApproved] после `approved`.
 * @param {() => object} deps.snapshot снимок состояния.
 * @param {() => void} deps.notify оповестить подписчиков.
 * @param {(ms: number) => void} deps.schedule поставить опрос на таймер.
 * @param {() => void} deps.clearTimer отменить таймер опроса.
 * @param {() => void} deps.clearPendingRecord очистить сохранённую заявку.
 * @param {() => boolean} deps.isDestroyed контроллер уничтожен.
 */
export function createLoginPoll({
  state,
  client,
  now,
  maxElapsedMs,
  storage,
  isStandalone,
  persist,
  onApproved = null,
  snapshot,
  notify,
  schedule,
  clearTimer,
  clearPendingRecord,
  isDestroyed,
}) {
  const resuming = { value: false };

  async function start({ notice = null, deviceName = null, forceFresh = false } = {}) {
    if (isDestroyed()) return snapshot();
    clearTimer();
    resuming.value = false;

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
        state.deepLink = buildLink(saved.requestId, saved.botUsername, saved.deepLink, isStandalone);
        state.expiresAt = saved.expiresAt;
        state.startedAt = now();
        state.pollMs = clampPollMs(saved.pollInterval);
        state.message = 'Ожидаем подтверждение…';
        resuming.value = true;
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
      if (isDestroyed()) return snapshot();
      state.phase = 'error';
      state.message = error?.userMessage ?? 'Не удалось начать вход.';
      notify();
      return snapshot();
    }
    if (isDestroyed()) return snapshot();

    state.requestId = data?.request_id ?? null;
    state.code = data?.code ?? null;
    state.botUsername = data?.bot_username ?? null;
    state.deepLink = buildLink(
      state.requestId,
      state.botUsername,
      data?.deep_link ?? null,
      isStandalone,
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

  const tick = createLoginTick({
    state,
    client,
    now,
    persist,
    onApproved,
    clearPendingRecord,
    notify,
    schedule,
    isDestroyed,
    resuming,
    getStart: () => start,
  });

  function restart({ notice = state.notice, deviceName = state.deviceName } = {}) {
    // Явный «получить новый код» — всегда новая заявка, иначе resume снова
    // продолжил бы прежнюю заявку вместо создания новой.
    return start({ notice, deviceName, forceFresh: true });
  }

  /** Немедленный опрос статуса (возврат в приложение), не ждёт таймера. */
  function pollNow() {
    if (isDestroyed() || state.phase !== 'pending') return;
    clearTimer();
    void tick();
  }

  return {
    start,
    tick,
    restart,
    pollNow,
  };
}
