//! Чистые функции статусов и приоритетов (web/src/components/statuses.js).
//!
//! Модуль не трогает DOM на верхнем уровне — только константы и чистые функции.
//! Таблица переходов — зеркало домена (см. комментарии в самом модуле), поэтому
//! испытания ловят границы переходов, а не строки подписей.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import { STATUS_ORDER, STATUS_LABELS, canMoveTo, statusChoices, PRIORITY_LABELS, priorityLabel } from '../src/components/statuses.js';

test('STATUS_ORDER и STATUS_LABELS согласованы: у каждого статуса есть подпись', () => {
  assert.deepEqual(STATUS_ORDER, ['backlog', 'todo', 'doing', 'done', 'canceled']);
  for (const status of STATUS_ORDER) {
    assert.equal(typeof STATUS_LABELS[status], 'string');
  }
});

test('canMoveTo: тот же статус — всегда разрешено', () => {
  for (const status of STATUS_ORDER) {
    assert.equal(canMoveTo(status, status), true);
  }
});

test('canMoveTo: отмена из backlog/todo/doing разрешена', () => {
  assert.equal(canMoveTo('backlog', 'canceled'), true);
  assert.equal(canMoveTo('todo', 'canceled'), true);
  assert.equal(canMoveTo('doing', 'canceled'), true);
});

test('canMoveTo: из done отменить нельзя, но можно вернуться в todo', () => {
  assert.equal(canMoveTo('done', 'canceled'), false);
  assert.equal(canMoveTo('done', 'todo'), true);
});

test('canMoveTo: из canceled можно вернуться только в backlog', () => {
  assert.equal(canMoveTo('canceled', 'backlog'), true);
  assert.equal(canMoveTo('canceled', 'todo'), false);
  assert.equal(canMoveTo('canceled', 'doing'), false);
});

test('canMoveTo: неизвестный статус в любом направлении — запрещено', () => {
  assert.equal(canMoveTo('ghost', 'todo'), false);
  assert.equal(canMoveTo('todo', 'ghost'), false);
});

test('canMoveTo: вперёд по цепочке разрешено, назад — нет', () => {
  assert.equal(canMoveTo('backlog', 'doing'), true);
  assert.equal(canMoveTo('doing', 'backlog'), false);
  assert.equal(canMoveTo('todo', 'done'), true);
});

test('statusChoices: исключает текущий статус и только разрешённые переходы', () => {
  const choices = statusChoices('todo');
  const statuses = choices.map((c) => c.status);
  assert.ok(!statuses.includes('todo'), 'текущий статус исключён');
  assert.equal(choices.every((c) => canMoveTo('todo', c.status)), true);
  assert.ok(statuses.includes('doing'));
  assert.ok(statuses.includes('done'));
  assert.ok(statuses.includes('canceled'));
  assert.ok(!statuses.includes('backlog'), 'назад в backlog нельзя');
});

test('statusChoices: из доступны только доступные переходы', () => {
  assert.deepEqual(statusChoices('canceled').map((c) => c.status), ['backlog']);
  assert.deepEqual(statusChoices('done').map((c) => c.status), ['todo']);
});

test('statusChoices: у каждого выбора подписанная метка', () => {
  const choices = statusChoices('backlog');
  assert.ok(choices.length > 0);
  for (const choice of choices) {
    assert.equal(choice.label, STATUS_LABELS[choice.status]);
  }
});

test('priorityLabel: известные приоритеты по подписи, неизвестные — как есть', () => {
  assert.equal(priorityLabel(0), PRIORITY_LABELS[0]);
  assert.equal(priorityLabel(3), PRIORITY_LABELS[3]);
  assert.equal(priorityLabel(7), 'приоритет 7');
});

// Находка 5 ревью t_af17e8b3: эти две пробы держат подписи литералами.
// Раньше ожидания брались из тех же таблиц модуля, поэтому порча содержимого
// (`STATUS_LABELS.doing = 'мусор'`) не ломала прогон — проба молчала.
test('STATUS_LABELS: подписи закреплены литералами', () => {
  assert.deepEqual(STATUS_LABELS, {
    backlog: 'Беклог',
    todo: 'К выполнению',
    doing: 'В работе',
    done: 'Выполнено',
    canceled: 'Отменено',
  });
});

test('PRIORITY_LABELS: подписи закреплены литералами', () => {
  assert.deepEqual(PRIORITY_LABELS, {
    0: 'срочный',
    1: 'обычный',
    2: 'ниже обычного',
    3: 'низкий',
  });
});
