//! Чистые функции фильтров интерфейса (web/src/components/filters.js).
//!
//! Запускаются встроенным раннером Node (`node --test`) без DOM: `filters.js`
//! тянет `./dom.js` (на верхнем уровне только Intl-форматтеры) и `./statuses.js`
//! (данные) — ни то, ни другое не трогает `document` при загрузке, а сами
//! проверяемые функции DOM не используют.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import { buildQuery, defaultFilters, hasActiveFilters } from '../src/components/filters.js';

const DAY_MS = 24 * 60 * 60 * 1000;

test('defaultFilters возвращает значения по умолчанию', () => {
  assert.deepEqual(defaultFilters(), { status: '', period: 'all', priority: '', q: '' });
});

test('buildQuery: период all не добавляет dueFrom/dueTo', () => {
  const query = buildQuery({ ...defaultFilters(), period: 'all' }, new Date(2026, 9, 12, 15, 30));
  assert.equal('dueFrom' in query, false);
  assert.equal('dueTo' in query, false);
});

test('buildQuery: период today строится в локальном времени', () => {
  const now = new Date(2026, 9, 12, 15, 30);
  const query = buildQuery({ ...defaultFilters(), period: 'today' }, now);

  // Граница — локальная полночь того же дня.
  const localMidnight = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  assert.equal(Date.parse(query.dueFrom), localMidnight.getTime());

  // Ширина окна ровно «сутки минус 1 мс».
  assert.equal(Date.parse(query.dueTo) - Date.parse(query.dueFrom), 86_399_999);
});

test('buildQuery: период week — от сейчас до сейчас+7д', () => {
  const now = new Date(2026, 9, 12, 15, 30);
  const query = buildQuery({ ...defaultFilters(), period: 'week' }, now);
  assert.equal(Date.parse(query.dueFrom), now.getTime());
  assert.equal(Date.parse(query.dueTo), now.getTime() + 7 * DAY_MS);
});

test('buildQuery: период overdue — есть dueTo, нет dueFrom', () => {
  const now = new Date(2026, 9, 12, 15, 30);
  const query = buildQuery({ ...defaultFilters(), period: 'overdue' }, now);
  assert.equal('dueFrom' in query, false);
  assert.equal(Date.parse(query.dueTo), now.getTime());
});

test('buildQuery: пустые status и q не попадают в запрос', () => {
  const query = buildQuery({ ...defaultFilters(), status: '', q: '   ' }, new Date(2026, 9, 12));
  assert.equal('status' in query, false);
  assert.equal('q' in query, false);
});

test('buildQuery: q с пробелами обрезается', () => {
  const query = buildQuery({ ...defaultFilters(), q: '  hello  ' }, new Date(2026, 9, 12));
  assert.equal(query.q, 'hello');
});

test('buildQuery: непустой status попадает в запрос', () => {
  const query = buildQuery({ ...defaultFilters(), status: 'done' }, new Date(2026, 9, 12));
  assert.equal(query.status, 'done');
});

test('buildQuery: priority 0 попадает строкой "0" (проверка !== "", а не truthy)', () => {
  const query = buildQuery({ ...defaultFilters(), priority: 0 }, new Date(2026, 9, 12));
  assert.equal(query.priority, '0');
});

test('buildQuery: priority "" не попадает', () => {
  const query = buildQuery({ ...defaultFilters(), priority: '' }, new Date(2026, 9, 12));
  assert.equal('priority' in query, false);
});

test('hasActiveFilters: false на значениях по умолчанию', () => {
  assert.equal(hasActiveFilters(defaultFilters()), false);
});

test('hasActiveFilters: true для каждого непустого фильтра', () => {
  assert.equal(hasActiveFilters({ ...defaultFilters(), status: 'done' }), true);
  assert.equal(hasActiveFilters({ ...defaultFilters(), priority: 1 }), true);
  assert.equal(hasActiveFilters({ ...defaultFilters(), q: 'x' }), true);
  assert.equal(hasActiveFilters({ ...defaultFilters(), period: 'today' }), true);
});

test('hasActiveFilters: priority 0 — активен', () => {
  assert.equal(hasActiveFilters({ ...defaultFilters(), priority: 0 }), true);
});
