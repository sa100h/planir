//! Подтверждение удаления (P7-T2).
//!
//! Диалог на `<dialog>.showModal()` — так подтверждение блокирует взаимодействие
//! со списком и работает в webview клиентов Telegram. Если `<dialog>` недоступен
//! (очень старый движок), показываем встроенную панель внутри страницы: удаление
//! без подтверждения не выполняется никогда.

import { el } from './dom.js';

/**
 * Спросить подтверждение.
 *
 * @param {object} options
 * @param {string} options.title заголовок диалога.
 * @param {string} [options.text] пояснение (что именно произойдёт).
 * @param {string} [options.confirmLabel] подпись подтверждающей кнопки.
 * @returns {Promise<boolean>} `true` — пользователь подтвердил.
 */
export function confirmAction({ title, text = '', confirmLabel = 'Удалить' }) {
  return new Promise((resolve) => {
    if (typeof document.createElement('dialog').showModal !== 'function') {
      // Запасной путь: встроенная панель вместо модального окна.
      const panel = el('div', {
        className: 'confirm-fallback',
        attrs: { role: 'alertdialog' },
        children: [
          el('p', { className: 'state-title', text: title }),
          text ? el('p', { className: 'state-hint', text }) : null,
          el('div', {
            className: 'button-row',
            children: [
              el('button', {
                className: 'button',
                text: confirmLabel,
                attrs: { type: 'button', 'data-role': 'confirm' },
                on: { click: () => { panel.remove(); resolve(true); } },
              }),
              el('button', {
                className: 'button button-ghost',
                text: 'Отмена',
                attrs: { type: 'button', 'data-role': 'cancel' },
                on: { click: () => { panel.remove(); resolve(false); } },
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
        text ? el('p', { className: 'state-hint', text }) : null,
        el('div', {
          className: 'button-row',
          children: [
            el('button', {
              className: 'button button-danger',
              text: confirmLabel,
              attrs: { type: 'button', 'data-role': 'confirm' },
              on: { click: () => dialog.close('confirm') },
            }),
            el('button', {
              className: 'button button-ghost',
              text: 'Отмена',
              attrs: { type: 'button', 'data-role': 'cancel' },
              on: { click: () => dialog.close('cancel') },
            }),
          ],
        }),
      ],
    });

    dialog.addEventListener('close', () => {
      const confirmed = dialog.returnValue === 'confirm';
      dialog.remove();
      resolve(confirmed);
    });
    // Esc закрывает диалог без значения — это отказ, а не подтверждение.
    document.body.append(dialog);
    dialog.showModal();
  });
}
