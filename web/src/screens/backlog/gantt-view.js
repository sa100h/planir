//! Режим «Гант» — полосы по парам startAt..dueAt (ТЗ §3.4).
//!
//! Временная шкала — по дням (горизонтальная ось), «Сегодня» выделяется в шапке.
//! Полоса окрашена в цвет категории; длительность — по длине диапазона. Если
//! у задачи нет startAt (или он не валиден, или позже срока) — полоса в день срока.
//! Задачи без dueAt — отдельной секцией «Без даты» внизу. Как и список, фильтры
//! берутся от `visibleTasks(state)`.

import { el } from '../../components/dom.js';
import { noDateSection } from './no-date-section.js';
import { ganttBar, ganttDays, splitByDue, toLocalDay, visibleTasks, taskPriority } from './logic.js';

function shortDay(iso) {
  const d = new Date(`${iso}T12:00:00`);
  return String(d.getDate());
}

/** Одна строка Ганта: подпись + полоса. */
function ganttRow(task, { onOpen, days, today, priorities }) {
  const bar = ganttBar(task);
  const startIdx = days.indexOf(toLocalDay(bar.start.toISOString()));
  const endIdx = days.indexOf(bar.day);
  const done = task.status === 'done';
  const priority = taskPriority(task, priorities);
  const barClass = done
    ? 'gantt-bar gantt-bar-done'
    : /^[0-3]$/.test(priority)
      ? `gantt-bar gantt-bar-p${priority}`
      : 'gantt-bar';

  return el('div', {
    className: 'gantt-row',
    attrs: { 'data-task-id': task.id },
    children: [
      el('div', { className: 'gantt-label', text: task.title ?? '' }),
      el('div', {
        className: 'gantt-track',
        attrs: { style: `grid-template-columns: repeat(${days.length}, minmax(14px, 1fr))` },
        children: [
          el('button', {
            className: barClass,
            attrs: {
              type: 'button',
              style: `grid-column: ${startIdx + 1} / ${endIdx + 2}`,
              'aria-label': task.title ?? '',
              'data-task-id': task.id,
            },
            on: { click: () => onOpen(task) },
          }),
        ],
      }),
    ],
  });
}

/**
 * Собрать вид Ганта.
 *
 * @param {object} state состояние экрана (задачи + фильтры).
 * @param {object} options
 * @param {(task: object) => void} options.onOpen открыть карточку задачи.
 * @param {Date} [options.now] текущее время (для «Сегодня» и испытаний).
 * @param {Array} [options.priorities] две пользовательские оси — для цвета полосы.
 * @returns {HTMLElement}
 */
export function ganttView(state, { onOpen, now = new Date(), priorities = null } = {}) {
  const tasks = visibleTasks(state);
  const { dated, noDate } = splitByDue(tasks);
  const range = ganttDays(tasks);
  const today = toLocalDay(now.toISOString());

  const children = [];

  if (range) {
    const days = range.days;
    children.push(
      el('div', {
        className: 'gantt-head',
        children: [
          el('div', { className: 'gantt-label', text: '' }),
          el('div', {
            className: 'gantt-scale',
            attrs: { style: `grid-template-columns: repeat(${days.length}, minmax(14px, 1fr))` },
            children: days.map((day) =>
              el('div', {
                className: `gantt-day${day === today ? ' gantt-day-today' : ''}`,
                text: shortDay(day),
                attrs: { 'data-day': day },
              }),
            ),
          }),
        ],
      }),
    );

    const rows = dated.map((task) => ganttRow(task, { onOpen, days, today, priorities }));
    children.push(el('div', { className: 'gantt-body', children: rows }));
  } else {
    children.push(
      el('p', {
        className: 'gantt-empty',
        text: 'Нет задач со сроком — всё в секции «Без даты».',
      }),
    );
  }

  const noDateEl = noDateSection(noDate, { onOpen, priorities });
  if (noDateEl) {
    children.push(noDateEl);
  }

  return el('div', { className: 'gantt', children });
}
