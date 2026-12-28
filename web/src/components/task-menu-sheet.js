//! Bottom-sheet меню действий задачи (0.3.0-10).
//!
//! Открывается свайпом влево по карточке задачи. Содержит три действия:
//! «Редактировать» (→ прежний bottom-sheet редактирования), приоритет по
//! квадрантам (быстрый переключатель) и «Удалить» (только через подтверждение — сюда
//! не вызывается удаление без диалога). Закрыть — клик по маске / кнопка «×».
//!
//! Только `el()` и `textContent`; никакого `innerHTML`.

import { el } from './dom.js';
import { renderIcon } from './icons.js';
import { matrixQuadrants, taskPriority } from '../screens/backlog/logic.js';

/**
 * Собрать меню действий задачи.
 *
 * @param {object} options
 * @param {object} options.task задача, для которой открыто меню.
 * @param {string|null} [options.errorMessage] подсказка об ошибке последнего
 *   действия (показана внутри листа).
 * @param {(task: object) => void} [options.onEdit] «Редактировать».
 * @param {(task: object, priority: number) => void} [options.onPriority] приоритет.
 * @param {(task: object) => void} [options.onTomorrow] «Перенести на завтра» (0.7.11).
 * @param {(task: object) => void} [options.onDone] «Выполнено» (0.7.11).
 * @param {(task: object) => void} [options.onDelete] «Удалить» (с подтверждением снаружи).
 * @param {() => void} [options.onClose] закрыть меню без действия.
 * @param {Array} [options.priorities] две пользовательские оси — подписи кнопок
 *   квадрантов; без них — дефолтные заголовки.
 * @returns {{root: HTMLElement, close: () => void}}
 */
export function createTaskMenuSheet({ task, errorMessage = null, onEdit, onPriority, onTomorrow, onDone, onDelete, onClose, priorities = null } = {}) {
  const quadrants = matrixQuadrants(priorities);
  const selectedPriority = taskPriority(task, priorities);
  const priorityButtons = new Map();

  const seg = el('div', { className: 'sheet-segmented sheet-menu-priority' });
  for (const quad of quadrants) {
    const priority = Number(quad.id);
    const btn = el('button', {
      className: `sheet-segment${selectedPriority === priority ? ' selected' : ''}`,
      text: quad.title,
      attrs: { type: 'button', 'aria-pressed': selectedPriority === priority ? 'true' : 'false', 'data-priority': String(priority), 'aria-label': quad.title },
      on: { click: () => onPriority?.(task, priority) },
    });
    priorityButtons.set(priority, btn);
    seg.append(btn);
  }

  const sheet = el('div', {
    className: 'sheet sheet-menu',
    attrs: { role: 'dialog', 'aria-modal': 'true', 'aria-label': 'Действия задачи' },
    children: [
      el('div', { className: 'sheet-bar' }),
      el('div', { className: 'sheet-title', text: 'Действия' }),
      el('div', { className: 'sheet-menu-task', children: [el('p', { className: 'sheet-menu-task-title', text: task.title ?? '' })] }),
      errorMessage ? el('p', { className: 'sheet-menu-error', text: errorMessage }) : null,
      el('button', {
        className: 'pop-row sheet-menu-action',
        attrs: { type: 'button', 'data-role': 'edit' },
        on: { click: () => onEdit?.(task) },
        children: [
          el('span', { className: 'pop-chevron', children: [renderIcon('edit')] }),
          el('div', { children: [el('div', { text: 'Редактировать' })] }),
        ],
      }),
      el('div', { className: 'pop-row sheet-menu-priority-row', children: [
        el('div', { children: [el('div', { text: 'Приоритет' })] }),
        seg,
      ] }),
      el('button', {
        className: 'pop-row sheet-menu-action',
        attrs: { type: 'button', 'data-role': 'tomorrow' },
        on: { click: () => { close(); onTomorrow?.(task); } },
        children: [
          el('span', { className: 'pop-chevron', children: [renderIcon('calendar')] }),
          el('div', { children: [el('div', { text: 'Перенести на завтра' })] }),
        ],
      }),
      el('button', {
        className: 'pop-row sheet-menu-action',
        attrs: { type: 'button', 'data-role': 'done' },
        on: { click: () => { close(); onDone?.(task); } },
        children: [
          el('span', { className: 'pop-chevron', children: [renderIcon('check')] }),
          el('div', { children: [el('div', { text: 'Выполнено' })] }),
        ],
      }),
      el('button', {
        className: 'pop-row sheet-menu-action sheet-menu-danger',
        attrs: { type: 'button', 'data-role': 'delete' },
        on: { click: () => onDelete?.(task) },
        children: [
          el('span', { className: 'pop-chevron', children: [renderIcon('trash')] }),
          el('div', { children: [el('div', { text: 'Удалить' })] }),
        ],
      }),
    ],
  });

  let closed = false;
  let mask;
  function close() {
    if (!closed) {
      closed = true;
      mask?.remove?.();
    }
  }

  mask = el('div', {
    className: 'sheet-mask open sheet-mask-menu',
    on: { click: (event) => { if (event.target === mask) { close(); onClose?.(); } } },
    children: [sheet],
  });

  return { root: mask, close };
}
