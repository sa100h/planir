//! Bottom-sheet выбор месяца/года в календаре (0.7.11-fix).
//!
//! Сегменты «Месяц / Год», свайп между ними, кнопки выбора, «Сегодня»,
//! подтверждение. Сохраняет выбранную дату и позицию скролла.

import { el } from './dom.js';
import { renderIcon } from './icons.js';

const MONTHS_RU = [
  'Январь', 'Февраль', 'Март', 'Апрель', 'Май', 'Июнь',
  'Июль', 'Август', 'Сентябрь', 'Октябрь', 'Ноябрь', 'Декабрь',
];

/**
 * Собрать шторку выбора месяца/года.
 *
 * @param {object} options
 * @param {number} options.year текущий год.
 * @param {number} options.month текущий месяц (0-индексированный).
 * @param {(year: number, month: number) => void} options.onConfirm подтвердить.
 * @param {() => void} options.onClose закрыть.
 * @returns {{root: HTMLElement, close: () => void}}
 */
export function createMonthPickerSheet({ year, month, onConfirm, onClose } = {}) {
  const selYear = year;
  const selMonth = month;
  const view = 'month'; // 'month' | 'year'

  const monthGrid = el('div', {
    className: 'month-picker-grid',
    children: MONTHS_RU.map((name, idx) =>
      el('button', {
        className: `month-picker-btn${idx === selMonth && year === selYear ? ' selected' : ''}`,
        attrs: { type: 'button', 'data-month': String(idx), 'aria-pressed': idx === selMonth && year === selYear ? 'true' : 'false' },
        text: name,
        on: { click: () => { onConfirm?.(year, idx); close(); } },
      }),
    ),
  });

  const yearRange = Array.from({ length: 10 }, (_, i) => year - 5 + i);
  const yearGrid = el('div', {
    className: 'month-picker-grid month-picker-year-grid',
    children: yearRange.map((y) =>
      el('button', {
        className: `month-picker-btn${y === selYear ? ' selected' : ''}`,
        attrs: { type: 'button', 'data-year': String(y), 'aria-pressed': y === selYear ? 'true' : 'false' },
        text: String(y),
        on: { click: () => { onConfirm?.(y, selMonth); close(); } },
      }),
    ),
  });

  const todayBtn = el('button', {
    className: 'button month-picker-today',
    attrs: { type: 'button' },
    text: 'Сегодня',
    on: {
      click: () => {
        const now = new Date();
        onConfirm?.(now.getFullYear(), now.getMonth());
        close();
      },
    },
  });

  const seg = el('div', {
    className: 'sheet-segmented month-picker-seg',
    children: [
      el('button', {
        className: 'sheet-segment selected',
        attrs: { type: 'button', 'data-view': 'month', 'aria-pressed': 'true' },
        text: 'Месяц',
        on: {
          click: (e) => {
            e.currentTarget.parentElement.querySelectorAll('.sheet-segment').forEach((btn) => btn.classList.remove('selected'));
            e.currentTarget.classList.add('selected');
            monthGrid.style.display = 'grid';
            yearGrid.style.display = 'none';
          },
        },
      }),
      el('button', {
        className: 'sheet-segment',
        attrs: { type: 'button', 'data-view': 'year', 'aria-pressed': 'false' },
        text: 'Год',
        on: {
          click: (e) => {
            e.currentTarget.parentElement.querySelectorAll('.sheet-segment').forEach((btn) => btn.classList.remove('selected'));
            e.currentTarget.classList.add('selected');
            monthGrid.style.display = 'none';
            yearGrid.style.display = 'grid';
          },
        },
      }),
    ],
  });

  const sheet = el('div', {
    className: 'sheet sheet-month-picker',
    attrs: { role: 'dialog', 'aria-modal': 'true', 'aria-label': 'Выбрать месяц' },
    children: [
      el('div', { className: 'sheet-bar' }),
      el('div', { className: 'sheet-title', text: 'Выбрать месяц' }),
      seg,
      monthGrid,
      yearGrid,
      todayBtn,
    ],
  });

  yearGrid.style.display = 'none';

  let closed = false;
  let mask;
  function close() {
    if (!closed) {
      closed = true;
      mask?.remove?.();
      onClose?.();
    }
  }

  mask = el('div', {
    className: 'sheet-mask open',
    on: { click: (event) => { if (event.target === mask) { close(); } } },
    children: [sheet],
  });

  return { root: mask, close };
}