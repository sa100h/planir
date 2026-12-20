//! Последняя ожидающая заявка на вход PWA (0.6.1-4, ТЗ §6.1).
//!
//! На iOS страница входа может выгрузиться при переходе в Telegram
//! (web→app handoff): таймер опроса гаснет вместе со страницей, а
//! `request_id` теряется — пользователь после возврата создаёт новый код,
//! а подтверждённая заявка осиротеет (`approved`, `consumed_at IS NULL`).
//!
//! Здесь заявка хранится в localStorage отдельным ключом (не токен), чтобы
//! после возврата/перезагрузки экран входа продолжил опрос той же заявки и
//! подхватил её при `approved` — вход без нового кода.
//!
//! Ключ отдельного хранилища (`planir.pwa_pending`) — то же правило, что у
//! токена: никаких секретных данных, только публичные поля заявки.
//! Всё, что можно прочитать/записать, ломается тихо (private mode).

export const PENDING_LOGIN_KEY = 'planir.pwa_pending';

/** Хранилище по умолчанию: localStorage браузера, иначе null (Node-тесты). */
export function defaultStorage() {
  try {
    return globalThis.localStorage ?? null;
  } catch {
    return null;
  }
}

export function safeStorage(storage) {
  if (!storage) return null;
  try {
    if (
      typeof storage.getItem === 'function' &&
      typeof storage.setItem === 'function' &&
      typeof storage.removeItem === 'function'
    ) {
      return storage;
    }
  } catch {
    return null;
  }
  return null;
}

/**
 * Deep link для «Открыть бота в Telegram».
 * В standalone-режиме (PWA вне Telegram) — TG-приложение через tg://resolve
 * (не уводит webview в Safari/новую вкладку); иначе — https-ссылка бота.
 *
 * @param {object} args
 * @param {string} args.requestId id заявки.
 * @param {string|null} [args.botUsername] без ведущего @ (из ответа старта).
 * @param {boolean} [args.standalone] standalone-режим (PWA).
 * @returns {string|null} ссылка или null, если username неизвестен.
 */
export function buildDeepLink({ requestId, botUsername, standalone = false } = {}) {
  if (!requestId) return null;
  const start = `pwa_${requestId}`;
  const username = botUsername ? String(botUsername).trim().replace(/^@/, '') : '';
  if (!username) return null;
  if (standalone) {
    return `tg://resolve?domain=${encodeURIComponent(username)}&start=${encodeURIComponent(start)}`;
  }
  return `https://t.me/${encodeURIComponent(username)}?start=${encodeURIComponent(start)}`;
}

/**
 * Прочитать сохранённую заявку. Возвращает null при отсутствии/битом JSON
 * или без request_id+code.
 *
 * @param {object|null} storage
 * @returns {{requestId: string, code: string, botUsername: string|null, deepLink: string|null,
 *   expiresAt: number|null, pollInterval: number|null}|null}
 */
export function readPendingLogin(storage, now = Date.now()) {
  const s = safeStorage(storage);
  if (!s) return null;
  try {
    const raw = s.getItem(PENDING_LOGIN_KEY);
    if (!raw) return null;
    const rec = JSON.parse(raw);
    if (!rec || typeof rec !== 'object') return null;
    if (!rec.request_id || !rec.code) return null;
    const expiresAt = Number(rec.expires_at);
    // Истёкшая заявка — выбросить запись, чтобы resume не продолжил её.
    if (rec.expires_at != null && Number.isFinite(expiresAt) && expiresAt <= now) {
      try {
        s.removeItem(PENDING_LOGIN_KEY);
      } catch {
        // private mode — запись могла остаться, но read всё равно отдаёт null.
      }
      return null;
    }
    return {
      requestId: String(rec.request_id),
      code: String(rec.code),
      botUsername: rec.bot_username ? String(rec.bot_username) : null,
      deepLink: rec.deep_link ? String(rec.deep_link) : null,
      expiresAt: Number.isFinite(expiresAt) ? expiresAt : null,
      pollInterval: Number.isFinite(Number(rec.poll_interval)) ? Number(rec.poll_interval) : null,
    };
  } catch {
    return null;
  }
}

/**
 * Сохранить заявку. Возвращает true при успехе.
 * expiresAt — unix ms (локальное истечение); null — не хранить.
 */
export function savePendingLogin(storage, record) {
  const s = safeStorage(storage);
  if (!s || !record || !record.requestId || !record.code) return false;
  try {
    s.setItem(
      PENDING_LOGIN_KEY,
      JSON.stringify({
        request_id: record.requestId,
        code: record.code,
        bot_username: record.botUsername ?? null,
        deep_link: record.deepLink ?? null,
        expires_at: record.expiresAt ?? null,
        poll_interval: record.pollInterval ?? null,
      }),
    );
    return true;
  } catch {
    return false;
  }
}

export function clearPendingLogin(storage) {
  const s = safeStorage(storage);
  if (!s) return;
  try {
    s.removeItem(PENDING_LOGIN_KEY);
  } catch {
    // private mode — ничего не роняем.
  }
}
