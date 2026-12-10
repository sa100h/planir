//! Чистые функции форматирования из web/src/components/dom.js.
//!
//! `el`/`clear`/`mount` не испытываются: им нужен DOM, которого в Node нет —
//! это отдельная задача. `formatDue`/`formatFull`/`isOverdue` — чистые: на
//! верхнем уровне `dom.js` при загрузке создаются только Intl-форматтеры,
//! `document` не трогаются.
//!
//! Правила, без которых тест будет врать:
//! 1. Даты строятся в **локальном** времени (`new Date(2026, 9, 12, 18, 0)`) —
//!    `formatDue` решает «это полночь?» по локальным часам, поэтому
//!    UTC-метки дают разный результат на разных хостах.
//! 2. Ожидаемые строки — **литералы**, снятые фактическим прогоном:
//!    `node probe-dom.mjs` (см. docs/tasks/t_f2acf617.md). Считать ожидание
//!    тем же `Intl` внутри теста нельзя — проверка станет пустой и ничего не
//!    поймает.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import { formatDue, formatFull, isOverdue } from '../src/components/dom.js';

// Фактический вывод formatDue/formatFull на метках, снятый прогоном.
const NOW = new Date(2026, 11, 9, 14, 30);
const ISO_18 = new Date(2026, 11, 10, 18, 0).toISOString();
const ISO_MIDNIGHT = new Date(2026, 11, 10, 0, 0).toISOString();
const ISO_TODAY = new Date(2026, 11, 9, 11, 0).toISOString();

test('formatDue: null и пустая строка — пустая строка', () => {
  assert.equal(formatDue(null), '');
  assert.equal(formatDue(''), '');
});

test('formatDue: неразбранная строка — пустая строка', () => {
  assert.equal(formatDue('не дата'), '');
});

test('formatDue: сегодня — HH:MM сегодня', () => {
  assert.equal(formatDue(ISO_TODAY, NOW), '11:00 сегодня');
});

test('formatDue: сегодня в полночь — «00:00 сегодня»', () => {
  assert.equal(formatDue(new Date(2026, 11, 9, 0, 0).toISOString(), NOW), '00:00 сегодня');
});

test('formatDue: не сегодня, без времени — дата и день недели', () => {
  assert.equal(formatDue(ISO_MIDNIGHT, NOW, false), '10 дек., чт');
});
test('formatDue: не сегодня, без времени, но с явным временем — дата и время', () => {
  assert.equal(formatDue(ISO_MIDNIGHT, NOW, true), '10 дек., 00:00');
});

test('formatDue: не сегодня, с временем — дата и время', () => {
  assert.equal(formatDue(ISO_18, NOW), '10 дек., 18:00');
});

test('formatFull: валидная метка — дата и время', () => {
  assert.equal(formatFull(ISO_18), '10.12.2026 18:00');
});

test('formatFull: без времени — только дата (0.3.0-1)', () => {
  assert.equal(formatFull(ISO_MIDNIGHT, false), '10.12.2026');
});

test('formatFull: null и невалидная строка — пустая строка', () => {
  assert.equal(formatFull(null), '');
  assert.equal(formatFull('не дата'), '');
});

test('isOverdue: срок в прошлом, status todo — true', () => {
  const now = new Date(2026, 9, 12, 15, 30);
  assert.equal(isOverdue({ dueAt: new Date(2026, 9, 12, 10, 0).toISOString(), status: 'todo' }, now), true);
});

test('isOverdue: status done и canceled — false', () => {
  const now = new Date(2026, 9, 12, 15, 30);
  const past = new Date(2026, 9, 12, 10, 0).toISOString();
  assert.equal(isOverdue({ dueAt: past, status: 'done' }, now), false);
  assert.equal(isOverdue({ dueAt: past, status: 'canceled' }, now), false);
});

test('isOverdue: срок в будущем — false', () => {
  const now = new Date(2026, 9, 12, 15, 30);
  assert.equal(isOverdue({ dueAt: new Date(2027, 0, 1, 9, 0).toISOString(), status: 'todo' }, now), false);
});

test('isOverdue: dueAt null и отсутствие поля dueAt — false', () => {
  const now = new Date(2026, 9, 12, 15, 30);
  assert.equal(isOverdue({ dueAt: null, status: 'todo' }, now), false);
  assert.equal(isOverdue({ status: 'todo' }, now), false);
});

test('isOverdue: неразбранная строка dueAt — false', () => {
  const now = new Date(2026, 9, 12, 15, 30);
  assert.equal(isOverdue({ dueAt: 'не дата', status: 'todo' }, now), false);
});

test('isOverdue: граница — dueAt равно now → false (строгий < в коде)', () => {
  const now = new Date(2026, 9, 12, 15, 30);
  assert.equal(isOverdue({ dueAt: now.toISOString(), status: 'todo' }, now), false);
});
