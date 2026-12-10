//! Чистые функции фильтров интерфейса (web/src/components/filters.js).
//!
//! Запускаются встроенным раннером Node (`node --test`) без DOM: `filters.js`
//! тянет `./dom.js` (на верхнем уровне только Intl-форматтеры) и `./statuses.js`
//! (данные) — ни то, ни другое не трогает `document` при загрузке, а сами
//! проверяемые функции DOM не используют.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  buildQuery,
  defaultFilters,
  filterCounts,
  filterTasks,
  hasActiveFilters,
} from '../src/components/filters.js';

test('defaultFilters возвращает 📋 (невыполненные), поиск пуст', () => {
  assert.deepEqual(defaultFilters(), { filter: 'all', q: '' });
});

test('buildQuery: 📋 — пустой запрос (всё невыполненное)', () => {
  assert.deepEqual(buildQuery({ filter: 'all', q: '' }), {});
});

test('buildQuery: ✓ выполненные — status=done', () => {
  assert.deepEqual(buildQuery({ filter: 'done', q: '' }), { status: 'done' });
});

test('buildQuery: иконки 🔥/⚡/↑/⏳ → priority 0/1/2/3 строкой', () => {
  assert.deepEqual(buildQuery({ filter: '0', q: '' }), { priority: '0' });
  assert.deepEqual(buildQuery({ filter: '1', q: '' }), { priority: '1' });
  assert.deepEqual(buildQuery({ filter: '2', q: '' }), { priority: '2' });
  assert.deepEqual(buildQuery({ filter: '3', q: '' }), { priority: '3' });
});

test('buildQuery: искать по запросу на сервере не нужно — q не попадает в запрос', () => {
  const query = buildQuery({ filter: 'all', q: '  мама  ' });
  assert.deepEqual(query, {});
});

test('hasActiveFilters: false на значениях по умолчанию', () => {
  assert.equal(hasActiveFilters(defaultFilters()), false);
});

test('hasActiveFilters: true для каждого выбранного фильтра-иконки', () => {
  assert.equal(hasActiveFilters({ filter: '0', q: '' }), true);
  assert.equal(hasActiveFilters({ filter: '1', q: '' }), true);
  assert.equal(hasActiveFilters({ filter: '2', q: '' }), true);
  assert.equal(hasActiveFilters({ filter: '3', q: '' }), true);
  assert.equal(hasActiveFilters({ filter: 'done', q: '' }), true);
});

test('hasActiveFilters: true для непустого поиска', () => {
  assert.equal(hasActiveFilters({ filter: 'all', q: 'x' }), true);
  assert.equal(hasActiveFilters({ filter: 'all', q: '   ' }), false);
});

test('filterTasks: 📋 — невыполненные, без выполненных, без сортировки', () => {
  const tasks = [
    { id: '1', status: 'todo', priority: '0', title: 'a' },
    { id: '2', status: 'done', priority: '1', title: 'b' },
    { id: '3', status: 'todo', priority: '2', title: 'c' },
  ];
  const out = filterTasks(tasks, { filter: 'all', q: '' });
  assert.deepEqual(out.map((t) => t.id), ['1', '3']);
});

test('filterTasks: ✓ — только выполненные', () => {
  const tasks = [
    { id: '1', status: 'todo', priority: '0', title: 'a' },
    { id: '2', status: 'done', priority: '1', title: 'b' },
    { id: '3', status: 'done', priority: '2', title: 'c' },
  ];
  assert.deepEqual(filterTasks(tasks, { filter: 'done', q: '' }).map((t) => t.id), ['2', '3']);
});

test('filterTasks: 🔥/⚡/↑/⏳ — по приоритету, без выполненных', () => {
  const tasks = [
    { id: '1', status: 'todo', priority: '0', title: 'a' },
    { id: '2', status: 'done', priority: '0', title: 'b' },
    { id: '3', status: 'todo', priority: '1', title: 'c' },
  ];
  assert.deepEqual(filterTasks(tasks, { filter: '0', q: '' }).map((t) => t.id), ['1']);
  assert.deepEqual(filterTasks(tasks, { filter: '1', q: '' }).map((t) => t.id), ['3']);
  assert.deepEqual(filterTasks(tasks, { filter: '2', q: '' }).map((t) => t.id), []);
});

test('filterTasks: поиск — по заголовку и тегам, нечувствителен к регистру', () => {
  const tasks = [
    { id: '1', status: 'todo', priority: '0', title: 'Купить молоко', tags: ['Дом'] },
    { id: '2', status: 'todo', priority: '0', title: 'Сходить к врачу', tags: ['Здоровье'] },
    { id: '3', status: 'done', priority: '1', title: 'Купить кофе', tags: ['Дом'] },
  ];
  assert.deepEqual(filterTasks(tasks, { filter: 'all', q: 'молоко' }).map((t) => t.id), ['1']);
  assert.deepEqual(filterTasks(tasks, { filter: 'all', q: '#дом' }).map((t) => t.id), ['1']);
  assert.deepEqual(filterTasks(tasks, { filter: 'all', q: 'дом' }).map((t) => t.id), ['1']);
  assert.deepEqual(filterTasks(tasks, { filter: 'all', q: 'врач' }).map((t) => t.id), ['2']);
  // поиск соседствует с фильтром: выполненный «Купить кофе» не найден,
  // т.к. 📋 скрывает выполненные
  assert.deepEqual(filterTasks(tasks, { filter: 'all', q: 'кофе' }).map((t) => t.id), []);
  assert.deepEqual(filterTasks(tasks, { filter: 'done', q: 'кофе' }).map((t) => t.id), ['3']);
});

test('filterCounts: невыполненные — суммарно и по приоритетам; выполненные — счётчик ✓', () => {
  const tasks = [
    { status: 'todo', priority: '0' },
    { status: 'todo', priority: '1' },
    { status: 'todo', priority: '1' },
    { status: 'done', priority: '0' },
    { status: 'done', priority: '2' },
    { status: 'done', priority: '2' },
  ];
  assert.deepEqual(filterCounts(tasks), { all: 3, done: 3, '0': 1, '1': 2, '2': 0, '3': 0 });
});

test('filterCounts: выполненные не считают в 📋 и в приоритетах', () => {
  const tasks = [
    { status: 'done', priority: '0' },
    { status: 'done', priority: '1' },
  ];
  assert.deepEqual(filterCounts(tasks), { all: 0, done: 2, '0': 0, '1': 0, '2': 0, '3': 0 });
});
