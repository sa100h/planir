//! Чистые правила формы создания задачи (web/src/screens/create/rules.js).
//!
//! Зеркало домена (см. комментарии в модуле): те же пределы, что проверяет
//! сервер. Функции чистые, DOM не трогаются — проверяем границы и поведение.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  TITLE_MIN_LEN,
  TITLE_MAX_LEN,
  DESCRIPTION_MAX_LEN,
  TAGS_MAX_COUNT,
  TAG_MAX_LEN,
  PRIORITY_MIN,
  PRIORITY_MAX,
  DEFAULT_PRIORITY,
  parseTags,
  validateForm,
  composeDueAt,
} from '../src/screens/create/rules.js';

const NOW = new Date(2026, 9, 12, 12, 0);

test('константы согласованы с комментариями в модуле', () => {
  assert.equal(TITLE_MIN_LEN, 3);
  assert.equal(TITLE_MAX_LEN, 512);
  assert.equal(DESCRIPTION_MAX_LEN, 10000);
  assert.equal(TAGS_MAX_COUNT, 20);
  assert.equal(TAG_MAX_LEN, 50);
  assert.equal(PRIORITY_MIN, 0);
  assert.equal(PRIORITY_MAX, 3);
  assert.equal(DEFAULT_PRIORITY, 1);
});

test('parseTags: разделяет по запятой и пробелу, убирает дубли и пустые', () => {
  assert.deepEqual(parseTags('работа, дом  работа'), ['работа', 'дом']);
  assert.deepEqual(parseTags('  '), []);
  assert.deepEqual(parseTags(''), []);
  assert.deepEqual(parseTags('a,,b  c'), ['a', 'b', 'c']);
});

test('parseTags: нечувствителен к null/undefined', () => {
  assert.deepEqual(parseTags(null), []);
  assert.deepEqual(parseTags(undefined), []);
});

test('validateForm: валидная форма собирает payload без пустых полей', () => {
  const result = validateForm({ title: 'Купить молоко', priority: 1 }, NOW);
  assert.equal(result.valid, true);
  assert.deepEqual(result.errors, {});
  assert.equal(result.payload.title, 'Купить молоко');
  assert.equal(result.payload.priority, 1);
  assert.ok(!('description' in result.payload), 'пустое описание не в payload');
  assert.ok(!('dueAt' in result.payload), 'без срока — no dueAt');
  assert.ok(!('tags' in result.payload), 'пустые теги — no tags');
});

test('validateForm: короткое и слишком длинное заголовок — ошибка', () => {
  const short = validateForm({ title: 'аб' }, NOW);
  assert.equal(short.valid, false);
  assert.ok('title' in short.errors);

  const long = validateForm({ title: 'x'.repeat(513) }, NOW);
  assert.equal(long.valid, false);
  assert.ok('title' in long.errors);
});

test('validateForm: границы длины заголовка проходят', () => {
  assert.equal(validateForm({ title: 'абв' }, NOW).valid, true);
  assert.equal(validateForm({ title: 'x'.repeat(512) }, NOW).valid, true);
});

test('validateForm: описание длиннее лимита — ошибка', () => {
  const result = validateForm({ title: 'Задача', description: 'y'.repeat(10001) }, NOW);
  assert.equal(result.valid, false);
  assert.ok('description' in result.errors);
});

test('validateForm: приоритет за пределами диапазона и не-целое — ошибка', () => {
  assert.equal(validateForm({ title: 'Задача', priority: -1 }, NOW).valid, false);
  assert.equal(validateForm({ title: 'Задача', priority: 4 }, NOW).valid, false);
  assert.equal(validateForm({ title: 'Задача', priority: 1.5 }, NOW).valid, false);
});

test('validateForm: приоритет по умолчанию 1, если не задан', () => {
  const result = validateForm({ title: 'Задача' }, NOW);
  assert.equal(result.payload.priority, DEFAULT_PRIORITY);
});

test('validateForm: слишком много тегов и длинный тег — ошибка', () => {
  const tooMany = { title: 'Задача', tags: ['aaaaaaaaaa'].concat(Array(20).fill('b')) };
  const r1 = validateForm(tooMany, NOW);
  assert.equal(r1.valid, false);
  assert.ok('tags' in r1.errors);

  const tooLong = { title: 'Задача', tags: ['a'.repeat(51)] };
  const r2 = validateForm(tooLong, NOW);
  assert.equal(r2.valid, false);
  assert.ok('tags' in r2.errors);
});

test('validateForm: срок раньше 24 ч и дальше 3650 суток — ошибка', () => {
  const tooPast = new Date(NOW.getTime() - 25 * 3_600_000);
  const r1 = validateForm({ title: 'Задача', dueAt: tooPast.toISOString() }, NOW);
  assert.equal(r1.valid, false);
  assert.ok('dueAt' in r1.errors);

  const tooFuture = new Date(NOW.getTime() + 3651 * 86_400_000);
  const r2 = validateForm({ title: 'Задача', dueAt: tooFuture.toISOString() }, NOW);
  assert.equal(r2.valid, false);
  assert.ok('dueAt' in r2.errors);
});

test('validateForm: срок в допустимом окно уходит ISO в payload', () => {
  const due = new Date(2026, 9, 13, 9, 0);
  const result = validateForm({ title: 'Задача', dueAt: due.toISOString() }, NOW);
  assert.equal(result.valid, true);
  assert.equal(result.payload.dueAt, due.toISOString());
});

test('validateForm: срок в прошлом менее 24 ч разрешён', () => {
  const slightlyPast = new Date(NOW.getTime() - 2 * 3_600_000);
  assert.equal(validateForm({ title: 'Задача', dueAt: slightlyPast.toISOString() }, NOW).valid, true);
});

test('validateForm: неразобранная дата — ошибка', () => {
  const result = validateForm({ title: 'Задача', dueAt: 'не дата' }, NOW);
  assert.equal(result.valid, false);
  assert.ok('dueAt' in result.errors);
});

test('composeDueAt: дата и время собирают Date', () => {
  const d = composeDueAt('2026-10-12', '14:30');
  assert.equal(d instanceof Date, true);
  assert.equal(d.getFullYear(), 2026);
  assert.equal(d.getHours(), 14);
  assert.equal(d.getMinutes(), 30);
});

test('composeDueAt: без времени — 00:00, без даты — null', () => {
  const noTime = composeDueAt('2026-10-12', '');
  assert.equal(noTime.getHours(), 0);
  assert.equal(noTime.getMinutes(), 0);
  assert.equal(composeDueAt('', '10:00'), null);
});

test('composeDueAt: невалидная дата — null', () => {
  assert.equal(composeDueAt('abc', '10:00'), null);
  assert.equal(composeDueAt('2026-10', '10:00'), null);
});
