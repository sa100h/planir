//! Чистая логика экрана «Задачи» (web/src/screens/backlog/logic.js).
//!
//! Список задач держал в конструкторе сборку запроса и склейку страниц — код,
//! который раньше можно было проверить только глазами. Теперь это чистые
//! функции (карта t_5c4354b1).

import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  applyLoadError,
  applyPage,
  calendarCells,
  dayLabelRu,
  daysInMonth,
  emptyHint,
  ganttBar,
  ganttDays,
  groupByDay,
  initialState,
  listPlaceholder,
  monthLabel,
  PAGE_LIMIT,
  groupMatrix,
  pageQuery,
  shiftMonth,
  splitByDue,
  tailHint,
  toLocalDay,
  visibleTasks,
} from '../src/screens/backlog/logic.js';
import { defaultFilters } from '../src/components/filters.js';

function makeTask(overrides) {
  return { id: 'x', title: 'x', status: 'active', priority: 0, dueAt: null, ...overrides };
}

test('pageQuery: предел страницы и фильтр 📋 (по умолчанию) не мусорят запрос', () => {
  const query = pageQuery(defaultFilters());
  assert.equal(query.limit, PAGE_LIMIT);
  assert.equal('cursor' in query, false);
  assert.equal('status' in query, false);
  assert.equal('priority' in query, false);
  assert.equal('q' in query, false);
});

test('pageQuery: фильтр 📋 с поиском не шлёт q на сервер (поиск — клиентский)', () => {
  const query = pageQuery({ filter: 'all', q: ' мама ' }, 'cur-1');
  assert.equal(query.limit, PAGE_LIMIT);
  assert.equal('q' in query, false);
  assert.equal(query.cursor, 'cur-1');
});

test('pageQuery: ✓ выполненные — status=done на сервере', () => {
  const query = pageQuery({ filter: 'done', q: '' }, 'cur-1');
  assert.equal(query.status, 'done');
  assert.equal(query.cursor, 'cur-1');
});

test('pageQuery: иконки 🔥/⚡/↑/⏳ — priority на сервере', () => {
  assert.equal(pageQuery({ filter: '0', q: '' }).priority, '0');
  assert.equal(pageQuery({ filter: '1', q: '' }).priority, '1');
  assert.equal(pageQuery({ filter: '2', q: '' }).priority, '2');
  assert.equal(pageQuery({ filter: '3', q: '' }).priority, '3');
});

test('applyPage: первая страница заменяет список, следующая дописывает', () => {
  const base = { ...initialState(), tasks: [{ id: 'a' }], cursor: 'a' };
  const reset = applyPage(base, { tasks: [{ id: 'b' }], hasMore: true, cursor: 'b' }, true);
  assert.deepEqual(reset.tasks.map((task) => task.id), ['b']);
  assert.equal(reset.cursor, 'b');
  assert.equal(reset.hasMore, true);

  const appended = applyPage(base, { tasks: [{ id: 'c' }], hasMore: false }, false);
  assert.deepEqual(appended.tasks.map((task) => task.id), ['a', 'c']);
  assert.equal(appended.hasMore, false);
});

test('applyPage: без курсора берётся id последней задачи', () => {
  const state = applyPage(initialState(), { tasks: [{ id: 'x' }, { id: 'y' }] }, true);
  assert.equal(state.cursor, 'y');
});

test('applyPage: пустая страница не теряет прежний список', () => {
  const base = { ...initialState(), tasks: [{ id: 'a' }], cursor: 'a' };
  const next = applyPage(base, null, false);
  assert.deepEqual(next.tasks.map((task) => task.id), ['a']);
  assert.equal(next.hasMore, false);
});

test('applyLoadError: первая страница очищает список, догрузка — нет', () => {
  const base = { ...initialState(), tasks: [{ id: 'a' }], cursor: 'a' };
  const error = { status: 500, message: 'boom' };

  const first = applyLoadError(base, error, true);
  assert.deepEqual(first.tasks, []);
  assert.equal(first.error, error);

  const next = applyLoadError(base, error, false);
  assert.deepEqual(next.tasks.map((task) => task.id), ['a']);
  assert.equal(next.error, error);
});

test('listPlaceholder: загрузка, отказ, пусто и «рисуй список»', () => {
  assert.equal(listPlaceholder({ ...initialState(), loading: true }), 'loading');
  assert.equal(listPlaceholder({ ...initialState(), error: { status: 500 } }), 'error');
  assert.equal(listPlaceholder(initialState()), 'empty');
  assert.equal(
    listPlaceholder({ ...initialState(), tasks: [{ id: 'a', status: 'todo', priority: '1' }] }),
    null,
  );
});

test('listPlaceholder: всё выполнено, фильтр 📋 — empty', () => {
  const state = {
    ...initialState(),
    tasks: [{ id: 'a', status: 'done', priority: '1', title: 'done-1' }],
    filters: { filter: 'all', q: '' },
  };
  assert.equal(listPlaceholder(state), 'empty');
});

test('listPlaceholder: поиск ничего не нашёл — empty', () => {
  const state = {
    ...initialState(),
    tasks: [{ id: 'a', status: 'todo', priority: '1', title: 'молоко' }],
    filters: { filter: 'all', q: 'банан' },
  };
  assert.equal(listPlaceholder(state), 'empty');
});

test('listPlaceholder: при непустом списке ни ошибка, ни загрузка его не заменяют', () => {
  const state = {
    ...initialState(),
    tasks: [{ id: 'a', status: 'todo', priority: '1' }],
    loading: true,
    error: { status: 500 },
  };
  assert.equal(listPlaceholder(state), null);
});

test('emptyHint: подсказка зависит от фильтров и от того, были ли задачи', () => {
  assert.match(emptyHint(defaultFilters()), /Список пуст/);
  assert.match(emptyHint({ filter: 'done', q: '' }), /фильтр/i);
  const allDone = [{ status: 'done', priority: '1' }];
  assert.match(emptyHint(defaultFilters(), allDone), /выполнено/);
});

test('tailHint: число задач попадает в подпись', () => {
  assert.match(tailHint(42), /42/);
  assert.match(tailHint(0), /0/);
});

test('groupMatrix ставит задачи в квадранты по приоритету P0..P3', () => {
  const tasks = [
    makeTask({ id: 'a', priority: 0 }),
    makeTask({ id: 'b', priority: 1 }),
    makeTask({ id: 'c', priority: 2 }),
    makeTask({ id: 'd', priority: 3 }),
    makeTask({ id: 'e', priority: 0 }),
  ];

  const groups = groupMatrix(tasks);

  assert.deepEqual(groups['0'].map((t) => t.id), ['a', 'e']);
  assert.deepEqual(groups['1'].map((t) => t.id), ['b']);
  assert.deepEqual(groups['2'].map((t) => t.id), ['c']);
  assert.deepEqual(groups['3'].map((t) => t.id), ['d']);
  assert.deepEqual(groups.other, []);
});

test('groupMatrix: строковые приоритеты и приоритеты вне 0..3', () => {
  const tasks = [
    makeTask({ id: 'str', priority: '2' }),
    makeTask({ id: 'unknown', priority: 9 }),
    makeTask({ id: 'missing', priority: undefined }),
    makeTask({ id: 'nullish', priority: null }),
  ];

  const groups = groupMatrix(tasks);

  assert.deepEqual(groups['2'].map((t) => t.id), ['str']);
  assert.deepEqual(groups.other.map((t) => t.id), ['unknown', 'missing', 'nullish']);
});

test('groupMatrix пустого набора возвращает пустые квадранты и без mutation входа', () => {
  const tasks = [];
  const groups = groupMatrix(tasks);

  assert.deepEqual(groups['0'], []);
  assert.deepEqual(groups['1'], []);
  assert.deepEqual(groups['2'], []);
  assert.deepEqual(groups['3'], []);
  assert.deepEqual(groups.other, []);
  assert.deepEqual(tasks, []);
  assert.deepEqual(groupMatrix(null).other, []);

});
test('toLocalDay: переводит ISO в локальный день, мусор — в null', () => {
  const day = toLocalDay('2026-11-01T12:00:00.000Z');
  assert.match(day, /^2026-1[01]-\d{2}$/);
  assert.equal(toLocalDay('не-дата'), null);
  assert.equal(toLocalDay(null), null);
  assert.equal(toLocalDay(undefined), null);
});

test('splitByDue: задачи со сроком — в dated, остальные — в Без даты', () => {
  const tasks = [
    { id: 'a', dueAt: '2026-11-01T10:00:00.000Z' },
    { id: 'b', dueAt: null },
    { id: 'c', dueAt: 'мусор' },
    { id: 'd', dueAt: '2026-11-03T10:00:00.000Z' },
  ];
  const { dated, noDate } = splitByDue(tasks);
  assert.deepEqual(dated.map((t) => t.id), ['a', 'd']);
  assert.deepEqual(noDate.map((t) => t.id), ['b', 'c']);
});

test('groupByDay: задачи складываются по локальным дням', () => {
  const tasks = [
    { id: 'a', dueAt: '2026-11-01T09:00:00.000Z' },
    { id: 'b', dueAt: '2026-11-01T15:00:00.000Z' },
    { id: 'c', dueAt: '2026-11-03T09:00:00.000Z' },
    { id: 'd', dueAt: null },
  ];
  const groups = groupByDay(tasks);
  const all = Object.values(groups).flat().map((t) => t.id).sort();
  assert.deepEqual(all, ['a', 'b', 'c']);
});

test('ganttBar: диапазон startAt..dueAt', () => {
  const bar = ganttBar({
    dueAt: '2026-11-05T10:00:00.000Z',
    startAt: '2026-11-01T10:00:00.000Z',
  });
  assert.ok(bar);
  assert.equal(bar.day, toLocalDay('2026-11-05T10:00:00.000Z'));
  assert.ok(bar.start.getTime() <= bar.end.getTime());
});

test('ganttBar: нет startAt — полоса в день срока', () => {
  const bar = ganttBar({ dueAt: '2026-11-05T10:00:00.000Z', startAt: null });
  assert.ok(bar);
  assert.equal(toLocalDay(bar.start.toISOString()), bar.day);
});

test('ganttBar: startAt позже срока — полоса в день срока', () => {
  const bar = ganttBar({
    dueAt: '2026-11-05T10:00:00.000Z',
    startAt: '2026-11-10T10:00:00.000Z',
  });
  assert.ok(bar);
  assert.equal(toLocalDay(bar.start.toISOString()), bar.day);
});

test('ganttBar: без dueAt — null', () => {
  assert.equal(ganttBar({ id: 'x', startAt: '2026-11-01T10:00:00.000Z' }), null);
});

test('ganttDays: от самой ранней полосы до самого позднего срока', () => {
  const tasks = [
    { id: 'a', dueAt: '2026-11-05T10:00:00.000Z', startAt: '2026-11-01T10:00:00.000Z' },
    { id: 'b', dueAt: '2026-11-03T10:00:00.000Z' },
  ];
  const range = ganttDays(tasks);
  assert.ok(range);
  assert.equal(range.minDay, toLocalDay('2026-11-01T10:00:00.000Z'));
  assert.equal(range.maxDay, toLocalDay('2026-11-05T10:00:00.000Z'));
  assert.equal(range.days.length, 5);
});

test('ganttDays: нет срочных задач — null', () => {
  assert.equal(ganttDays([{ id: 'x', dueAt: null }]), null);
  assert.equal(ganttDays([]), null);
});

test('calendarCells: 42 ячейки, начиная с понедельника, inMonth корректно', () => {
  const cells = calendarCells(2026, 10);
  assert.equal(cells.length, 42);
  const inMonth = cells.filter((c) => c.inMonth);
  assert.equal(inMonth.length, 30);
  assert.ok(inMonth.every((c) => c.iso.startsWith('2026-11')));
  const d0 = new Date(`${cells[0].iso}T12:00:00`);
  assert.equal(d0.getDay(), 1);
});

test('monthLabel и daysInMonth', () => {
  assert.equal(monthLabel(2026, 11), 'Декабрь 2026');
  assert.equal(daysInMonth(2026, 11), 31);
  assert.equal(daysInMonth(2026, 1), 28);
});

test('shiftMonth: меняет год при переходе через декабрь', () => {
  assert.deepEqual(shiftMonth(2026, 0, -1), { year: 2025, month: 11 });
  assert.deepEqual(shiftMonth(2026, 11, 1), { year: 2027, month: 0 });
});

test('dayLabelRu: читаемая подпись дня', () => {
  assert.equal(dayLabelRu('2026-12-07'), 'Пн, 7 дек');
  assert.equal(dayLabelRu('не-дата'), '');
  assert.equal(dayLabelRu(null), '');
});
