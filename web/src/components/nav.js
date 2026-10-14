//! Нижняя навигация Mini App (P7-T3): «Задачи», «Создать», «Голос», «Настройки» и «Календарь».
//!
//! Отдельный компонент, а не часть экранов: переход между экранами — это состояние
//! оболочки (`tma.js`), а не списка или формы. Внешние данные сюда не попадают,
//! поэтому разметка собирается обычным `el()`.

import { el } from './dom.js';

/** Разделы Mini App. */
export const TABS = [
  { id: 'backlog', label: 'Задачи' },
  { id: 'create', label: 'Создать' },
  { id: 'voice', label: 'Голос' },
  { id: 'settings', label: 'Настройки' }, // НОВОЕ
  { id: 'calendar', label: 'Календарь' }, // НОВОЕ
];

/**
 * Собрать панель разделов.
 *
 * @param {object} options
 * @param {string} options.active идентификатор активного раздела.
 * @param {(id: string) => void} options.onSelect переход на раздел.
 * @returns {HTMLElement}
 */
export function createTabBar({ active, onSelect }) {
  return el('nav', {
    className: 'tabbar',
    attrs: { role: 'tablist' },
    children: TABS.map((tab) =>
      el('button', {
        className: `tab${tab.id === active ? ' tab-active' : ''}`,
        text: tab.label,
        attrs: {
          type: 'button',
          role: 'tab',
          'data-tab': tab.id,
          'aria-selected': tab.id === active ? 'true' : 'false',
        },
        on: { click: () => onSelect(tab.id) },
      }),
    ),
  });
}
