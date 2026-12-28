//! Режим «Матрица» (Эйзенхауэра) — сетка 2×2 (R4, ТЗ §3.3).
//!
//! Квадранты и раскладка — по текущим осям (приоритеты 0..3). Разметка собирается
//! через `el()` (textContent, без innerHTML): заголовок задачи с `<script>`
//! остаётся текстом. Как и список, матрица уважает активные фильтры сверху —
//! берёт задачи от `visibleTasks(state)`, а не сырые.
//! Значок квадранта — SVG 24×24 из `icons.js` (0.3.0-6).
//!
//! 0.7.11: подсветка квадранта-цели при перетаскивании (`data-drop-target`),
//! клавиатурная альтернатива переносу (кнопка «В…» на карточке), undo после
//! переноса (через onDragAction → onUndo в index.js).

import { el, formatDue } from '../../components/dom.js';
import { renderIcon } from '../../components/icons.js';
import { attachTaskDrag } from '../../components/drag-overlay.js';
import { matrixQuadrants, matrixReadiness, groupMatrix, visibleTasks, taskPriority } from './logic.js';

/** Одна мини-карточка задачи в квадранте. */
function quadItem(task, { onOpen, onDragAction, onMoveTo, now, priorities }) {
  const done = task.status === 'done';
  const priority = taskPriority(task, priorities);
  const due = formatDue(task.dueAt, now, task.dueHasTime);
  const colorClass = done
    ? 'q-item-done'
    : /^[0-3]$/.test(String(priority))
      ? `q-item-p${priority}`
      : '';

  const button = el('button', {
    className: `q-item${colorClass ? ' ' + colorClass : ''}`,
    attrs: {
      type: 'button',
      'data-task-id': task.id,
      'aria-label': task.title ?? '',
      // Vertical scroll within a quadrant must not be interrupted by the long-press gesture.
      'touch-action': 'pan-y',
    },
    on: {
      click: () => {
        if (drag?.consumeSuppress()) {
          return;
        }
        onOpen(task);
      },
      keydown: (event) => {
        if (drag?.isDragging()) return;
        if (event.key === 'Enter' || event.key === ' ') {
          event.preventDefault();
          onOpen(task);
        }
      },
    },
    children: [
      el('span', { className: 'q-title', text: task.title ?? '' }),
      el('span', { className: 'q-due', text: due || 'без срока' }),
      // Клавиатурная альтернатива переносу (0.7.11): кнопка «В…» открывает меню переноса.
      el('button', {
        className: 'q-move-btn',
        attrs: { type: 'button', 'aria-label': `Перенести: ${task.title ?? ''}`, tabindex: '0' },
        text: '⇄',
        on: {
          click: (event) => {
            event.stopPropagation();
            if (drag?.consumeSuppress()) return;
            onMoveTo?.(task);
          },
          keydown: (event) => {
            if (event.key === 'Enter' || event.key === ' ') {
              event.preventDefault();
              event.stopPropagation();
              onMoveTo?.(task);
            }
          },
        },
      }),
    ],
  });
  const drag = attachTaskDrag(button, task, { onAction: onDragAction, draggingClass: 'q-item-dragging', priorities });
  return button;
}

/** Квадрант: заголовок с счётчиком + список мини-карточек. */
function quad(quadDef, items, { onOpen, onDragAction, onMoveTo, now, priorities }) {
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
          ? items.map((task) => quadItem(task, { onOpen, onDragAction, onMoveTo, now, priorities }))
          : [el('div', { className: 'q-empty', text: 'нет задач в квадранте' })],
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
 * @param {(task: object, action: object) => void} [options.onDragAction]
 *   long-press drag: `{ type: 'priority', priority }` | `{ type: 'delete' }` | null (отмена).
 * @param {(task: object) => void} [options.onMoveTo]
 *   клавиатурная альтернатива: открыть меню переноса в квадрант.
 * @param {Date} [options.now] текущее время (для испытаний).
 * @param {Array|null} [options.priorities] две пользовательские категории
 *   (из `lib/user-priorities.js`); по умолчанию — дефолтные подписи квадрантов.
 * @returns {HTMLElement}
 */
export function matrixView(state, { onOpen, onDragAction, onMoveTo, now = new Date(), priorities = null } = {}) {
  const readiness = matrixReadiness(priorities);
  if (!readiness.ok) {
    return el('div', {
      className: 'matrix-cta',
      attrs: { role: 'status' },
      children: [
        el('div', { className: 'matrix-cta-title', text: 'Настройте приоритеты' }),
        el('div', {
          className: 'matrix-cta-text',
          text: 'Задайте две оси в настройках «Приоритеты» — матрица перестроит подписи и распределение задач.',
        }),
      ],
    });
  }
  const groups = groupMatrix(visibleTasks(state), priorities);
  return el('div', {
    className: 'matrix',
    attrs: { 'aria-label': 'Матрица Эйзенхауэра' },
    children: matrixQuadrants(priorities).map((quadDef) =>
      quad(quadDef, groups[quadDef.id] ?? [], { onOpen, onDragAction, onMoveTo, now, priorities }),
    ),
  });
}