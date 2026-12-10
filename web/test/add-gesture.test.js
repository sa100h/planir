// R6 — жесты кнопки «+»: чистые переходы конечного автомата.
//
// `createGestureCore` не знает о DOM и таймерах: испытания только про
// порядок состояний. Взаимодействие с DOM (иконка, панель, вибрация) живёт в
// `attachAddGesture` — её покрывают ручные проверки и экранная приёмка, а не Node.

import test from 'node:test';
import assert from 'node:assert/strict';

import {
  createGestureCore,
  HOLD_MS,
  LOCK_DELTA_Y,
  ICON_PLUS,
  ICON_MIC,
  ICON_LOCK,
} from '../src/components/add-gesture.js';

test('константы ТЗ: 500 мс удержание, 36 px свайп, значки', () => {
  assert.equal(HOLD_MS, 500);
  assert.equal(LOCK_DELTA_Y, 36);
  assert.equal(ICON_PLUS, '+');
  assert.equal(ICON_MIC, '🎙');
  assert.equal(ICON_LOCK, '🔒');
});

test('тап (< 500 мс): down → up в holding, возвращаемся в idle', () => {
  const core = createGestureCore();
  assert.equal(core.state, 'idle');

  const start = core.down(300);
  assert.equal(start.action, 'startTimer');
  assert.equal(start.holdMs, 500);
  assert.equal(core.state, 'holding');

  const up = core.up();
  assert.equal(up.action, 'tap');
  assert.equal(core.state, 'idle');
});

test('удержание >= 500 мс: таймер сработал → recording', () => {
  const core = createGestureCore();
  core.down(320);
  assert.equal(core.state, 'holding');

  const fired = core.timerFire();
  assert.equal(fired.action, 'recording');
  assert.equal(core.state, 'recording');
});

test('удержание: отмена тапа до таймера — не recording', () => {
  const core = createGestureCore();
  core.down(100);
  assert.equal(core.state, 'holding');

  const up = core.up();
  assert.equal(up.action, 'tap');
  assert.equal(core.state, 'idle');

  // Раньше срабатывание таймера после тапа ничего не должно дать дважды.
  assert.equal(core.timerFire().action, 'ignore');
});

test('повторный down в holding перезапускает таймер', () => {
  const core = createGestureCore();
  const first = core.down(10);
  assert.equal(first.action, 'startTimer');

  const second = core.down(40);
  assert.equal(second.action, 'startTimer');
  assert.equal(second.holdMs, 500);
  assert.equal(core.state, 'holding');
});

test('свайп вверх в recording фиксирует запись (locked)', () => {
  const core = createGestureCore();
  core.down(300);
  core.timerFire();
  assert.equal(core.state, 'recording');

  // Менее 36 px — не фиксация.
  assert.equal(core.move(280).action, 'ignore');
  assert.equal(core.state, 'recording');

  // 36 px вверх — фиксация.
  assert.equal(core.move(264).action, 'locked');
  assert.equal(core.state, 'locked');
});

test('свайп вниз не фиксирует запись', () => {
  const core = createGestureCore();
  core.down(300);
  core.timerFire();

  assert.equal(core.move(400).action, 'ignore');
  assert.equal(core.state, 'recording');
});

test('фиксация: подъём пальца на локed НЕ останавливает запись', () => {
  const core = createGestureCore();
  core.down(300);
  core.timerFire();
  core.move(260);
  assert.equal(core.state, 'locked');

  const up = core.up();
  assert.equal(up.action, 'ignore');
  assert.equal(core.state, 'locked');
});

test('фиксация: повторное нажатие останавливает запись', () => {
  const core = createGestureCore();
  core.down(300);
  core.timerFire();
  core.move(260);
  assert.equal(core.state, 'locked');

  const stop = core.down(100);
  assert.equal(stop.action, 'stopLocked');
});

test('подъём пальца в recording — stopRecording', () => {
  const core = createGestureCore();
  core.down(300);
  core.timerFire();
  assert.equal(core.state, 'recording');

  const up = core.up();
  assert.equal(up.action, 'stopRecording');
  assert.equal(core.state, 'idle');
});

test('pointercancel возвращает исходное состояние', () => {
  const core = createGestureCore();
  core.down(300);

  const canceledHolding = core.cancel();
  assert.equal(canceledHolding.action, 'cancel');
  assert.equal(canceledHolding.from, 'holding');
  assert.equal(core.state, 'idle');

  core.down(300);
  core.timerFire();
  const canceledRecording = core.cancel();
  assert.equal(canceledRecording.from, 'recording');
  assert.equal(core.state, 'idle');
});

test('move вне записи игнорируется', () => {
  const core = createGestureCore();
  assert.equal(core.move(100).action, 'ignore');

  core.down(300);
  assert.equal(core.move(100).action, 'ignore');
  assert.equal(core.state, 'holding');
});

test('регресс R6-R2: после stopLocked кнопка жива — следующий down стартует таймер', () => {
  const core = createGestureCore();
  core.down(300);
  core.timerFire();
  assert.equal(core.move(260).action, 'locked');
  assert.equal(core.state, 'locked');

  // Повторное нажатие — стоп зафиксированной записи.
  assert.equal(core.down(100).action, 'stopLocked');
  assert.equal(core.state, 'idle');

  // Кнопка жива: следующий down стартует таймер, up даёт тап.
  const again = core.down(320);
  assert.equal(again.action, 'startTimer');
  assert.equal(core.state, 'holding');
  assert.equal(core.up().action, 'tap');
  assert.equal(core.state, 'idle');

  // Второй прогон удержания: таймер срабатывает, запись начинается.
  core.down(300);
  assert.equal(core.timerFire().action, 'recording');
  assert.equal(core.state, 'recording');
  // И свайп вверх снова фиксирует запись.
  assert.equal(core.move(260).action, 'locked');
  assert.equal(core.state, 'locked');
  // И остановка зафиксированной записи через повторное нажатие.
  assert.equal(core.down(100).action, 'stopLocked');
  assert.equal(core.state, 'idle');
});
