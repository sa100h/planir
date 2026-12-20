//! Сборка оверлея перетаскивания задачи (0.4.5).
//!
//! Вынесено из `drag-overlay.js` для разбиения `attachTaskDrag` до ≤200 строк.
//! Ничего не знает о жестом/таймерах — только о разметке зон.

import { el } from './dom.js';
import { renderIcon } from './icons.js';
import { MATRIX_QUADRANTS } from '../screens/backlog/logic.js';

/**
 * Собрать оверлей перетаскивания: 4 зоны приоритета + «Удалить» + призрак.
 *
 * @param {{title?: string}} task задача, которую тащат (нужен только `title` для призрака).
 * @returns {{root: HTMLElement, ghost: HTMLElement, entries: Array<{node: HTMLElement, action: object}>}}
 */
export function buildOverlay(task) {
  const root = el('div', {
    className: 'drag-overlay',
    attrs: { role: 'dialog', 'aria-modal': 'true', 'aria-label': 'Перемещение задачи' },
  });

  const grid = el('div', { className: 'drag-zones', attrs: { role: 'group', 'aria-label': 'Зоны приоритета' } });
  const entries = [];
  for (const quad of MATRIX_QUADRANTS) {
    const zone = el('button', {
      className: 'drag-zone drag-zone-p' + quad.id,
      attrs: {
        type: 'button',
        'data-priority': String(quad.id),
        'aria-label': `P${quad.id} — ${quad.title}`,
      },
    });
    zone.append(renderIcon(quad.icon));
    zone.append(el('span', { className: 'drag-zone-label', text: `P${quad.id} · ${quad.title}` }));
    const entry = { node: zone, action: { type: 'priority', priority: Number(quad.id) } };
    entries.push(entry);
    grid.append(zone);
  }

  const deleteZone = el('button', {
    className: 'drag-zone drag-zone-delete',
    attrs: { type: 'button', 'data-delete': 'true', 'aria-label': 'Удалить задачу' },
  });
  deleteZone.append(renderIcon('trash'));
  deleteZone.append(el('span', { className: 'drag-zone-label', text: 'Удалить' }));
  entries.push({ node: deleteZone, action: { type: 'delete' } });

  const ghost = el('div', {
    className: 'drag-ghost',
    attrs: { 'aria-hidden': 'true' },
    text: task.title,
  });

  root.append(grid);
  root.append(deleteZone);
  root.append(ghost);

  return { root, ghost, entries };
}
