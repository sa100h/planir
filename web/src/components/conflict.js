//! Диалог конфликта 409 (ТЗ §5.5): локальное изменение не применено, сервер
//! отдал свою версию задачи. Выбор: «Оставить моё» (повторить с новой базой)
//! или «Принять серверное» (переписать кэш ответом сервера).
//!
//! Аналогично `confirm.js` использует `<dialog>` с запасным путём.

import { el } from './dom.js';

/**
 * Спросить, что сделать с конфликтом.
 *
 * @param {object} options
 * @param {string} options.title заголовок конфликта.
 * @param {string} [options.text] пояснение (что изменилось и кому принадлежит).
 * @param {string} [options.serverUpdatedAt] `updatedAt` серверной версии (ISO).
 * @returns {Promise<'keep-mine'|'accept-server'|'cancel'>}
 */
export function conflictAction({ title, text = '', serverUpdatedAt = null }) {
  const serverLine = serverUpdatedAt ? `Серверная версия обновлена ${formatServerTime(serverUpdatedAt)}.` : '';
  const fullText = [text, serverLine].filter(Boolean).join(' ');
  return new Promise((resolve) => {
    if (typeof document.createElement('dialog').showModal !== 'function') {
      const panel = el('div', {
        className: 'confirm-fallback',
        attrs: { role: 'alertdialog' },
        children: [
          el('p', { className: 'state-title', text: title }),
          fullText ? el('p', { className: 'state-hint', text: fullText }) : null,
          el('div', {
            className: 'button-row',
            children: [
              el('button', {
                className: 'button',
                text: 'Оставить моё',
                attrs: { type: 'button', 'data-role': 'keep-mine' },
                on: { click: () => { panel.remove(); resolve('keep-mine'); } },
              }),
              el('button', {
                className: 'button button-primary',
                text: 'Принять серверное',
                attrs: { type: 'button', 'data-role': 'accept-server' },
                on: { click: () => { panel.remove(); resolve('accept-server'); } },
              }),
            ],
          }),
        ],
      });
      document.body.append(panel);
      return;
    }

    const dialog = el('dialog', {
      className: 'confirm',
      children: [
        el('p', { className: 'state-title', text: title }),
        fullText ? el('p', { className: 'state-hint', text: fullText }) : null,
        el('div', {
          className: 'button-row',
          children: [
            el('button', {
              className: 'button button-ghost',
              text: 'Оставить моё',
              attrs: { type: 'button', 'data-role': 'keep-mine' },
              on: { click: () => dialog.close('keep-mine') },
            }),
            el('button', {
              className: 'button button-primary',
              text: 'Принять серверное',
              attrs: { type: 'button', 'data-role': 'accept-server' },
              on: { click: () => dialog.close('accept-server') },
            }),
          ],
        }),
      ],
    });

    dialog.addEventListener('close', () => {
      const choice = dialog.returnValue === 'keep-mine' ? 'keep-mine'
        : dialog.returnValue === 'accept-server' ? 'accept-server'
        : 'cancel';
      dialog.remove();
      resolve(choice);
    });
    document.body.append(dialog);
    dialog.showModal();
  });
}

function formatServerTime(iso) {
  try {
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return '';
    return d.toLocaleString();
  } catch {
    return '';
  }
}
