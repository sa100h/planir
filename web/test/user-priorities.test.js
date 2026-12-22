//! «Свои приоритеты»: валидация, хранение и заголовки квадрантов матрицы.
//!
//! Запускается встроенным раннером Node (`node --test`) без DOM: проверяемая
//! логика чистая, хранилище передаётся явно.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  DEFAULT_PRIORITIES,
  MAX_NAME_LEN,
  STORAGE_KEY,
  loadUserPriorities,
  saveUserPriorities,
  resetUserPriorities,
  validatePriorities,
} from '../src/lib/user-priorities.js';
import { MATRIX_QUADRANTS, matrixQuadrants } from '../src/screens/backlog/logic.js';

function memoryStorage() {
  const map = new Map();
  return {
    getItem: (k) => (map.has(k) ? map.get(k) : null),
    setItem: (k, v) => { map.set(k, String(v)); },
    removeItem: (k) => { map.delete(k); },
    _map: map,
  };
}

test('validatePriorities принимает дефолтные категории', () => {
  const result = validatePriorities(DEFAULT_PRIORITIES);
  assert.equal(result.ok, true);
  assert.deepEqual(result.priorities, DEFAULT_PRIORITIES);
});

test('validatePriorities отвергает пустые названия', () => {
  for (const raw of [
    [{ name: '', negativeName: 'x' }, { name: 'y', negativeName: 'z' }],
    [{ name: 'x', negativeName: '' }, { name: 'y', negativeName: 'z' }],
    [{ name: 'x', negativeName: 'y' }, { name: '', negativeName: 'z' }],
    [{ name: 'x', negativeName: 'y' }, { name: 'y', negativeName: '' }],
  ]) {
    const result = validatePriorities(raw);
    assert.equal(result.ok, false, JSON.stringify(raw));
    assert.ok(Object.keys(result.errors).length > 0);
  }
});

test('validatePriorities отвергает слишком длинные значения', () => {
  const long = 'x'.repeat(MAX_NAME_LEN + 1);
  const result = validatePriorities([
    { name: long, negativeName: 'y' },
    { name: 'z', negativeName: 'w' },
  ]);
  assert.equal(result.ok, false);
  assert.match(result.errors['0.name'], /не длиннее/);

  const result2 = validatePriorities([
    { name: 'x', negativeName: 'y' },
    { name: 'z', negativeName: long },
  ]);
  assert.equal(result2.ok, false);
  assert.match(result2.errors['1.negativeName'], /не длиннее/);
});

test('validatePriorities отвергает дубликаты между полями (регистронезависимо)', () => {
  const result = validatePriorities([
    { name: 'Срочно', negativeName: 'Не срочно' },
    { name: 'важно', negativeName: 'НЕ СРОЧНО' },
  ]);
  assert.equal(result.ok, false);
  assert.match(result.errors['1.negativeName'], /уже использовано/);

  const result2 = validatePriorities([
    { name: 'срочно', negativeName: 'срочно' },
    { name: 'важно', negativeName: 'не важно' },
  ]);
  assert.equal(result2.ok, false);
});

test('loadUserPriorities возвращает дефолты при отсутствии хранилища', () => {
  assert.deepEqual(loadUserPriorities(null), DEFAULT_PRIORITIES);
});

test('loadUserPriorities возвращает дефолты при битом JSON', () => {
  const storage = memoryStorage();
  storage.setItem(STORAGE_KEY, '{not json');
  assert.deepEqual(loadUserPriorities(storage), DEFAULT_PRIORITIES);
});

test('loadUserPriorities возвращает дефолты при невалидных значениях', () => {
  const storage = memoryStorage();
  storage.setItem(STORAGE_KEY, JSON.stringify([{ name: '', negativeName: '' }, { name: '', negativeName: '' }]));
  assert.deepEqual(loadUserPriorities(storage), DEFAULT_PRIORITIES);
});

test('saveUserPriorities пишет категории и возвращает их', () => {
  const storage = memoryStorage();
  const input = [
    { name: 'дорого', negativeName: 'не дорого' },
    { name: 'рискованно', negativeName: 'не рискованно' },
  ];
  const result = saveUserPriorities(storage, input);
  assert.equal(result.ok, true);
  assert.deepEqual(result.priorities, [
    { position: 0, name: 'дорого', negativeName: 'не дорого', isActive: true },
    { position: 1, name: 'рискованно', negativeName: 'не рискованно', isActive: true },
  ]);
  assert.deepEqual(JSON.parse(storage.getItem(STORAGE_KEY)), result.priorities);
});

test('saveUserPriorities отвергает невалидные значения и не пишет', () => {
  const storage = memoryStorage();
  const result = saveUserPriorities(storage, [
    { name: '', negativeName: '' },
    { name: 'x', negativeName: 'y' },
  ]);
  assert.equal(result.ok, false);
  assert.ok(result.errors['0.name']);
  assert.equal(storage.getItem(STORAGE_KEY), null);
});

test('saveUserPriorities сообщает об отсутствии хранилища', () => {
  const result = saveUserPriorities(null, DEFAULT_PRIORITIES);
  assert.equal(result.ok, false);
  assert.match(result.message, /Хранилище недоступно/);
});

test('resetUserPriorities записывает дефолты', () => {
  const storage = memoryStorage();
  saveUserPriorities(storage, [
    { name: 'дорого', negativeName: 'не дорого' },
    { name: 'рискованно', negativeName: 'не рискованно' },
  ]);
  const result = resetUserPriorities(storage);
  assert.equal(result.ok, true);
  assert.deepEqual(JSON.parse(storage.getItem(STORAGE_KEY)), DEFAULT_PRIORITIES);
});

test('loadUserPriorities возвращает сохранённые категории', () => {
  const storage = memoryStorage();
  const input = [
    { name: 'дорого', negativeName: 'не дорого' },
    { name: 'рискованно', negativeName: 'не рискованно' },
  ];
  saveUserPriorities(storage, input);
  const loaded = loadUserPriorities(storage);
  assert.equal(loaded[0].name, 'дорого');
  assert.equal(loaded[1].negativeName, 'не рискованно');
});

test('matrixQuadrants возвращает эталонные подписи по умолчанию', () => {
  assert.equal(matrixQuadrants(null), MATRIX_QUADRANTS);
  assert.equal(matrixQuadrants(DEFAULT_PRIORITIES), MATRIX_QUADRANTS);
});

test('matrixQuadrants строит заголовки из пользовательских категорий', () => {
  const custom = [
    { position: 0, name: 'дорого', negativeName: 'не дорого', isActive: true },
    { position: 1, name: 'рискованно', negativeName: 'не рискованно', isActive: true },
  ];
  const quads = matrixQuadrants(custom);
  assert.equal(quads.length, 4);
  assert.equal(quads[0].title, 'дорого + рискованно');
  assert.equal(quads[1].title, 'рискованно, не дорого');
  assert.equal(quads[2].title, 'дорого, не рискованно');
  assert.equal(quads[3].title, 'не дорого + не рискованно');
  assert.deepEqual(quads.map((q) => q.id), ['0', '1', '2', '3']);
});
