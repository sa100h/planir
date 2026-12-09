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
  emptyHint,
  initialState,
  listPlaceholder,
  PAGE_LIMIT,
  groupMatrix,
  pageQuery,
  tailHint,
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
