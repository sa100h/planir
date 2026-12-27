//! Режим «Календарь» — сетка месяца с точками задач по срокам (ТЗ §3.5).
//!
//! Сетка: Пн–Вс, сегодня выделено, выбранный день рамкой, вне-месячные ячейки
//! бледные. Сверху — навигация по месяцам. Под сеткой — список задач выбранного
//! дня (сортировка по времени), внизу — секция «Без даты». Разметка — только
//! `el()` (textContent).

import { el } from '../../components/dom.js';
import { renderIcon } from '../../components/icons.js';
import { createTaskItem } from '../../components/task-item.js';
import { noDateSection } from './no-date-section.js';
import { taskPriority } from './logic.js';
import {
  calendarCells,
  dayLabelRu,
  groupByDay,
  monthLabel,
  splitByDue,
  toLocalDay,
  visibleTasks,
  weekdayHeaders,
} from './logic.js';

function dotFor(task, priorities) {
  const done = task.status === 'done';
  const priority = taskPriority(task, priorities);
  const className = done
    ? 'cal-dot cal-dot-done'
    : /^[0-3]$/.test(priority)
      ? `cal-dot cal-dot-p${priority}`
      : 'cal-dot';
  return el('span', { className });
}

function dayCell(cell, { byDay, selected, today, onSelectDay, priorities }) {
  const day = cell.iso;
  const tasks = byDay[day] ?? [];
  const classes = ['cal-day'];
  if (!cell.inMonth) classes.push('cal-day-out');
  if (day === today) classes.push('cal-day-today');
  if (day === selected) classes.push('cal-day-selected');

  const dots = tasks.slice(0, 3).map((task) => dotFor(task, priorities));
  if (tasks.length > 3) {
    dots.push(el('span', { className: 'cal-more', text: `+${tasks.length - 3}` }));
  }

  return el('button', {
    className: classes.join(' '),
    attrs: {
      type: 'button',
      'data-day': day,
      'aria-label': `${day} — задач: ${tasks.length}`,
    },
    on: { click: () => onSelectDay(day) },
    children: [el('span', { className: 'cal-num', text: String(cell.day) }), el('span', { className: 'cal-dots', children: dots })],
  });
}

/**
 * Собрать вид календаря.
 *
 * @param {object} state состояние экрана (задачи + фильтры + calYear/calMonth/calDay).
 * @param {object} options
 * @param {(task: object) => void} options.onOpen открыть карточку задачи.
 * @param {(day: string) => void} options.onSelectDay выбрать день ('YYYY-MM-DD').
 * @param {(delta: number) => void} options.onMonthChange сдвинуть месяц на delta.
 * @param {Date} [options.now] текущее время (для «Сегодня» и испытаний).
 * @param {Array} [options.priorities] две пользовательские оси — для бейджа карточек.
 * @returns {HTMLElement}
 */
export function calendarView(state, { onOpen, onSelectDay, onMonthChange, now = new Date(), priorities = null } = {}) {
  const { calYear: year, calMonth: month, calDay: selected } = state;
  const tasks = visibleTasks(state);
  const byDay = groupByDay(tasks);
  const { noDate } = splitByDue(tasks);
  const today = toLocalDay(now.toISOString());

  const header = el('div', {
    className: 'cal-head',
    children: [
      el('button', {
        className: 'cal-nav',
        attrs: { type: 'button', 'aria-label': 'Предыдущий месяц' },
        on: { click: () => onMonthChange(-1) },
        children: [renderIcon('chevron-left')],
      }),
      el('div', { className: 'cal-title', text: monthLabel(year, month) }),
      el('button', {
        className: 'cal-nav',
        attrs: { type: 'button', 'aria-label': 'Следующий месяц' },
        on: { click: () => onMonthChange(1) },
        children: [renderIcon('chevron-right')],
      }),
    ],
  });

  const weekdays = el('div', {
    className: 'cal-weekdays',
    children: weekdayHeaders().map((day) => el('div', { className: 'cal-wd', text: day })),
  });

  const grid = el('div', {
    className: 'cal-grid',
    children: calendarCells(year, month).map((cell) =>
      dayCell(cell, { byDay, selected, today, onSelectDay, priorities }),
    ),
  });

  const dayTasks = byDay[selected] ?? [];
  const sorted = [...dayTasks].sort((a, b) => new Date(a.dueAt) - new Date(b.dueAt));

  const dayList = el('section', {
    className: 'cal-day-list',
    children: [
      el('h3', { className: 'cal-day-title', text: dayLabelRu(selected) }),
      dayTasks.length === 0
        ? el('p', { className: 'cal-day-empty', text: 'Задач на этот день нет.' })
        : el('ul', {
            className: 'task-list',
            children: sorted.map((task) => createTaskItem(task, { onOpen, priorities })),
          }),
    ],
  });

  const noDateEl = noDateSection(noDate, { onOpen, priorities });

  return el('div', {
    className: 'cal',
    children: [header, weekdays, grid, dayList, noDateEl].filter(Boolean),
  });
}
