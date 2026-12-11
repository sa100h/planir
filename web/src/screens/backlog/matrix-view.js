//! Режим «Матрица» (Эйзенхауэра) — сетка 2×2 (R4, ТЗ §3.3).
//!
//! Квадранты и раскладка — по текущим приоритетам P0..P3. Разметка собирается
//! через `el()` (textContent, без innerHTML): заголовок задачи с `<script>`
//! остаётся текстом. Как и список, матрица уважает активные фильтры сверху —
//! берёт задачи от `visibleTasks(state)`, а не сырые.
//! Значок квадранта — SVG 24×24 из `icons.js` (0.3.0-6).

import { el, formatDue } from '../../components/dom.js';
import { renderIcon } from '../../components/icons.js';
import { MATRIX_QUADRANTS, groupMatrix, visibleTasks } from './logic.js';

/** Одна мини-карточка задачи в квадранте. */
function quadItem(task, { onOpen, now }) {
  const done = task.status === 'done';
  const priority = String(task.priority);
  const due = formatDue(task.dueAt, now, task.dueHasTime);
  const colorClass = done
    ? 'q-item-done'
    : /^[0-3]$/.test(priority)
      ? `q-item-p${priority}`
      : '';

  return el('button', {
    className: `q-item${colorClass ? ' ' + colorClass : ''}`,
    attrs: {
      type: 'button',
      'data-task-id': task.id,
      'aria-label': task.title ?? '',
    },
    on: {
      click: () => onOpen(task),
      keydown: (event) => {
        if (event.key === 'Enter' || event.key === ' ') {
          event.preventDefault();
          onOpen(task);
        }
      },
    },
    children: [
      el('span', { className: 'q-title', text: task.title ?? '' }),
      el('span', { className: 'q-due', text: due || 'без срока' }),
    ],
  });
}

/** Квадрант: заголовок с счётчиком + список мини-карточек. */
function quad(quadDef, items, { onOpen, now }) {
  return el('section', {
    className: 'quad',
    attrs: { 'data-quad': quadDef.id },
    children: [
      el('div', {
        className: 'quad-h',
        children: [
          el('span', {
            className: 'quad-ico',
            children: [renderIcon(quadDef.icon), el('span', { text: quadDef.title })],
          }),
          el('span', { className: 'quad-cnt', text: String(items.length) }),
        ],
      }),
      el('div', {
        className: 'q-list',
        children: items.length
          ? items.map((task) => quadItem(task, { onOpen, now }))
          : [el('div', { className: 'q-empty', text: 'нет задач в категории' })],
      }),
    ],
  });
}

/**
 * Собрать сетку 2×2.
 *
 * @param {object} state состояние экрана (задачи + фильтры).
 * @param {object} options
 * @param {(task: object) => void} options.onOpen открыть карточку задачи.
 * @param {Date} [options.now] текущее время (для испытаний).
 * @returns {HTMLElement}
 */
export function matrixView(state, { onOpen, now = new Date() } = {}) {
  const groups = groupMatrix(visibleTasks(state));
  return el('div', {
    className: 'matrix',
    attrs: { 'aria-label': 'Матрица Эйзенхауэра' },
    children: MATRIX_QUADRANTS.map((quadDef) =>
      quad(quadDef, groups[quadDef.id], { onOpen, now }),
    ),
  });
}
