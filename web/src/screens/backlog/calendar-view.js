//! Режим «Календарь» — сетка месяца с точками задач по срокам (ТЗ §3.5).
//!
//! Сетка: Пн–Вс, сегодня выделено, выбранный день рамкой, вне-месячные ячейки
//! бледные. Сверху — навигация по месяцам. Под сеткой — список задач выбранного
//! дня (сортировка по времени), внизу — секция «Без даты». Разметка — только
//! `el()` (textContent).
//!
//! 0.7.11: сегментированный переключатель «Месяц / Неделя», шторка выбора
//! месяца/года с «Сегодня», сохранение выбранной даты и позиции скролла.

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

/** Подпись слота занятости из внешнего календаря (0.8.0). */
function busyLabel(slot) {
  const summary = String(slot?.summary ?? '').trim();
  return summary ? `Занято: ${summary}` : 'Занято';
}

/** Разложить интервалы занятости по локальным дням «YYYY-MM-DD». */
function busyByDay(busySlots) {
  const map = {};
  for (const slot of busySlots ?? []) {
    if (!slot?.startsAt) continue;
    const startDay = toLocalDay(slot.startsAt);
    const endDay = slot.endsAt ? toLocalDay(slot.endsAt) : startDay;
    let cursor = new Date(`${startDay}T00:00:00`);
    const last = new Date(`${endDay}T00:00:00`);
    let guard = 0;
    while (cursor <= last && guard < 31) {
      const iso = toLocalDay(cursor.toISOString());
      (map[iso] ??= []).push(slot);
      cursor = new Date(cursor.getTime() + 86_400_000);
      guard += 1;
    }
  }
  return map;
}

function dayCell(cell, { byDay, busyMap, selected, today, onSelectDay, priorities }) {
  const day = cell.iso;
  const tasks = byDay[day] ?? [];
  const busy = busyMap[day] ?? [];
  const classes = ['cal-day'];
  if (!cell.inMonth) classes.push('cal-day-out');
  if (day === today) classes.push('cal-day-today');
  if (day === selected) classes.push('cal-day-selected');

  const dots = tasks.slice(0, 3).map((task) => dotFor(task, priorities));
  if (tasks.length > 3) {
    dots.push(el('span', { className: 'cal-more', text: `+${tasks.length - 3}` }));
  }
  if (busy.length > 0) {
    dots.push(el('span', { className: 'cal-busy-dot', attrs: { 'data-busy': String(busy.length) } }));
  }

  return el('button', {
    className: classes.join(' '),
    attrs: {
      type: 'button',
      'data-day': day,
      'aria-label': `${day} — задач: ${tasks.length}${busy.length ? `, занято: ${busy.length}` : ''}`,
    },
    on: { click: () => onSelectDay(day) },
    children: [el('span', { className: 'cal-num', text: String(cell.day) }), el('span', { className: 'cal-dots', children: dots })],
  });
}

/** Недельный вид: вертикальный список дней с задачами. */
function weekView(state, { byDay, busyMap, selected, today, onSelectDay, onOpen, priorities }) {
  const { calYear: year, calMonth: month, calDay: sel } = state;
  // Вычислить ISO-неделю для выбранного дня.
  const selDate = new Date(sel + 'T00:00:00');
  const dayOfWeek = selDate.getDay(); // 0=Вс, 1=Пн, …
  const mondayOffset = dayOfWeek === 0 ? -6 : 1 - dayOfWeek; // Пн=0, Вс=6
  const monday = new Date(selDate);
  monday.setDate(selDate.getDate() + mondayOffset);

  const weekDays = [];
  for (let i = 0; i < 7; i++) {
    const d = new Date(monday);
    d.setDate(monday.getDate() + i);
    const iso = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
    const tasks = byDay[iso] ?? [];
    const busy = busyMap[iso] ?? [];
    const dayName = ['Пн', 'Вт', 'Ср', 'Чт', 'Пт', 'Сб', 'Вс'][i];
    const classes = ['cal-week-day'];
    if (iso === today) classes.push('cal-day-today');
    if (iso === sel) classes.push('cal-day-selected');

    const busyEl = busy.length
      ? el('ul', {
          className: 'cal-busy-list',
          children: busy.map((slot) => el('li', {
            className: 'cal-busy-item',
            text: busyLabel(slot),
          })),
        })
      : null;

    weekDays.push(
      el('div', {
        className: classes.join(' '),
        attrs: { 'data-day': iso },
        on: { click: () => onSelectDay(iso) },
        children: [
          el('div', { className: 'cal-week-header', children: [
            el('span', { className: 'cal-week-name', text: dayName }),
            el('span', { className: 'cal-week-num', text: String(d.getDate()) }),
          ] }),
          busyEl,
          tasks.length === 0
            ? (busyEl ? null : el('div', { className: 'cal-week-empty', text: '—' }))
            : el('ul', { className: 'cal-week-tasks', children: tasks.map((task) =>
                createTaskItem(task, { onOpen, priorities }),
              ) }),
        ].filter(Boolean),
      }),
    );
  }

  return el('div', { className: 'cal-week', children: weekDays });
}

/**
 * Собрать вид календаря.
 *
 * @param {object} state состояние экрана (задачи + фильтры + calYear/calMonth/calDay).
 * @param {object} options
 * @param {(task: object) => void} options.onOpen открыть карточку задачи.
 * @param {(day: string) => void} options.onSelectDay выбрать день ('YYYY-MM-DD').
 * @param {(delta: number) => void} options.onMonthChange сдвинуть месяц на delta.
 * @param {(view: 'month'|'week') => void} [options.onCalendarView] переключить режим.
 * @param {(year: number, month: number) => void} [options.onMonthPicker] открыть шторку месяца/года.
 * @param {Date} [options.now] текущее время (для «Сегодня» и испытаний).
 * @param {Array} [options.priorities] две пользовательские оси — для бейджа карточек.
 * @returns {HTMLElement}
 */
export function calendarView(state, { onOpen, onSelectDay, onMonthChange, onCalendarView, onMonthPicker, now = new Date(), priorities = null, busySlots = [] } = {}) {
  const { calYear: year, calMonth: month, calDay: selected, calendarView: view = 'month' } = state;
  const tasks = visibleTasks(state);
  const byDay = groupByDay(tasks);
  const busyMap = busyByDay(busySlots);
  const { noDate } = splitByDue(tasks);
  const today = toLocalDay(now.toISOString());

  // Сегментированный переключатель «Месяц / Неделя» + кнопка выбора месяца/года.
  const header = el('div', {
    className: 'cal-head',
    children: [
      el('button', {
        className: 'cal-nav',
        attrs: { type: 'button', 'aria-label': 'Предыдущий месяц' },
        on: { click: () => onMonthChange(-1) },
        children: [renderIcon('chevron-left')],
      }),
      el('div', {
        className: 'cal-title cal-title-btn',
        attrs: { role: 'button', tabindex: '0', 'aria-label': `Выбрать месяц: ${monthLabel(year, month)}` },
        on: {
          click: () => onMonthPicker?.(year, month),
          keydown: (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); onMonthPicker?.(year, month); } },
        },
        text: monthLabel(year, month),
      }),
      el('button', {
        className: 'cal-nav',
        attrs: { type: 'button', 'aria-label': 'Следующий месяц' },
        on: { click: () => onMonthChange(1) },
        children: [renderIcon('chevron-right')],
      }),
    ],
  });

  const segToggle = el('div', {
    className: 'cal-seg-toggle',
    children: [
      el('button', {
        className: `cal-seg-btn${view === 'month' ? ' cal-seg-active' : ''}`,
        attrs: { type: 'button', 'aria-label': 'Месяц', 'aria-pressed': view === 'month' ? 'true' : 'false' },
        on: { click: () => onCalendarView?.('month') },
        text: 'Месяц',
      }),
      el('button', {
        className: `cal-seg-btn${view === 'week' ? ' cal-seg-active' : ''}`,
        attrs: { type: 'button', 'aria-label': 'Неделя', 'aria-pressed': view === 'week' ? 'true' : 'false' },
        on: { click: () => onCalendarView?.('week') },
        text: 'Неделя',
      }),
    ],
  });

  const weekdays = el('div', {
    className: 'cal-weekdays',
    children: weekdayHeaders().map((day) => el('div', { className: 'cal-wd', text: day })),
  });

  const grid = view === 'month'
    ? el('div', {
        className: 'cal-grid',
        children: calendarCells(year, month).map((cell) =>
          dayCell(cell, { byDay, busyMap, selected, today, onSelectDay, priorities }),
        ),
      })
    : null;

  const weekEl = view === 'week'
    ? weekView(state, { byDay, busyMap, selected, today, onSelectDay, onOpen, priorities })
    : null;

  const dayTasks = byDay[selected] ?? [];
  const sorted = [...dayTasks].sort((a, b) => new Date(a.dueAt) - new Date(b.dueAt));
  const dayBusy = busyMap[selected] ?? [];

  const dayList = el('section', {
    className: 'cal-day-list',
    children: [
      el('h3', { className: 'cal-day-title', text: dayLabelRu(selected) }),
      dayBusy.length
        ? el('ul', {
            className: 'cal-busy-list cal-busy-list-day',
            children: dayBusy.map((slot) => el('li', {
              className: 'cal-busy-item',
              text: busyLabel(slot),
            })),
          })
        : null,
      dayTasks.length === 0
        ? (dayBusy.length ? null : el('p', { className: 'cal-day-empty', text: 'Задач на этот день нет.' }))
        : el('ul', {
            className: 'task-list',
            children: sorted.map((task) => createTaskItem(task, { onOpen, priorities, timeRange: true })),
          }),
    ].filter(Boolean),
  });

  const noDateEl = noDateSection(noDate, { onOpen, priorities });

  return el('div', {
    className: 'cal',
    children: [header, segToggle, weekdays, grid, weekEl, dayList, noDateEl].filter(Boolean),
  });
}
