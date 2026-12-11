//! Карточка задачи: поля, смена статуса, удаление (P7-T2).
//!
//! Карточка — только представление: запросы делает экран (`index.js`), сюда
//! приходят intent'ы (`onStatus`, `onDelete`). Ошибки показываются внутри карточки,
//! чтобы человек видел причину (например, 422 на недопустимый переход статуса).

import { el, formatFull } from '../../components/dom.js';
import { STATUS_LABELS, priorityLabel, statusChoices } from '../../components/statuses.js';
import { errorBlock } from '../../components/states.js';

/**
 * Собрать карточку задачи.
 *
 * @param {object} options
 * @param {object} options.task задача из API.
 * @param {() => void} options.onBack вернуться к списку.
 * @param {(status: string) => void} options.onStatus смена статуса.
 * @param {() => void} options.onDelete удаление (подтверждение спрашивает экран).
 * @param {boolean} [options.busy] идёт запрос — кнопки блокируются.
 * @param {Error|null} [options.error] ошибка последнего действия.
 * @returns {HTMLElement}
 */
export function createTaskCard({ task, onBack, onStatus, onDelete, busy = false, error = null }) {
  const field = (label, value) =>
    value
      ? el('div', {
          className: 'field',
          children: [
            el('span', { className: 'field-label', text: label }),
            el('span', { className: 'field-value', text: value }),
          ],
        })
      : null;

  const statusButtons = statusChoices(task.status).map((choice) =>
    el('button', {
      className: 'button button-status',
      text: choice.label,
      attrs: { type: 'button', disabled: busy ? 'disabled' : null, 'data-status': choice.status },
      on: { click: () => onStatus(choice.status) },
    }),
  );

  return el('section', {
    className: 'card',
    attrs: { 'data-task-id': task.id },
    children: [
      el('div', {
        className: 'card-head',
        children: [
          el('button', {
            className: 'button button-ghost',
            text: '← К списку',
            attrs: { type: 'button' },
            on: { click: () => onBack() },
          }),
          el('span', {
            className: `chip chip-status chip-${task.status}`,
            text: STATUS_LABELS[task.status] ?? task.status,
          }),
        ],
      }),
      el('h2', { className: 'card-title', text: task.title ?? '' }),
      task.description ? el('p', { className: 'card-description', text: task.description }) : null,
      el('div', {
        className: 'card-fields',
        children: [
          field('Срок', formatFull(task.dueAt, task.dueHasTime)),
          field('Напомнить', formatFull(task.remindAt)),
          field('Приоритет', priorityLabel(task.priority)),
          field('Теги', (task.tags ?? []).map((tag) => `#${tag}`).join(' ')),
          field('Создана', formatFull(task.createdAt)),
          field('Изменена', formatFull(task.updatedAt)),
        ],
      }),
      error ? errorBlock(error) : null,
      el('h3', { className: 'card-subtitle', text: 'Статус' }),
      el('div', { className: 'button-row', children: statusButtons }),
      el('h3', { className: 'card-subtitle', text: 'Удаление' }),
      el('div', {
        className: 'button-row',
        children: [
          el('button', {
            className: 'button button-danger',
            text: 'Удалить задачу',
            attrs: { type: 'button', disabled: busy ? 'disabled' : null },
            on: { click: () => onDelete() },
          }),
        ],
      }),
    ],
  });
}
