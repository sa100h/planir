import test from 'node:test';
import assert from 'node:assert/strict';

import { documentScrollTop, isSwipeDown, swipeProgress, REFRESH_THRESHOLD } from '../src/components/swipe-refresh-detect.js';

test('documentScrollTop: окно без скролла → 0', () => {
  assert.equal(documentScrollTop(), 0);
  assert.equal(documentScrollTop(null), 0);
  assert.equal(documentScrollTop({}), 0);
  assert.equal(documentScrollTop(undefined), 0);
});

test('documentScrollTop: window.scrollY читается как позиция документа', () => {
  assert.equal(documentScrollTop({ scrollY: 0 }), 0);
  assert.equal(documentScrollTop({ scrollY: 379 }), 379);
});

test('documentScrollTop: document.scrollingElement.scrollTop优先于 window.scrollY', () => {
  // scrollingElement актуальнее scrollY (например, при трансформациях в LayoutViewport).
  assert.equal(
    documentScrollTop({ scrollY: 100, document: { scrollingElement: { scrollTop: 50 } } }),
    50,
  );
});

test('documentScrollTop: visualViewport.pageOffset优先于 scrollingElement', () => {
  // На iOS Safari visualViewport.pageOffset точнее для нативного скролла.
  assert.equal(
    documentScrollTop({
      scrollY: 100,
      document: { scrollingElement: { scrollTop: 50 } },
      visualViewport: { pageOffset: 75 },
    }),
    75,
  );
});

test('documentScrollTop: отрицательные значения нормализуются в 0', () => {
  assert.equal(documentScrollTop({ scrollY: -10 }), 0);
  assert.equal(documentScrollTop({ document: { scrollingElement: { scrollTop: -5 } } }), 0);
});

test('documentScrollTop: нечисловые значения → 0', () => {
  assert.equal(documentScrollTop({ scrollY: NaN }), 0);
  assert.equal(documentScrollTop({ document: { scrollingElement: { scrollTop: undefined } } }), 0);
});

test('isSwipeDown: наверху (scrollTop=0), deltaY ≥ 60 → true', () => {
  assert.equal(isSwipeDown(60, 0), true);
  assert.equal(isSwipeDown(100, 0), true);
});

test('isSwipeDown: наверху, deltaY < 60 → false (недотянуто)', () => {
  assert.equal(isSwipeDown(59, 0), false);
  assert.equal(isSwipeDown(30, 0), false);
});

test('isSwipeDown: прокручено (scrollTop > 0) → false (обычный скролл)', () => {
  // Главное исправление 0.7.16: при прокрученном документе свайп вниз —
  // это скролл, а не refresh.
  assert.equal(isSwipeDown(100, 379), false);
  assert.equal(isSwipeDown(200, 1), false);
});

test('isSwipeDown: отрицательный deltaY (свайп вверх) → false', () => {
  assert.equal(isSwipeDown(-10, 0), false);
  assert.equal(isSwipeDown(-100, 0), false);
});

test('isSwipeDown: нечисловые значения → false', () => {
  assert.equal(isSwipeDown(NaN, 0), false);
  assert.equal(isSwipeDown(100, NaN), false);
  assert.equal(isSwipeDown(undefined, 0), false);
});

test('isSwipeDown: пороги настраиваются', () => {
  assert.equal(isSwipeDown(30, 0, 20), true);
  assert.equal(isSwipeDown(15, 0, 20), false);
});

test('swipeProgress: 0 при deltaY ≤ 0, растёт до 1 на пороге', () => {
  assert.equal(swipeProgress(0), 0);
  assert.equal(swipeProgress(-10), 0);
  assert.equal(swipeProgress(REFRESH_THRESHOLD), 1);
  assert.equal(swipeProgress(REFRESH_THRESHOLD * 2), 1);
  assert.equal(swipeProgress(30), 0.5);
});

test('swipeProgress: пороги настраиваются', () => {
  assert.equal(swipeProgress(10, 20), 0.5);
  assert.equal(swipeProgress(25, 20), 1);
});