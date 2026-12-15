//! Нижний док Mini App (R2): квадратная кнопка ☰ слева, переключатель
//! 4 представлений по центру, квадратная кнопка + справа.
//!
//! Отдельный компонент, а не часть экранов: док живёт в оболочке (`tma.js`) и
//! не знает, какой экран показан. Внешние данные сюда не попадают — разметка
//! собирается через `el()` (textContent, без innerHTML).
//!
//! Кнопка ☰ — SVG 24×24 из `icons.js` (0.3.0-6), как в эталоне
//! (`sketches/miniapp-v2/007-final-hybrid/index.html`). Переключатель — чисто
//! визуальный: переключение сохранено в `localStorage` и переживает перезагрузку
//! (в R3+ появятся Matrix/Gantt — здесь переключатель уже хранит выбор). Каждая
//! кнопка вида — иконка (list/matrix/gantt/calendar) + подпись.
//!
//! В режиме записи док показывает крупную кнопку «Отмена» вместо
//! переключателя (как в Telegram): замок показывает состояние фиксации, подпись
//! под кнопкой «+» убрана.

import { el } from './dom.js';
import { renderIcon } from './icons.js';

/** Представления списка. Порядок — эталон R2 §4. Иконки — SVG из icons.js. */
export const VIEWS = [
  { id: 'list', label: 'Список', icon: 'list' },
  { id: 'matrix', label: 'Матрица', icon: 'matrix' },
  { id: 'gantt', label: 'Гант', icon: 'gantt' },
  { id: 'cal', label: 'Календ.', icon: 'calendar' },
];

/**
 * Собрать нижний док.
 *
 * @param {object} options
 * @param {string} [options.view] активное представление ('list' по умолчанию).
 * @param {() => void} [options.onMenu] вызов при нажатии ☰.
 * @param {(view: string) => void} [options.onSelectView] вызов по переключению.
 * @param {() => void} [options.onAdd] вызов при нажатии +.
 * @param {() => void} [options.onCancel] вызов при нажатии кнопки «Отмена»
 *   (видна в режиме записи/фиксации).
 * @returns {{root: HTMLElement, refresh: (view: string) => void,
 *   setRecording: (active: boolean) => void, cancelBtn: HTMLElement}}
 *   `root` — навигация; `refresh(view)` переключает состояние активной кнопки
 *   без пересборки узла (экраны и оболочка остаются нетронутыми);
 *   `setRecording(active)` переключает док между переключателем представлений
 *   и кнопкой «Отмена»; `cancelBtn` — кнопка «Отмена» (для тестирования).
 */
export function createDock({ view = 'list', onMenu, onSelectView, onAdd, onCancel } = {}) {
  const viewButtons = new Map();

  const menuBtn = el('button', {
    className: 'sq-btn sq-menu',
    attrs: { type: 'button', 'aria-label': 'Меню', title: 'Меню', 'data-role': 'menu' },
    on: { click: () => onMenu?.() },
    children: [renderIcon('menu')],
  });

  const addBtn = el('button', {
    className: 'sq-btn sq-add',
    attrs: { type: 'button', 'aria-label': 'Создать задачу', title: 'Создать задачу', 'data-role': 'add' },
    on: { click: () => onAdd?.() },
    children: [renderIcon('plus')],
  });

  const seg = el('div', {
    className: 'view-seg',
    attrs: { role: 'tablist', 'aria-label': 'Представление списка' },
  });

  // Кнопка «Отмена» вместо переключателя в режиме записи/фиксации (0.4.3).
  // Крупная и удобная для большого пальца — как в Telegram.
  const cancelBtn = el('button', {
    className: 'cancel-btn',
    attrs: { type: 'button', 'aria-label': 'Отмена', 'data-role': 'cancel' },
    on: { click: () => onCancel?.() },
    children: [el('span', { className: 'cancel-label', text: 'Отмена' })],
  });
  cancelBtn.style.display = 'none';

  for (const v of VIEWS) {
    const btn = el('button', {
      className: 'v-btn',
      attrs: { type: 'button', role: 'tab', 'data-view': v.id, 'aria-selected': 'false' },
      on: { click: () => onSelectView?.(v.id) },
      children: [renderIcon(v.icon), el('span', { className: 'v-label', text: v.label })],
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

  function setRecording(active) {
    const isRecording = !!active;
    seg.style.display = isRecording ? 'none' : '';
    cancelBtn.style.display = isRecording ? '' : 'none';
  }

  const root = el('nav', {
    className: 'bottom-dock',
    attrs: { 'aria-label': 'Нижний док' },
    children: [menuBtn, seg, cancelBtn, addBtn],
  });

  return { root, refresh, setRecording, cancelBtn };
}
