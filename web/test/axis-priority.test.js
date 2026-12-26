//! «Оси = приоритет»: priorityFromAxes/axesFromPriority и taskPriority/taskPriorityTitle.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  priorityFromAxes,
  axesFromPriority,
  validatePriorities,
} from '../src/lib/user-priorities.js';
import { taskPriority, taskPriorityTitle, matrixQuadrants } from '../src/screens/backlog/logic.js';

test('priorityFromAxes: все 4 комбинации', () => {
  assert.equal(priorityFromAxes({ a: true, b: true }), 0);
  assert.equal(priorityFromAxes({ a: false, b: true }), 1);
  assert.equal(priorityFromAxes({ a: true, b: false }), 2);
  assert.equal(priorityFromAxes({ a: false, b: false }), 3);
});

test('priorityFromAxes: ключи 0/1 и невалидные значения', () => {
  assert.equal(priorityFromAxes({ 0: true, 1: true }), 0);
  assert.equal(priorityFromAxes({ 0: false, 1: true }), 1);
  assert.equal(priorityFromAxes({ 0: true, 1: false }), 2);
  assert.equal(priorityFromAxes({ 0: false, 1: false }), 3);
  assert.equal(priorityFromAxes(null), null);
  assert.equal(priorityFromAxes({ a: true }), null);
  assert.equal(priorityFromAxes({ a: 'yes', b: true }), null);
});

test('axesFromPriority: все 4 значения, неизвестное → null', () => {
  assert.deepEqual(axesFromPriority(0), { a: true, b: true });
  assert.deepEqual(axesFromPriority(1), { a: false, b: true });
  assert.deepEqual(axesFromPriority(2), { a: true, b: false });
  assert.deepEqual(axesFromPriority(3), { a: false, b: false });
  assert.equal(axesFromPriority(-1), null);
  assert.equal(axesFromPriority(4), null);
  assert.equal(axesFromPriority('x'), null);
});

test('priorityFromAxes/axesFromPriority: roundtrip', () => {
  for (let p = 0; p <= 3; p += 1) {
    assert.equal(priorityFromAxes(axesFromPriority(p)), p);
  }
});

test('validatePriorities сохраняет id категории', () => {
  const result = validatePriorities([
    { id: 'cat-0', name: 'срочно', negativeName: 'не срочно' },
    { id: 'cat-1', name: 'важно', negativeName: 'не важно' },
  ]);
  assert.equal(result.ok, true);
  assert.equal(result.priorities[0].id, 'cat-0');
  assert.equal(result.priorities[1].id, 'cat-1');
});

const PRIORITIES = [
  { id: 'cat-0', position: 0, name: 'срочно', negativeName: 'не срочно', isActive: true },
  { id: 'cat-1', position: 1, name: 'важно', negativeName: 'не важно', isActive: true },
];

test('taskPriority: оси приоритетнее legacy priority', () => {
  const task = {
    priority: 3,
    priorities: [
      { categoryId: 'cat-0', isSet: true },
      { categoryId: 'cat-1', isSet: true },
    ],
  };
  assert.equal(taskPriority(task, PRIORITIES), 0);
});

test('taskPriority: все 4 комбинации осей', () => {
  const cases = [
    [{ categoryId: 'cat-0', isSet: true }, { categoryId: 'cat-1', isSet: true }],
    [{ categoryId: 'cat-0', isSet: false }, { categoryId: 'cat-1', isSet: true }],
    [{ categoryId: 'cat-0', isSet: true }, { categoryId: 'cat-1', isSet: false }],
    [{ categoryId: 'cat-0', isSet: false }, { categoryId: 'cat-1', isSet: false }],
  ];
  const expected = [0, 1, 2, 3];
  for (let i = 0; i < cases.length; i += 1) {
    assert.equal(taskPriority({ priority: 3, priorities: cases[i] }, PRIORITIES), expected[i]);
  }
});

test('taskPriority: фолбэк на legacy priority, когда осей нет', () => {
  assert.equal(taskPriority({ priority: 2 }, PRIORITIES), 2);
  assert.equal(taskPriority({ priority: 7 }, PRIORITIES), null);
});

test('taskPriorityTitle: заголовок квадранта из matrixQuadrants', () => {
  const task = {
    priority: 3,
    priorities: [
      { categoryId: 'cat-0', isSet: true },
      { categoryId: 'cat-1', isSet: true },
    ],
  };
  const quadrants = matrixQuadrants(PRIORITIES);
  assert.equal(taskPriorityTitle(task, PRIORITIES), quadrants[0].title);
});

test('taskPriorityTitle: пользовательские категории (не дефолт)', () => {
  const custom = [
    { id: 'c0', position: 0, name: 'экстренно', negativeName: 'не экстренно', isActive: true },
    { id: 'c1', position: 1, name: 'фундаментально', negativeName: 'не фундамент', isActive: true },
  ];
  const task = {
    priority: 3,
    priorities: [
      { categoryId: 'c0', isSet: false },
      { categoryId: 'c1', isSet: true },
    ],
  };
  assert.equal(taskPriorityTitle(task, custom), 'фундаментально, не экстренно');
});

test('taskPriorityTitle: фолбэк priorityLabel при отсутствии валидных осей и legacy', () => {
  assert.equal(taskPriorityTitle({ priority: 7 }), 'приоритет 7');
});
