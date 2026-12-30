//! Свой SVG-набор иконок 24×24 (стиль макета 007-final-hybrid).
//!
//! Почему сюда: эмодзи (🎙/🔒/☰/📋 и т.п.) выглядят по-разному на iOS/Android и
//! меняют размеры при смене состояния — их заменяют единые чертежи.
//! Рисунок: сетка 24×24, stroke 2, round linecap/join, цвет currentColor — так
//! иконка наследует цвет кнопки и не «прыгает» при смене состояния.
//!
//! XSS-правило: иконки в DOM создаются только через el()/createElementNS —
//! никогда через innerHTML с данными. Здесь нет внешних данных, но самый безопасный
//! путь — и для окружения, и для будущих правок.
//!
//! Верстка/размер — через CSS (.sq-btn svg, .chip-ico svg, …). Сам SVG — это
//! только форма: одинаковая viewBox у всех иконок, одинаковая толщина и ритм.

import { el } from './dom.js';

const SVG_NS = 'http://www.w3.org/2000/svg';

function svgNode(tag, attrs = {}) {
  // В браузере — настоящий SVG-узел (createElementNS); в тестовой модели —
  // обычный элемент, как и остальные компоненты (dom.js).
  const node = (typeof document !== 'undefined' && typeof document.createElementNS === 'function')
    ? document.createElementNS(SVG_NS, tag)
    : el(tag, { attrs });
  if (typeof node.setAttribute === 'function') {
    for (const [name, value] of Object.entries(attrs)) {
      if (value === null || value === undefined || value === false) continue;
      node.setAttribute(name, String(value));
    }
  }
  return node;
}

function path(d, extra = {}) {
  return svgNode('path', { d, fill: 'none', stroke: 'currentColor', 'stroke-width': 2,
    'stroke-linecap': 'round', 'stroke-linejoin': 'round', ...extra });
}

function rect(attrs = {}) {
  return svgNode('rect', { fill: 'none', stroke: 'currentColor', 'stroke-width': 2,
    'stroke-linecap': 'round', 'stroke-linejoin': 'round', ...attrs });
}

function circle(cx, cy, r, extra = {}) {
  return svgNode('circle', { cx, cy, r, fill: 'none', stroke: 'currentColor',
    'stroke-width': 2, ...extra });
}

function line2(points, extra = {}) {
  return svgNode('line', { x1: points[0], y1: points[1], x2: points[2], y2: points[3],
    stroke: 'currentColor', 'stroke-width': 2, 'stroke-linecap': 'round', ...extra });
}

// ---------------------------------------------------------------------------
// Определения иконок: массив узлов внутри <svg>.
// ---------------------------------------------------------------------------

const ICONS = {
  // Кнопка «+» — ровно как в макете 007-final-hybrid (stroke 2 по ТЗ, вместо 2.4 в макете).
  plus: () => [
    path('M12 5v14M5 12h14'),
  ],

  // Крест для закрытия попапа/листа.
  cross: () => [
    path('M6 6l12 12M18 6L6 18'),
  ],

  // Микрофон — для записи жеста.
  mic: () => [
    rect({ x: 9, y: 2, width: 6, height: 11, rx: 3 }),
    path('M5 10v2a7 7 0 0 0 14 0v-2M12 19v3M8 22h8'),
  ],

  // Замок — неактивная запись.
  lock: () => [
    rect({ x: 5, y: 11, width: 14, height: 10, rx: 2 }),
    path('M8 11V7a4 4 0 0 1 8 0v4'),
  ],

  // Галочка — для статуса «готово» и фильтра «готово».
  check: () => [
    path('M4 12.5l5 5L20 6.5'),
  ],

  // Поиск — лупа (форма макета 007-final-hybrid).
  search: () => [
    circle(11, 11, 7),
    path('M20 20l-3.5-3.5'),
  ],

  // Обновить — две стрелки по кругу (кнопка обновления списка в шапке).
  refresh: () => [
    path('M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8'),
    path('M21 3v5h-5'),
    path('M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16'),
    path('M8 16H3v5'),
  ],

  // Календарь — сегмент вида «Календ.» (форма макета).
  calendar: () => [
    rect({ x: 3, y: 4, width: 18, height: 17, rx: 2 }),
    path('M8 2v4M16 2v4M3 10h18'),
  ],

  // Гант — сегмент вида «Гант» (форма макета).
  gantt: () => [
    path('M4 6h10M7 12h13M4 18h8'),
  ],

  // Матрица — сегмент вида «Матрица» (форма макета).
  matrix: () => [
    rect({ x: 3, y: 3, width: 8, height: 8, rx: 1 }),
    rect({ x: 13, y: 3, width: 8, height: 8, rx: 1 }),
    rect({ x: 3, y: 13, width: 8, height: 8, rx: 1 }),
    rect({ x: 13, y: 13, width: 8, height: 8, rx: 1 }),
  ],

  // Список — сегмент вида «Список» (форма макета).
  list: () => [
    path('M8 6h13M8 12h13M8 18h13M3 6h.01M3 12h.01M3 18h.01'),
  ],

  // Меню — три полосы (форма макета).
  menu: () => [
    path('M4 7h16M4 12h16M4 17h16'),
  ],

  // Настройки — шестерёнка без эмодзи (для будущего меню).
  settings: () => [
    circle(12, 12, 3.2),
    path('M12 2.5v3M12 18.5v3M4.5 12h3M16.5 12h3M6 6l2.1 2.1M15.9 15.9l2.1 2.1M18 6l-2.1 2.1M8.1 15.9l-2.1 2.1'),
  ],

  // Удаление — корзина.
  trash: () => [
    path('M4 7h16'),
    path('M9 7V4.5h6V7'),
    path('M6 7l.9 13h10.2L18 7'),
    line2([10, 11, 10, 17]),
    line2([14, 11, 14, 17]),
  ],

  // Редактирование — карандаш.
  edit: () => [
    path('M4 20l1.5-4.5L16.5 4.5a2 2 0 0 1 3 3L8.5 18.5Z'),
    line2([14.5, 6.5, 17.5, 9.5]),
  ],

  // Стрелки влево/вправо — навигация и шевроны.
  'chevron-left': () => [
    path('M14.5 5.5L8 12l6.5 6.5'),
  ],

  'chevron-right': () => [
    path('M9.5 5.5L16 12l-6.5 6.5'),
  ],

  'chevron-down': () => [
    path('M6 9l6 6 6-6'),
  ],

  // Стрелка вправо — для свайпа «выполнить» (индикатор справа).
  'arrow-right': () => [
    path('M4 12h15M13 5l7 7-7 7'),
  ],

  // Фильтрующие иконки — палитра иконок для 6 фильтров и квадрантов матрицы.
  flame: () => [
    path('M8.5 14.5A2.5 2.5 0 0 0 11 12c0-1.38-.5-2-1-3-1.072-2.143-.224-4.054 2-6 .5 2.5 2 4.9 4 6.5 2 1.6 3 3.5 3 5.5a7 7 0 1 1-14 0c0-1.153.433-2.294 1-3a2.5 2.5 0 0 0 2.5 2.5z'),
  ],

  bolt: () => [
    path('M13.5 2.5 L6 13 h5 l-1.5 8.5 L19 10 h-5.5 Z'),
  ],

  'arrow-up': () => [
    path('M12 19V5M5 12l7-7 7 7'),
  ],

  hourglass: () => [
    path('M6 3h12'),
    path('M6 21h12'),
    path('M8 3v3a2.5 2.5 0 0 0 1.6 2.3L12 12l2.4-3.7A2.5 2.5 0 0 0 16 6V3'),
    path('M8 21v-3a2.5 2.5 0 0 1 1.6-2.3L12 12l2.4 3.7A2.5 2.5 0 0 1 16 18v3'),
  ],
};

const ORDER = Object.keys(ICONS);

function iconBody(id) {
  const make = ICONS[id];
  if (!make) {
    throw new Error(`Неизвестная иконка: ${id}. Доступные: ${ORDER.join(', ')}`);
  }
  return make();
}

/**
 * Собрать SVG 24×24 в стиле макета (stroke 2, currentColor).
 *
 * Возвращает узел <svg>. `title` (необязательно) включает роль img и описательную
 * подпись для скринридеров; без title иконка скрывается от фокуса (aria-hidden) —
 * её несут в кнопках с собственным aria-label.
 */
export function renderIcon(id, { title } = {}) {
  const svg = (typeof document !== 'undefined' && typeof document.createElementNS === 'function')
    ? document.createElementNS(SVG_NS, 'svg')
    : el('svg', { attrs: { class: 'icon' } });
  const set = (name, value) => {
    if (value === null || value === undefined || value === false || value === '') return;
    svg.setAttribute(name, String(value));
  };
  set('class', 'icon');
  set('viewBox', '0 0 24 24');
  set('data-icon', id);
  set('focusable', 'false');
  if (title) {
    set('role', 'img');
    set('aria-label', title);
  } else {
    set('aria-hidden', 'true');
  }
  for (const node of iconBody(id)) {
    svg.append(node);
  }
  return svg;
}

export { ORDER as ICON_IDS };
