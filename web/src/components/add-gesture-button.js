//! Состояние иконки кнопки «+» (0.5.x): + → 🎙 → 🔒.
//!
//! Вынесено из `add-gesture.js` — пульс и иконка не должны раздувать тело
//! `attachAddGesture`.

import { renderIcon } from './icons.js';

/**
 * Управление иконкой и классами состояния кнопки.
 *
 * @param {HTMLElement} button
 * @param {object} deps
 * @param {string} deps.iconPlus id иконки покоя (ICON_PLUS).
 * @returns {{ setIcon: (icon: string) => void, restoreButton: () => void }}
 */
export function createButtonIcon(button, { iconPlus }) {
  function setIcon(icon) {
    const node = renderIcon(icon);
    if (typeof button.replaceChildren === 'function') {
      button.replaceChildren(node);
      return;
    }
    // Минимальная заглушка DOM (без replaceChildren): как раньше — текст.
    button.textContent = '';
    button.append?.(node);
  }

  function restoreButton() {
    button.classList.remove('recording', 'locked');
    button.style.transform = '';
    button.setAttribute?.('aria-label', 'Создать задачу');
    button.setAttribute?.('title', 'Создать задачу');
    setIcon(iconPlus);
  }

  return { setIcon, restoreButton };
}
