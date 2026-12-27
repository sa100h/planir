//! Чистая логика формы задачи (web/src/screens/create/logic.js).
//!
//! Проверка полей и разбор отказа сервера раньше жили внутри конструктора
//! `createCreateScreen` и проверялись только руками (карта t_5c4354b1).

import { test } from 'node:test';
import assert from 'node:assert/strict';

import { applyServerFields, checkForm, initialState } from '../src/screens/create/logic.js';
import { priorityFromAxes } from '../src/lib/user-priorities.js';

/** Фиксированное «сейчас» для проверки сроков. */
const NOW = () => new Date('2026-10-30T12:00:00Z');

/** Заполнить состояние формы поверх начального. */
function form(overrides = {}) {
  return { ...initialState(), ...overrides };
}

test('initialState: пустая форма с приоритетом по умолчанию', () => {
  const state = initialState();
  assert.equal(state.title, '');
  // Дефолт: вторая ось включена («важно»), первая выключена — приоритет 1.
  assert.deepEqual(state.axis, { 0: false, 1: true });
  assert.equal(priorityFromAxes({ a: false, b: true }), 1);
  assert.deepEqual(state.errors, {});
  assert.equal(state.created, null);
});

test('checkForm: пустой заголовок — форма не проходит, причина у поля', () => {
  const checked = checkForm(form(), NOW);
  assert.equal(checked.valid, false);
  assert.ok(checked.errors.title);
  assert.equal(checked.payload, null);
});

test('checkForm: корректная форма даёт payload для POST /tasks', () => {
  const checked = checkForm(
    form({ title: 'Позвонить маме', axis: { 0: true, 1: false }, tags: 'дом, семья' }),
    NOW,
  );
  assert.equal(checked.valid, true);
  assert.deepEqual(checked.errors, {});
  assert.equal(checked.payload.title, 'Позвонить маме');
  assert.equal(checked.payload.priority, 2);
  assert.deepEqual(checked.payload.tags, ['дом', 'семья']);
});

test('checkForm: дата и время складываются в срок', () => {
  const checked = checkForm(form({ title: 'Задача', dueDate: '2026-11-01', dueTime: '10:00' }), NOW);
  assert.equal(checked.valid, true);
  assert.ok(checked.payload.dueAt);
  assert.match(String(checked.payload.dueAt), /^2026-11-01/);
});

test('applyServerFields: серверные имена переводятся в поля формы', () => {
  const applied = applyServerFields({ due_at: 'срок в прошлом', remind_at: 'нельзя' });
  assert.equal(applied.errors.dueAt, 'срок в прошлом');
  assert.equal(applied.errors.remindAt, 'нельзя');
  assert.equal(applied.serverError, null);
});

test('applyServerFields: неизвестное поле остаётся как есть, чтобы не потеряться', () => {
  const applied = applyServerFields({ title: 'слишком коротко' });
  assert.equal(applied.errors.title, 'слишком коротко');
});

test('applyServerFields: пустая карта даёт общий блок, а не тихий отказ', () => {
  const applied = applyServerFields({});
  assert.deepEqual(applied.errors, {});
  assert.ok(applied.serverError);
  assert.equal(applied.serverError.status, 422);
});

test('applyServerFields: причины приводятся к строкам', () => {
  const applied = applyServerFields({ priority: 42 });
  assert.equal(applied.errors.priority, '42');
});

test('checkForm: оси из справочника уходят в priorities (производный priority)', () => {
  const categories = [
    { id: 'cat-a', name: 'срочно', position: 0 },
    { id: 'cat-b', name: 'важно', position: 1 },
  ];
  const checked = checkForm(
    form({
      title: 'Позвонить маме',
      axis: { 0: true, 1: true },
      priorities: categories,
    }),
    NOW,
  );
  assert.equal(checked.valid, true);
  assert.equal(checked.payload.priority, 0);
  assert.deepEqual(checked.payload.priorities, [
    { categoryId: 'cat-a', isSet: true },
    { categoryId: 'cat-b', isSet: true },
  ]);
});

test('checkForm: без id в справочнике priorities не уходит в payload', () => {
  const checked = checkForm(
    form({ title: 'Позвонить маме', axis: { 0: true, 1: true }, priorities: [{ position: 0, name: 'срочно' }, { position: 1, name: 'важно' }] }),
    NOW,
  );
  assert.equal(checked.valid, true);
  assert.equal('priorities' in checked.payload, false);
  assert.equal(checked.payload.priority, 0);
});

test('checkForm: старт без срока проходит и уходит в payload', () => {
  const checked = checkForm(
    form({ title: 'Задача с началом', startDate: '2026-11-01', axis: { 0: true, 1: false } }),
    NOW,
  );
  assert.equal(checked.valid, true);
  assert.ok(checked.payload.startAt);
  assert.match(String(checked.payload.startAt), /^2026-11-01/);
});

test('checkForm: старт в пределах двойного срока проходит', () => {
  const checked = checkForm(
    form({ title: 'Задача', dueDate: '2026-11-05', dueTime: '', startDate: '2026-11-01' }),
    NOW,
  );
  assert.equal(checked.valid, true);
  assert.ok(checked.payload.startAt);
  assert.ok(checked.payload.dueAt);
});

test('checkForm: старт позже срока — ошибка на поле даты начала', () => {
  const checked = checkForm(
    form({ title: 'Задача', dueDate: '2026-11-01', startDate: '2026-11-05' }),
    NOW,
  );
  assert.equal(checked.valid, false);
  assert.ok(checked.errors.startAt);
  assert.equal(checked.payload, null);
});

test('checkForm: заведомо битая дата начала — ошибка на поле', () => {
  const checked = checkForm(form({ title: 'Задача', startDate: 'не-дата' }), NOW);
  assert.equal(checked.valid, false);
  assert.ok(checked.errors.startAt);
});

test('checkForm: пустой старт не попадает в payload', () => {
  const checked = checkForm(form({ title: 'Задача', startDate: '' }), NOW);
  assert.equal(checked.valid, true);
  assert.equal('startAt' in checked.payload, false);
});

test('applyServerFields: ключи start_at переводятся в поле startAt', () => {
  const applied = applyServerFields({ start_at: 'нельзя позже срока' });
  assert.equal(applied.errors.startAt, 'нельзя позже срока');
  assert.equal(applied.serverError, null);
});
