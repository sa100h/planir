//! Отрисовка состояния «Нужна сеть» (ТЗ §5.4): экраны, требующие сети
//! (голос, вложения, обратная связь, календарь, профиль), показывают
//! эту заглушку вместо своего содержимого, когда устройство offline.
//!
//! Заглушка не блокирует остальные экраны (список и создание задач — офлайн-доступны).

import { el } from './dom.js';

export const NETWORK_GUARD_SCREENS = new Set(['voice', 'feedback', 'feedback-list', 'calendar', 'settings']);

/**
 * Панель «Нужна сеть». Возвращает { root, retry } — root вставляется в тело
 * экрана, retry перезапрашивает экран (например, после возврата сети).
 *
 * @param {object} options
 * @param {string} [options.text] пояснение под заголовком.
 * @param {() => void} [options.onRetry] обработчик кнопки «Повторить».
 */
export function networkGuard({ text = 'Подключитесь к интернету, чтобы продолжить.', onRetry = null } = {}) {
  const retry = () => { if (typeof onRetry === 'function') onRetry(); };
  const root = el('div', {
    className: 'network-guard',
    attrs: { role: 'status', 'aria-live': 'polite' },
    children: [
      el('p', { className: 'state-title', text: 'Нужна сеть' }),
      text ? el('p', { className: 'state-hint', text }) : null,
      el('button', {
        className: 'button',
        attrs: { type: 'button', 'data-role': 'network-guard-retry' },
        text: 'Повторить',
        on: { click: retry },
      }),
    ].filter(Boolean),
  });
  return { root, retry };
}
