//! Глушение нативного click по кнопке «+» (0.4.4).
//!
//! Вынесено из `add-gesture.js`. Глушит click только по самой кнопке (захват на
//! предке, до всплытия к кнопке). Важно проверять target: кнопка «+» лежит
//! напрямую в `<nav class="bottom-dock">`, и без проверки target перехватчик
//! блокировал клики по переключателю видов, меню ☰ и кнопке «Отмена».

/**
 * Навесить захват-глушитель click на предка кнопки.
 *
 * @param {HTMLElement} button
 * @returns {() => void} отписка (идемпотентна).
 */
export function attachClickSuppressor(button) {
  const isInsideButton = (target) => {
    let node = target;
    while (node) {
      if (node === button) {
        return true;
      }
      node = node.parentElement ?? node.parentNode ?? null;
    }
    return false;
  };

  const parent = button.parentElement ?? null;
  if (!parent || typeof parent.addEventListener !== 'function') {
    return () => {};
  }

  const suppressClick = (event) => {
    if (event?.target && !isInsideButton(event.target)) {
      return;
    }
    event.preventDefault?.();
    event.stopImmediatePropagation?.();
  };

  parent.addEventListener('click', suppressClick, { capture: true });

  let detached = false;
  return () => {
    if (detached) return;
    detached = true;
    if (typeof parent.removeEventListener === 'function') {
      parent.removeEventListener('click', suppressClick, { capture: true });
    }
  };
}
