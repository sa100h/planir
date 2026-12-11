//! Нижний док Mini App (R2): квадратная кнопка ☰ слева, переключатель
//! 4 представлений по центру, квадратная кнопка + справа.
//!
//! Отдельный компонент, а не часть экранов: док живёт в оболочке (`tma.js`) и
//! не знает, какой экран показан. Внешние данные сюда не попадают — разметка
//! собирается через `el()` (textContent, без innerHTML).
//!
//! Кнопка ☰ — три полоски CSS-`<span>`: без текста и SVG, ровно как в эталоне
//! (`sketches/miniapp-v2/007-final-hybrid/index.html`). Переключатель — чисто
//! визуальный: переключение сохранено в `localStorage` и переживает перезагрузку
//! (в R3+ появятся Matrix/Gantt — здесь переключатель уже хранит выбор).

import { el } from './dom.js';

/** Представления списка. Порядок — эталон R2 §4. */
export const VIEWS = [
  { id: 'list', label: 'Список' },
  { id: 'matrix', label: 'Матрица' },
  { id: 'gantt', label: 'Гант' },
  { id: 'cal', label: 'Календ.' },
];

/**
 * Собрать нижний док.
 *
 * @param {object} options
 * @param {string} [options.view] активное представление ('list' по умолчанию).
 * @param {() => void} [options.onMenu] вызов при нажатии ☰.
 * @param {(view: string) => void} [options.onSelectView] вызов по переключению.
 * @param {() => void} [options.onAdd] вызов при нажатии +.
 * @returns {{root: HTMLElement, refresh: (view: string) => void}}
 *   `root` — навигация; `refresh(view)` переключает состояние активной кнопки
 *   без пересборки узла (экраны и оболочка остаются нетронутыми).
 */
export function createDock({ view = 'list', onMenu, onSelectView, onAdd } = {}) {
  const viewButtons = new Map();

  const menuBtn = el('button', {
    className: 'sq-btn sq-menu',
    attrs: { type: 'button', 'aria-label': 'Меню', title: 'Меню', 'data-role': 'menu' },
    on: { click: () => onMenu?.() },
    children: [
      el('span', {
        className: 'burger',
        children: [el('span'), el('span'), el('span')],
      }),
    ],
  });

  const addBtn = el('button', {
    className: 'sq-btn sq-add',
    text: '+',
    attrs: { type: 'button', 'aria-label': 'Создать задачу', title: 'Создать задачу', 'data-role': 'add' },
    on: { click: () => onAdd?.() },
  });

  // Тонкая подпись под кнопкой «+» — состояние жеста (0.3.0-5). Пустое
  // значение скрывается CSS (`.add-caption:empty { display: none }`),
  // поэтому док не перерисовывается при каждой смене состояния.
  const addCaption = el('span', {
    className: 'add-caption',
    text: '',
    attrs: { 'aria-live': 'polite' },
  });
  const addCell = el('div', { className: 'add-cell', children: [addBtn, addCaption] });

  const seg = el('div', {
    className: 'view-seg',
    attrs: { role: 'tablist', 'aria-label': 'Представление списка' },
  });

  for (const v of VIEWS) {
    const btn = el('button', {
      className: 'v-btn',
      text: v.label,
      attrs: { type: 'button', role: 'tab', 'data-view': v.id, 'aria-selected': 'false' },
      on: { click: () => onSelectView?.(v.id) },
    });
    viewButtons.set(v.id, btn);
    seg.append(btn);
  }

  function refresh(activeView) {
    for (const [id, btn] of viewButtons) {
      const active = id === activeView;
      btn.className = active ? 'v-btn active' : 'v-btn';
      btn.setAttribute('aria-selected', active ? 'true' : 'false');
    }
  }
  refresh(view);

  const root = el('nav', {
    className: 'bottom-dock',
    attrs: { 'aria-label': 'Нижний док' },
    children: [menuBtn, seg, addCell],
  });

  return { root, refresh };
}
