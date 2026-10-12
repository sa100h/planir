//! Состояния экрана: загрузка, пустота, ошибка (P7-T2).
//!
//! Ошибки показываются человеку, а не «пользователь не найден»: текст берётся из
//! `ApiError.userMessage` (его формирует `web/src/api.js`), а для 403 добавляется
//! ссылка на политику из поля `consentUrl` — согласие на ПДн обязательно (§3 ТЗ).

import { el } from './dom.js';

/** Блок «идёт загрузка». */
export function loadingBlock(text = 'Загрузка…') {
  return el('p', { className: 'state state-loading', text, attrs: { role: 'status' } });
}

/**
 * Пустое состояние.
 *
 * @param {object} options
 * @param {string} options.title заголовок.
 * @param {string} [options.hint] пояснение.
 * @param {HTMLElement} [options.action] кнопка действия.
 */
export function emptyBlock({ title, hint = '', action = null }) {
  return el('div', {
    className: 'state state-empty',
    children: [
      el('p', { className: 'state-title', text: title }),
      hint ? el('p', { className: 'state-hint', text: hint }) : null,
      action,
    ],
  });
}

/**
 * Состояние ошибки с кнопкой повтора.
 *
 * @param {Error & {status?: number, code?: string, userMessage?: string, consentUrl?: string|null}} error
 * @param {object} [options]
 * @param {() => void} [options.onRetry]
 * @param {string} [options.title] заголовок блока. Заголовок экрана задаётся
 *   вызывающим: до P7-T3 здесь было жёстко «Не удалось показать задачи», и на
 *   экранах формы и голосового ввода человек видел про задачи там, где речь про
 *   микрофон (найдено проверкой в браузере на карте P7-T3).
 * @returns {HTMLElement}
 */
export function errorBlock(error, { onRetry = null, title = 'Не удалось показать задачи' } = {}) {
  const message = error?.userMessage ?? error?.message ?? 'Неизвестная ошибка.';
  const children = [
    el('p', { className: 'state-title', text: title }),
    el('p', { className: 'state-hint', text: message }),
  ];

  if (error?.consentUrl) {
    children.push(
      el('p', {
        className: 'state-hint',
        children: [
          el('span', { text: 'Нужно согласие на обработку данных: ' }),
          el('a', {
            text: 'политика',
            attrs: { href: error.consentUrl, rel: 'noopener noreferrer', target: '_blank' },
          }),
        ],
      }),
    );
  }

  if (error?.needsReauth) {
    children.push(el('p', { className: 'state-hint', text: 'Откройте Mini App заново — вход устарел.' }));
  }

  // Диагностика для поддержки: код и HTTP-статус, но без сырых данных пользователя.
  const code = error?.code ? `${error.code}${error?.status ? ` (HTTP ${error.status})` : ''}` : '';
  if (code) {
    children.push(el('p', { className: 'state-code', text: code }));
  }

  if (onRetry) {
    children.push(
      el('button', {
        className: 'button',
        text: 'Повторить',
        attrs: { type: 'button' },
        on: { click: () => onRetry() },
      }),
    );
  }

  return el('div', {
    className: 'state state-error',
    attrs: { role: 'alert' },
    children,
  });
}
