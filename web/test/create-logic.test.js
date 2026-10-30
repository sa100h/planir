//! Чистая логика формы задачи (web/src/screens/create/logic.js).
//!
//! Проверка полей и разбор отказа сервера раньше жили внутри конструктора
//! `createCreateScreen` и проверялись только руками (карта t_5c4354b1).

import { test } from 'node:test';
import assert from 'node:assert/strict';

import { applyServerFields, checkForm, initialState } from '../src/screens/create/logic.js';
import { DEFAULT_PRIORITY } from '../src/screens/create/rules.js';

/** Фиксированное «сейчас» для проверки сроков. */
const NOW = () => new Date('2026-10-30T12:00:00Z');

/** Заполнить состояние формы поверх начального. */
function form(overrides = {}) {
  return { ...initialState(), ...overrides };
}

test('initialState: пустая форма с приоритетом по умолчанию', () => {
  const state = initialState();
  assert.equal(state.title, '');
  assert.equal(state.priority, DEFAULT_PRIORITY);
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
    form({ title: 'Позвонить маме', priority: 2, tags: 'дом, семья' }),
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
