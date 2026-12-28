//! Юнит-тесты обнаружения свайпа вниз для pull-to-refresh (t_6e79df6b).

import { test } from 'node:test';
import assert from 'node:assert/strict';

import { isSwipeDown, swipeProgress, REFRESH_THRESHOLD } from '../src/components/swipe-refresh-detect.js';

// --- isSwipeDown --------------------------------------------------------------

test('isSwipeDown: свайп вниз ≥ порога на самом верху → true', () => {
  assert.equal(isSwipeDown(REFRESH_THRESHOLD, 0), true);
  assert.equal(isSwipeDown(100, 0), true);
  assert.equal(isSwipeDown(200, 0), true);
});

test('isSwipeDown: свайп вниз < порога → false', () => {
  assert.equal(isSwipeDown(REFRESH_THRESHOLD - 1, 0), false);
  assert.equal(isSwipeDown(30, 0), false);
  assert.equal(isSwipeDown(0, 0), false);
});

test('isSwipeDown: свайп вверх → false', () => {
  assert.equal(isSwipeDown(-100, 0), false);
  assert.equal(isSwipeDown(-REFRESH_THRESHOLD, 0), false);
});

test('isSwipeDown: скролл не наверху → false (прокрутка списка)', () => {
  assert.equal(isSwipeDown(100, 50), false);
  assert.equal(isSwipeDown(200, 1), false);
  assert.equal(isSwipeDown(REFRESH_THRESHOLD, 10), false);
});

test('isSwipeDown: нечисловые значения → false', () => {
  assert.equal(isSwipeDown(Number.NaN, 0), false);
  assert.equal(isSwipeDown(100, Number.NaN), false);
  assert.equal(isSwipeDown(undefined, 0), false);
  assert.equal(isSwipeDown(100, undefined), false);
});

test('isSwipeDown: кастомный порог', () => {
  assert.equal(isSwipeDown(40, 0, 40), true);
  assert.equal(isSwipeDown(39, 0, 40), false);
  assert.equal(isSwipeDown(80, 0, 80), true);
  assert.equal(isSwipeDown(79, 0, 80), false);
});

// --- swipeProgress ------------------------------------------------------------

test('swipeProgress: нулевое смещение → 0', () => {
  assert.equal(swipeProgress(0), 0);
  assert.equal(swipeProgress(-10), 0);
  assert.equal(swipeProgress(-REFRESH_THRESHOLD), 0);
});

test('swipeProgress: до порога → дробь 0..1', () => {
  const progress = swipeProgress(REFRESH_THRESHOLD / 2);
  assert.ok(progress > 0 && progress < 1);
  assert.equal(swipeProgress(30, 60), 0.5);
});

test('swipeProgress: ровно порог → 1', () => {
  assert.equal(swipeProgress(REFRESH_THRESHOLD), 1);
  assert.equal(swipeProgress(100, 100), 1);
});

test('swipeProgress: за порогом → за钳ировано на 1', () => {
  assert.equal(swipeProgress(REFRESH_THRESHOLD * 2), 1);
  assert.equal(swipeProgress(1000, 100), 1);
});

test('swipeProgress: нечисловые значения → 0', () => {
  assert.equal(swipeProgress(Number.NaN), 0);
  assert.equal(swipeProgress(undefined), 0);
  assert.equal(swipeProgress(null), 0);
});