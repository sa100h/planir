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
  filterTasks,
  hasActiveFilters,
  toBarCounts,
} from '../src/components/filters.js';

test('defaultFilters возвращает 📋 (все задачи), поиск пуст', () => {
  assert.deepEqual(defaultFilters(), { filter: 'all', q: '' });
});

test('buildQuery: 📋 — пустой запрос (все задачи)', () => {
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

test('filterTasks: 📋 — невыполненные (список), без выполненных, без сортировки', () => {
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

test('toBarCounts: сводит агрегат сервера к формату кнопок панели', () => {
  assert.deepEqual(toBarCounts({ all: 120, done: 2, p0: 29, p1: 29, p2: 30, p3: 30 }), {
    all: 120,
    done: 2,
    '0': 29,
    '1': 29,
    '2': 30,
    '3': 30,
  });
});

test('toBarCounts: нет цифры — 0; пустой набор — null (панель без счётчиков)', () => {
  assert.deepEqual(toBarCounts({ all: 1 }), { all: 1, done: 0, '0': 0, '1': 0, '2': 0, '3': 0 });
  assert.equal(toBarCounts(null), null);
});

test('toBarCounts: инвариант p0+p1+p2+p3+done == all (как на сервере)', () => {
  const api = { all: 120, done: 2, p0: 29, p1: 29, p2: 30, p3: 30 };
  const bar = toBarCounts(api);
  assert.equal(bar['0'] + bar['1'] + bar['2'] + bar['3'] + bar.done, bar.all);
});
