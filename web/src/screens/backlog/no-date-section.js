//! Секция «Без даты» — задачи без срока, общий шов для Ганта и Календаря.
//!
//! Оба режима (ТЗ §3.4/§3.5) выводят под диаграммой/сеткой отдельную секцию
//! для задач без dueAt. Разметка — через `el()` (textContent, без innerHTML).

import { el } from '../../components/dom.js';
import { createTaskItem } from '../../components/task-item.js';

/**
 * Секция «Без даты».
 *
 * @param {Array} tasks задачи без валидной даты.
 * @param {object} options
 * @param {(task: object) => void} options.onOpen открыть карточку задачи.
 * @param {Array} [options.priorities] две пользовательские оси — для бейджа карточки.
 * @returns {HTMLElement|null} null — секция пуста (не рендерится).
 */
export function noDateSection(tasks, { onOpen, priorities = null }) {
  if (!tasks || tasks.length === 0) {
    return null;
  }
  return el('section', {
    className: 'no-date',
    attrs: { 'data-section': 'no-date' },
    children: [
      el('h3', { className: 'no-date-h', text: `Без даты (${tasks.length})` }),
      el('ul', {
        className: 'task-list',
        children: tasks.map((task) => createTaskItem(task, { onOpen, priorities })),
      }),
    ],
  });
}
