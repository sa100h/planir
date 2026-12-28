//! Bottom-sheet выбор месяца/года в календаре (0.7.11).
//!
//! Сегменты «Месяц / Год», свайп между ними, кнопки выбора, «Сегодня»,
//! подтверждение. Сохраняет выбранную дату и возвращает фокус на кнопку,
//! открывшую шторку.

import { el } from './dom.js';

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
 * @param {() => void} [options.onClose] закрыть.
 * @param {HTMLElement|null} [options.returnFocus] куда вернуть фокус после закрытия.
 * @returns {{root: HTMLElement, close: () => void}}
 */
export function createMonthPickerSheet({ year, month, onConfirm, onClose, returnFocus = null } = {}) {
  const selYear = year;
  const selMonth = month;
  let view = 'month'; // 'month' | 'year'
  const opener = returnFocus ?? (typeof document !== 'undefined' ? document.activeElement : null);

  const monthGrid = el('div', {
    className: 'month-picker-grid',
    children: MONTHS_RU.map((name, idx) =>
      el('button', {
        className: `month-picker-btn${idx === selMonth ? ' selected' : ''}`,
        attrs: {
          type: 'button',
          'data-month': String(idx),
          'aria-pressed': idx === selMonth ? 'true' : 'false',
        },
        text: name,
        on: { click: () => { onConfirm?.(selYear, idx); close(); } },
      }),
    ),
  });

  const yearRange = Array.from({ length: 10 }, (_, i) => selYear - 5 + i);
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

  const monthBtn = el('button', {
    className: 'sheet-segment selected',
    attrs: { type: 'button', 'data-view': 'month', 'aria-pressed': 'true' },
    text: 'Месяц',
    on: { click: () => setView('month') },
  });
  const yearBtn = el('button', {
    className: 'sheet-segment',
    attrs: { type: 'button', 'data-view': 'year', 'aria-pressed': 'false' },
    text: 'Год',
    on: { click: () => setView('year') },
  });

  const seg = el('div', {
    className: 'sheet-segmented month-picker-seg',
    attrs: { role: 'group', 'aria-label': 'Месяц или год' },
    children: [monthBtn, yearBtn],
  });

  /** Переключить «Месяц/Год»: видимость, активный класс и aria-pressed. */
  function setView(next) {
    view = next === 'year' ? 'year' : 'month';
    monthGrid.style.display = view === 'month' ? 'grid' : 'none';
    yearGrid.style.display = view === 'year' ? 'grid' : 'none';
    for (const [btn, id] of [[monthBtn, 'month'], [yearBtn, 'year']]) {
      const active = view === id;
      btn.className = active ? 'sheet-segment selected' : 'sheet-segment';
      btn.setAttribute?.('aria-pressed', active ? 'true' : 'false');
    }
  }

  const sheet = el('div', {
    className: 'sheet sheet-month-picker',
    attrs: { role: 'dialog', 'aria-modal': 'true', 'aria-label': 'Выбрать месяц или год' },
    children: [
      el('div', { className: 'sheet-bar' }),
      el('div', { className: 'sheet-title', text: 'Выбрать месяц' }),
      seg,
      monthGrid,
      yearGrid,
      todayBtn,
    ],
  });

  // Свайп между «Месяц» и «Год» (горизонтальный, с порогом 40 px; вертикаль не мешает).
  let startX = null;
  let startY = null;
  sheet.addEventListener?.('touchstart', (event) => {
    if (event.touches?.length !== 1) return;
    startX = event.touches[0].clientX;
    startY = event.touches[0].clientY;
  }, { passive: true });
  sheet.addEventListener?.('touchend', (event) => {
    const touch = event.changedTouches?.[0];
    if (!touch || startX === null) return;
    const dx = touch.clientX - startX;
    const dy = touch.clientY - startY;
    startX = null;
    if (Math.abs(dx) < 40 || Math.abs(dy) > 60) return;
    // Свайп влево — на «Год», вправо — назад на «Месяц».
    setView(dx < 0 ? 'year' : 'month');
  }, { passive: true });

  setView('month');

  let closed = false;
  let mask;
  function close() {
    if (closed) return;
    closed = true;
    mask?.remove?.();
    onClose?.();
    opener?.focus?.();
  }

  mask = el('div', {
    className: 'sheet-mask open',
    on: { click: (event) => { if (event.target === mask) { close(); } } },
    children: [sheet],
  });

  return { root: mask, close };
}
