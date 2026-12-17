//! Bottom Sheet меню Mini App (R2): варианты вида и темы, профиль, почта.
//!
//! Отдельный компонент, а не часть экрана: листе ☰ — точка входа в настройки,
//! а не экран. Всё содержимое — через `el()`/`textContent`; ничего внешнего
//! сюда не попадает, поэтому innerHTML не нужен (XSS, как у остальных экранов).
//!
//! Листва — абсолютный оверлей поверх каркаса. Закрытие: клик по маске (не по
//! панели) или вызов `onClose`. `onTheme` сохраняет выбор в localStorage и
//! применяет классы к body — сам лист, эпитет и оболочка друг о друге не
//! знают (оболочка — через tma.js, который и вызывает эти колбэки).

import { el } from './dom.js';
import { renderIcon } from './icons.js';

/** Три варианта вида/темы. Порядок — эталон R2 §4 (seg-3). */
export const THEMES = [
  { id: 'dark', label: 'Тёмная' },
  { id: 'light', label: 'Светлая' },
  { id: 'compact', label: 'Компакт.' },
];

/**
 * Собрать лист меню.
 *
 * @param {object} options
 * @param {string} [options.theme] активная тема ('dark'/'light'/'compact').
 * @param {(theme: string) => void} [options.onTheme] вызов при переключении.
 * @param {() => void} [options.onProfile] вызов для «Настройки профиля» (settings).
 * @param {() => void} [options.onEmail] вызов для «Настройки почты» (calendar).
 * @param {() => void} [options.onFeedback] вызов для «Обратная связь» (feedback).
 * @param {() => void} [options.onClose] вызов при клике по маске.
 * @returns {{root: HTMLElement, close: () => void}}
 */
export function createMenuSheet({ theme = 'dark', onTheme, onProfile, onEmail, onFeedback, onClose } = {}) {
  const themeButtons = new Map();

  const seg = el('div', { className: 'seg-3' });
  for (const t of THEMES) {
    const btn = el('button', {
      className: 'seg-3-btn',
      text: t.label,
      attrs: { type: 'button', 'data-theme': t.id },
      on: { click: () => { refresh(t.id); onTheme?.(t.id); } },
    });
    themeButtons.set(t.id, btn);
    seg.append(btn);
  }
  function refresh(activeTheme) {
    for (const [id, btn] of themeButtons) {
      btn.className = id === activeTheme ? 'seg-3-btn on' : 'seg-3-btn';
    }
  }
  refresh(theme);

  const sheet = el('div', {
    className: 'sheet',
    attrs: { role: 'dialog', 'aria-modal': 'true', 'aria-label': 'Меню' },
    children: [
      el('div', { className: 'sheet-bar' }),
      el('div', { className: 'sheet-title', text: 'Меню' }),
      el('div', {
        className: 'pop-row pop-row-static',
        children: [
          el('div', { text: 'Вид и тема' }),
          seg,
        ],
      }),
      el('button', {
        className: 'pop-row',
        attrs: { type: 'button', 'data-role': 'profile' },
        on: { click: () => onProfile?.() },
        children: [
          el('div', {
            children: [
              el('div', { text: 'Настройки профиля' }),
              el('div', { className: 'pop-sub', text: 'Напоминания · уведомления · 152-ФЗ' }),
            ],
          }),
          el('span', { className: 'pop-chevron', children: [renderIcon('chevron-right')] }),
        ],
      }),
      el('button', {
        className: 'pop-row',
        attrs: { type: 'button', 'data-role': 'email' },
        on: { click: () => onEmail?.() },
        children: [
          el('div', {
            children: [
              el('div', { text: 'Настройки почты' }),
              el('div', { className: 'pop-sub', text: 'iCloud CalDAV · дайджест в 09:00' }),
            ],
          }),
          el('span', { className: 'pop-chevron', children: [renderIcon('chevron-right')] }),
        ],
      }),
      el('button', {
        className: 'pop-row',
        attrs: { type: 'button', 'data-role': 'feedback' },
        on: { click: () => onFeedback?.() },
        children: [
          el('div', {
            children: [
              el('div', { text: 'Обратная связь' }),
              el('div', { className: 'pop-sub', text: 'Сообщить о проблеме или предложить идею' }),
            ],
          }),
          el('span', { className: 'pop-chevron', children: [renderIcon('chevron-right')] }),
        ],
      }),
    ],
  });

  let closed = false;
  let mask;
  function close() {
    if (!closed) {
      closed = true;
      mask.remove?.();
    }
  }

  mask = el('div', {
    className: 'sheet-mask open',
    on: { click: (event) => { if (event.target === mask) { close(); onClose?.(); } } },
    children: [sheet],
  });

  return { root: mask, close };
}
