//! Undo-тост: всплывающее уведомление с кнопкой «Вернуть» (0.7.11).
//!
//! Показывается после действия (свайп «выполнено», перенос в квадранте),
//! исчезает через UNSYNC_UNDO_MS или при нажатии «×».

import { el } from './dom.js';

/** Время жизни тоста до автоскрытия (мс). */
export const UNDO_TOAST_MS = 5000;

/**
 * Показать undo-тост.
 *
 * @param {object} options
 * @param {string} options.text заголовок (например «Задача выполнена»).
 * @param {() => void} [options.onUndo] «Вернуть».
 * @param {number} [options.ms=UNDO_TOAST_MS] время до автоскрытия.
 * @returns {{root: HTMLElement, dismiss: () => void}}
 */
export function showUndoToast({ text, onUndo, ms = UNDO_TOAST_MS } = {}) {
  let timer = null;
  let root = null;

  const dismiss = () => {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
    root?.remove?.();
    root = null;
  };

  root = el('div', {
    className: 'undo-toast',
    attrs: { role: 'status', 'aria-live': 'polite' },
    children: [
      el('span', { className: 'undo-toast-text', text }),
      el('button', {
        className: 'undo-toast-btn',
        text: 'Вернуть',
        attrs: { type: 'button', 'aria-label': 'Вернуть' },
        on: { click: () => { onUndo?.(); dismiss(); } },
      }),
      el('button', {
        className: 'undo-toast-close',
        text: '×',
        attrs: { type: 'button', 'aria-label': 'Закрыть' },
        on: { click: dismiss },
      }),
    ],
  });

  document.body?.append?.(root);

  if (ms > 0) {
    timer = setTimeout(dismiss, ms);
  }

  return { root, dismiss };
}