//! Строка списка задач: дата, заголовок, теги, приоритет (P7-T2).
//!
//! Текст задачи ставится через `textContent` (см. `components/dom.js`), поэтому
//! заголовок с `<script>` остаётся текстом. Строка — кнопка для клавиатуры:
//! `Enter`/`Space` открывают карточку, как тап.

import { el, formatDue, isOverdue } from './dom.js';
import { STATUS_LABELS, priorityLabel } from './statuses.js';

/**
 * Собрать строку списка.
 *
 * @param {object} task задача из API.
 * @param {object} options
 * @param {(task: object) => void} options.onOpen открыть карточку.
 * @param {Date} [options.now] текущее время (для испытаний).
 * @returns {HTMLElement}
 */
export function createTaskItem(task, { onOpen, now = new Date() }) {
  const due = formatDue(task.dueAt);
  const overdue = isOverdue(task, now);

  const row = el('div', {
    className: 'task-item-row',
    children: [
      el('span', {
        className: `task-due${overdue ? ' task-due-overdue' : ''}${due ? '' : ' task-due-empty'}`,
        text: due || 'без срока',
      }),
      el('h3', { className: 'task-title', text: task.title ?? '' }),
    ],
  });

  const meta = el('div', {
    className: 'task-meta',
    children: [
      el('span', {
        className: `chip chip-status chip-${task.status}`,
        text: STATUS_LABELS[task.status] ?? task.status,
      }),
      el('span', {
        className: `chip chip-priority chip-priority-${task.priority}`,
        text: priorityLabel(task.priority),
      }),
      ...(task.tags ?? []).map((tag) => el('span', { className: 'chip chip-tag', text: `#${tag}` })),
    ],
  });

  const item = el('li', {
    className: 'task-item',
    attrs: { 'data-task-id': task.id, tabindex: '0', role: 'button' },
    on: {
      click: () => onOpen(task),
      keydown: (event) => {
        if (event.key === 'Enter' || event.key === ' ') {
          event.preventDefault();
          onOpen(task);
        }
      },
    },
    children: [row, meta],
  });

  if (overdue) {
    item.classList.add('task-item-overdue');
  }
  return item;
}
