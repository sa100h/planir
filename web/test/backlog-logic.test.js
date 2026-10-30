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
  pageQuery,
  tailHint,
} from '../src/screens/backlog/logic.js';
import { defaultFilters } from '../src/components/filters.js';

test('pageQuery: предел страницы и пустые фильтры не мусорят запрос', () => {
  const query = pageQuery(defaultFilters());
  assert.equal(query.limit, PAGE_LIMIT);
  assert.equal('cursor' in query, false);
  assert.equal('status' in query, false);
});

test('pageQuery: фильтры и курсор попадают в запрос', () => {
  const query = pageQuery({ status: 'todo', priority: '2', period: 'all', q: ' мама ' }, 'cur-1');
  assert.equal(query.status, 'todo');
  assert.equal(query.priority, '2');
  assert.equal(query.q, 'мама');
  assert.equal(query.cursor, 'cur-1');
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
  assert.equal(listPlaceholder({ ...initialState(), tasks: [{ id: 'a' }] }), null);
});

test('listPlaceholder: при непустом списке ни ошибка, ни загрузка его не заменяют', () => {
  const state = { ...initialState(), tasks: [{ id: 'a' }], loading: true, error: { status: 500 } };
  assert.equal(listPlaceholder(state), null);
});

test('emptyHint: подсказка зависит от активности фильтров', () => {
  assert.match(emptyHint(defaultFilters()), /Список пуст/);
  assert.match(emptyHint({ ...defaultFilters(), status: 'done' }), /фильтр/i);
});

test('tailHint: число задач попадает в подпись', () => {
  assert.match(tailHint(42), /42/);
  assert.match(tailHint(0), /0/);
});
