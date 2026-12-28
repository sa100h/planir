//! Undo-тост: всплывающее уведомление с кнопкой «Вернуть» (0.7.11-fix).
//!
//! Один активный тост: повторный show вытесняет предыдущий. При busy
//! onUndo откладывается и вызывается послеBusy.

import { el } from './dom.js';

/** Время жизни тоста до автоскрытия (мс). */
export const UNDO_TOAST_MS = 5000;

/** Единственный активный тост (для вытеснения). */
let activeToast = null;

/** Отложенный undo — вызывается после busy. */
let pendingUndoCallback = null;

/**
 * Показать undo-тост.
 *
 * @param {object} options
 * @param {string} options.text заголовок (например «Задача выполнена»).
 * @param {() => void|Promise<void>} [options.onUndo] «Вернуть».
 * @param {() => boolean} [options.isBusy] если true — отложить undo.
 * @param {number} [options.ms=UNDO_TOAST_MS] время до автоскрытия.
 * @returns {{root: HTMLElement, dismiss: () => void}}
 */
export function showUndoToast({ text, onUndo, isBusy, ms = UNDO_TOAST_MS } = {}) {
  // Вытеснить предыдущий тост
  if (activeToast) {
    activeToast.dismiss();
  }

  let timer = null;
  let root = null;

  const dismiss = () => {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
    const own = root;
    own?.remove?.();
    root = null;
    if (activeToast && activeToast.root === own) {
      activeToast = null;
    }
  };

  const doUndo = () => {
    if (isBusy && isBusy()) {
      // Отложить undo — вызывается через flushPendingUndo после busy
      pendingUndoCallback = onUndo;
      dismiss();
      return;
    }
    onUndo?.();
    dismiss();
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
        on: { click: doUndo },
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
  activeToast = { root, dismiss };

  if (ms > 0) {
    timer = setTimeout(dismiss, ms);
  }

  return { root, dismiss };
}

/** Вызвать отложенный undo после busy (из index.js в finally). */
export function flushPendingUndo() {
  if (pendingUndoCallback) {
    const cb = pendingUndoCallback;
    pendingUndoCallback = null;
    cb();
  }
}