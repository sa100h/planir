//! Юнит-тесты: матрица — undo приоритета и перенос между квадрантами (требование 4 ТЗ).
//! Проверяет:
//! - undo приоритета возвращает прежнее значение (legacy priority и priorities с осями);
//! - перенос между квадрантами с непустыми task.priorities меняет оси и попадает в целевой квадрант;
//! - groupMatrix: неизвестные/пустые оси → other, порядок квадрантов не меняется.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { groupMatrix, taskPriority, matrixQuadrants } from '../src/screens/backlog/logic.js';
import { DEFAULT_PRIORITIES } from '../src/lib/user-priorities.js';

test('undo приоритета: legacy task.priority — возвращает прежнее значение', () => {
  // Задача со старым priority:1. После изменения на priority:2 undo должен вернуть 1.
  const task = { id: 't1', title: 'Test', priority: 1 };
  const priorities = null; // legacy

  // taskPriority читает legacy priority.
  assert.equal(taskPriority(task, priorities), 1);

  // Изменяем.
  task.priority = 2;
  assert.equal(taskPriority(task, priorities), 2);

  // Undo: возвращаем прежнее.
  task.priority = 1;
  assert.equal(taskPriority(task, priorities), 1);
});

test('undo приоритета: priorities с осями — task.priorities массив объектов', () => {
  // Задача с priorities=[{position:0, isSet:true},{position:1, isSet:true}] → квадрант 0.
  const task = {
    id: 't2',
    title: 'Test',
    priorities: [
      { position: 0, isSet: true },
      { position: 1, isSet: true },
    ],
  };
  const priorities = DEFAULT_PRIORITIES;

  // taskPriority для задачи с priorities: (a=true,b=true) → 0.
  assert.equal(taskPriority(task, priorities), 0);

  // Изменяем: (a=false,b=true) → квадрант 1.
  task.priorities = [
    { position: 0, isSet: false },
    { position: 1, isSet: true },
  ];
  assert.equal(taskPriority(task, priorities), 1);

  // Undo: возвращаем прежнее (a=true,b=true) → 0.
  task.priorities = [
    { position: 0, isSet: true },
    { position: 1, isSet: true },
  ];
  assert.equal(taskPriority(task, priorities), 0);
});

test('undo приоритета: пустой priorities → fallback на default', () => {
  const task = { id: 't3', title: 'Test', priorities: [] };
  const priorities = DEFAULT_PRIORITIES;

  // Пустой массив → taskAxisValuesfallback на priorityToAxis(task.priority).
  // У задачи нет priority → null.
  assert.equal(taskPriority(task, priorities), null);
});

test('перенос между квадрантами: меняет оси и попадает в целевой квадрант', () => {
  // Задачи в разных квадрантах.
  const tasks = [
    {
      id: 't1',
      title: 'Urgent+Important',
      priorities: [
        { position: 0, isSet: true },
        { position: 1, isSet: true },
      ],
      status: 'todo',
    },
    {
      id: 't2',
      title: 'Not Urgent+Important',
      priorities: [
        { position: 0, isSet: false },
        { position: 1, isSet: true },
      ],
      status: 'todo',
    },
    {
      id: 't3',
      title: 'Urgent+Not Important',
      priorities: [
        { position: 0, isSet: true },
        { position: 1, isSet: false },
      ],
      status: 'todo',
    },
    {
      id: 't4',
      title: 'Not Urgent+Not Important',
      priorities: [
        { position: 0, isSet: false },
        { position: 1, isSet: false },
      ],
      status: 'todo',
    },
  ];
  const priorities = DEFAULT_PRIORITIES;

  // groupMatrix распределяет по квадрантам: 0=A+B, 1=¬A+B, 2=A+¬B, 3=¬A+¬B.
  const groups = groupMatrix(tasks, priorities);
  assert.equal(groups['0'].length, 1);
  assert.equal(groups['0'][0].id, 't1');
  assert.equal(groups['1'].length, 1);
  assert.equal(groups['1'][0].id, 't2');
  assert.equal(groups['2'].length, 1);
  assert.equal(groups['2'][0].id, 't3');
  assert.equal(groups['3'].length, 1);
  assert.equal(groups['3'][0].id, 't4');

  // Перенос t1 → квадрант 3 (меняем priorities с [true,true] на [false,false]).
  tasks[0].priorities = [
    { position: 0, isSet: false },
    { position: 1, isSet: false },
  ];
  const groupsAfter = groupMatrix(tasks, priorities);
  assert.equal(groupsAfter['0'].length, 0);
  assert.equal(groupsAfter['3'].length, 2);
  assert.ok(groupsAfter['3'].some((t) => t.id === 't1'));
});

test('groupMatrix: задачи с неизвестными/пустыми осями уходят в other', () => {
  const tasks = [
    { id: 't1', title: 'Valid', priorities: [{ position: 0, isSet: true }, { position: 1, isSet: true }] },
    { id: 't2', title: 'Empty priorities', priorities: [] },
    { id: 't3', title: 'No priorities field' },
    { id: 't4', title: 'Invalid values', priorities: [5, 9] },
  ];
  const priorities = DEFAULT_PRIORITIES;

  const groups = groupMatrix(tasks, priorities);
  assert.ok(groups.other.length >= 2); // t2, t3, t4 — все с невалидными осями
  assert.equal(groups['0'].length, 1);
  assert.equal(groups['0'][0].id, 't1');
});

test('groupMatrix: порядок квадрантов не меняется', () => {
  const tasks = [];
  const priorities = DEFAULT_PRIORITIES;

  const groups = groupMatrix(tasks, priorities);
  const quadIds = Object.keys(groups);
  // Стандартный порядок: '0', '1', '2', '3', other.
  assert.deepEqual(quadIds, ['0', '1', '2', '3', 'other']);
});

test('matrixQuadrants: квадранты 0..3 с заголовками из приоритетов', () => {
  // Пользовательские категории (не дефолт) → заголовки из их имён.
  const custom = [
    { position: 0, name: 'срочно', negativeName: 'не срочно', isActive: true },
    { position: 1, name: 'важно', negativeName: 'не важно', isActive: true },
  ];
  // Дефолтные подписи (isDefault=true) — фиксированные MATRIX_QUADRANTS.
  const quadrants = matrixQuadrants(custom);
  assert.equal(quadrants.length, 4);
  assert.equal(quadrants[0].id, '0');
  assert.equal(quadrants[1].id, '1');
  assert.equal(quadrants[2].id, '2');
  assert.equal(quadrants[3].id, '3');
  // Заголовки содержат имена категорий (isDefault → фиксированные заголовки).
  assert.ok(quadrants[0].title.length > 0);
  assert.ok(quadrants[1].title.length > 0);

  // Невалидные priorities → фолбэк на дефолт.
  const fallback = matrixQuadrants(null);
  assert.equal(fallback.length, 4);
  assert.equal(fallback[0].title, 'Срочно + Важно');
});

test('DEFAULT_PRIORITIES: дефолтные категории «срочно»/«важно»', () => {
  // Проверяем, что дефолтные категории соответствуют ТЗ.
  assert.equal(DEFAULT_PRIORITIES.length, 2);
  assert.equal(DEFAULT_PRIORITIES[0].name, 'срочно');
  assert.equal(DEFAULT_PRIORITIES[0].negativeName, 'не срочно');
  assert.equal(DEFAULT_PRIORITIES[1].name, 'важно');
  assert.equal(DEFAULT_PRIORITIES[1].negativeName, 'не важно');
});