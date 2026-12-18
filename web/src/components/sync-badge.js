//! Бейдж синхронизации (ТЗ §5.5): «Офлайн · N» / «Синхронизация…» / скрыт,
//! когда всё сохранено. Рисуется в потоке оболочки (не position:absolute),
//! поэтому не перекрывает док — спектр иконок не заводится, текст + точка.
//!
//! Тестовая модель: el() из dom.js (без настоящей разметки браузера).

import { el } from './dom.js';

export const BADGE_STATES = ['offline', 'syncing', 'synced'];

/**
 * Создать узел бейджа. Возвращает объект { root, set(state), clear(), hidden }.
 *
 * @param {object} [options]
 * @returns {{ root: any, set: (state: {kind: string, text: string, pendingCount?: number}) => void, clear: () => void, hidden: () => boolean }}
 */
export function createSyncBadge() {
  const root = el('div', {
    className: 'sync-badge',
    attrs: { role: 'status', 'aria-live': 'polite', 'data-role': 'sync-badge' },
  });
  let hidden = true;
  let current = null;

  function set(state) {
    const kind = state?.kind ?? 'synced';
    const text = state?.text ?? '';
    const isHidden = !kind || kind === 'synced';
    hidden = isHidden;
    current = { kind, text };
    root.classList.toggle?.('visible', !isHidden);
    root.classList.toggle?.('sync-badge--offline', kind === 'offline');
    root.classList.toggle?.('sync-badge--syncing', kind === 'syncing');
    root.textContent = isHidden ? '' : text;
  }

  function clear() {
    hidden = true;
    current = null;
    root.classList.remove?.('visible');
    root.classList.remove?.('sync-badge--offline');
    root.classList.remove?.('sync-badge--syncing');
    root.textContent = '';
  }

  function renderHidden() {
    return hidden;
  }

  return { root, set, clear, hidden: renderHidden, current: () => current };
}
