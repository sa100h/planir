//! Юнит-тесты свайпов карточки задачи (0.3.0-10): чистый модуль переходов
//! `task-swipe.js` без DOM + поведение `createTaskItem` (тап/свайпы).

import { test } from 'node:test';
import assert from 'node:assert/strict';

import { swipeAction, SWIPE_THRESHOLD, swipeCommitThreshold, swipeState, SWIPE_COMMIT_RATIO } from '../src/components/task-swipe.js';
import { createTaskItem } from '../src/components/task-item.js';

function dispatch(node, event, ev = {}) {
  for (const handler of node.listeners.get(event) ?? []) {
    handler({ preventDefault() {}, target: node, ...ev });
  }
}

function click(node) {
  for (const handler of node.listeners.get('click') ?? []) {
    handler({ preventDefault() {}, target: node });
  }
}

function swipe(item, dx, dy, options = {}) {
  dispatch(item, 'pointerdown', { clientX: 0, clientY: 0, ...options });
  dispatch(item, 'pointermove', { clientX: dx, clientY: dy, ...options });
  dispatch(item, 'pointerup', { clientX: dx, clientY: dy, ...options });
}

// --- чистые переходы свайпа --------------------------------------------------

test('swipeAction: свайп вправо ≥ порога → done', () => {
  assert.equal(swipeAction(SWIPE_THRESHOLD, 0), 'done');
  assert.equal(swipeAction(120, 10), 'done');
  assert.equal(swipeAction(80, -30), 'done');
});

test('swipeAction: свайп влево ≥ порога → menu', () => {
  assert.equal(swipeAction(-SWIPE_THRESHOLD, 0), 'menu');
  assert.equal(swipeAction(-120, 20), 'menu');
  assert.equal(swipeAction(-60, -30), 'menu');
});

test('swipeAction: сдвиг < порога → none', () => {
  assert.equal(swipeAction(SWIPE_THRESHOLD - 1, 0), 'none');
  assert.equal(swipeAction(0, 0), 'none');
  assert.equal(swipeAction(-SWIPE_THRESHOLD + 1, 5), 'none');
});

test('swipeAction: вертикальный скролл → none', () => {
  assert.equal(swipeAction(90, 120), 'none');
  assert.equal(swipeAction(60, 90), 'none');
  assert.equal(swipeAction(SWIPE_THRESHOLD, SWIPE_THRESHOLD), 'none');
  assert.equal(swipeAction(-SWIPE_THRESHOLD, SWIPE_THRESHOLD + 1), 'none');
});

test('swipeAction: нечисловые значения → none', () => {
  assert.equal(swipeAction(Number.NaN, 0), 'none');
  assert.equal(swipeAction(60, Number.NaN), 'none');
});

test('swipeCommitThreshold: треть ширины, но не меньше SWIPE_THRESHOLD', () => {
  assert.equal(SWIPE_COMMIT_RATIO, 0.33);
  assert.equal(swipeCommitThreshold(200), 66);
  assert.equal(swipeCommitThreshold(100), 48);
  assert.equal(swipeCommitThreshold(0), SWIPE_THRESHOLD);
  assert.equal(swipeCommitThreshold(undefined), SWIPE_THRESHOLD);
  assert.equal(swipeCommitThreshold(1), SWIPE_THRESHOLD);
});

test('swipeState: направление, прогресс и порог', () => {
  const w = 300;
  const threshold = swipeCommitThreshold(w); // 99
  const right = swipeState(50, w);
  assert.equal(right.direction, 'right');
  assert.ok(right.progress > 0 && right.progress < 1);
  assert.equal(right.thresholdMet, false);
  assert.equal(right.threshold, threshold);
  const left = swipeState(-150, w);
  assert.equal(left.direction, 'left');
  assert.equal(left.progress, 1);
  assert.equal(left.thresholdMet, true);
  const idle = swipeState(0, w);
  assert.equal(idle.direction, null);
  assert.equal(idle.progress, 0);
  assert.equal(idle.thresholdMet, false);
});

// --- поведение createTaskItem (тот же стиль DOM-заглушек, что в components.test.js)

class TestNode {
  constructor(tag) {
    this.tag = tag;
    this.className = '';
    this.attributes = new Map();
    this.listeners = new Map();
    this.childNodes = [];
    this._text = null;
    this.parentNode = null;
    this.style = {};
    this.offsetWidth = 300;
  }

  querySelector(sel) {
    const isClass = sel.startsWith('.');
    const needle = isClass ? sel.slice(1) : sel;
    const matches = (node) => isClass
      ? (node.className ?? '').split(' ').includes(needle)
      : node.tag === needle;
    for (const node of this.childNodes) {
      if (matches(node)) return node;
      const found = node.querySelector?.(sel);
      if (found) return found;
    }
    return null;
  }

  get firstChild() {
    return this.childNodes[0] ?? null;
  }

  get classList() {
    const self = this;
    return {
      add: (cls) => self.addClass(cls),
      remove: (cls) => self.removeClass(cls),
      contains: (cls) => self.className.split(' ').includes(cls),
    };
  }

  addClass(cls) {
    if (!this.className.split(' ').includes(cls)) {
      this.className = (this.className + ' ' + cls).trim();
    }
  }

  removeClass(cls) {
    this.className = this.className.split(' ').filter((c) => c !== cls).join(' ');
  }

  append(...nodes) {
    for (const node of nodes) {
      if (node) {
        node.parentNode = this;
        this.childNodes.push(node);
      }
    }
  }

  removeChild(child) {
    const index = this.childNodes.indexOf(child);
    if (index !== -1) this.childNodes.splice(index, 1);
    return child;
  }

  remove() {
    const parent = this.parentNode;
    if (parent) {
      const i = parent.childNodes.indexOf(this);
      if (i !== -1) parent.childNodes.splice(i, 1);
    }
  }

  setAttribute(name, value) {
    this.attributes.set(name, String(value));
  }

  getAttribute(name) {
    return this.attributes.get(name);
  }

  addEventListener(type, handler) {
    const handlers = this.listeners.get(type) ?? [];
    handlers.push(handler);
    this.listeners.set(type, handlers);
  }

  set textContent(value) {
    this._text = String(value);
    this.childNodes = [];
  }

  get textContent() {
    let out = this._text ?? '';
    for (const child of this.childNodes) out += child.textContent;
    return out;
  }
}

class TestDocument {
  constructor() {
    this.body = new TestNode('body');
  }
  createElement(tag) {
    return new TestNode(tag);
  }
}

globalThis.document = new TestDocument();

const task = {
  id: 't1',
  title: 'Тест-задача',
  status: 'todo',
  priority: 1,
  dueAt: null,
  dueHasTime: false,
  tags: [],
};

test('тап без сдвига → onOpen, свайпы не срабатывают', () => {
  const calls = { open: 0, done: 0, menu: 0 };
  const item = createTaskItem(task, {
    now: new Date('2026-12-12T00:00:00Z'),
    onOpen: () => calls.open++,
    onDone: () => calls.done++,
    onMenu: () => calls.menu++,
  });
  click(item);
  assert.deepEqual(calls, { open: 1, done: 0, menu: 0 });
});

test('свайп вправо ≥ порога → onDone, onOpen не вызывается (подавление клика)', () => {
  const calls = { open: 0, done: 0, menu: 0 };
  const item = createTaskItem(task, {
    now: new Date('2026-12-12T00:00:00Z'),
    onOpen: () => calls.open++,
    onDone: () => calls.done++,
    onMenu: () => calls.menu++,
  });
  item.offsetWidth = 100; // порог = 48
  swipe(item, 80, 5);
  click(item);
  assert.deepEqual(calls, { open: 0, done: 1, menu: 0 });
});

test('свайп влево ≥ порога → onMenu, onOpen не вызывается', () => {
  const calls = { open: 0, done: 0, menu: 0 };
  const item = createTaskItem(task, {
    now: new Date('2026-12-12T00:00:00Z'),
    onOpen: () => calls.open++,
    onDone: () => calls.done++,
    onMenu: () => calls.menu++,
  });
  item.offsetWidth = 100; // порог = 48
  swipe(item, -80, 5);
  click(item);
  assert.deepEqual(calls, { open: 0, done: 0, menu: 1 });
});

test('сдвиг < порога → свайпов нет, тап не открывает (есть горизонтальный сдвиг)', () => {
  const calls = { open: 0, done: 0, menu: 0 };
  const item = createTaskItem(task, {
    now: new Date('2026-12-12T00:00:00Z'),
    onOpen: () => calls.open++,
    onDone: () => calls.done++,
    onMenu: () => calls.menu++,
  });
  item.offsetWidth = 100; // порог = 48
  swipe(item, 40, 5);
  click(item);
  assert.deepEqual(calls, { open: 0, done: 0, menu: 0 });
});

test('вертикальный скролл → оба свайпа не срабатывают', () => {
  const calls = { open: 0, done: 0, menu: 0 };
  const item = createTaskItem(task, {
    now: new Date('2026-12-12T00:00:00Z'),
    onOpen: () => calls.open++,
    onDone: () => calls.done++,
    onMenu: () => calls.menu++,
  });
  item.offsetWidth = 100;
  swipe(item, 70, 110);
  click(item);
  assert.equal(calls.done, 0);
  assert.equal(calls.menu, 0);
});

test('Индикаторы: свайп вправо добавляет task-item-swipe-right и наоборот', () => {
  const item = createTaskItem(task, {
    now: new Date('2026-12-12T00:00:00Z'),
    onOpen: () => {},
    onDone: () => {},
    onMenu: () => {},
  });
  item.offsetWidth = 100; // порог = 48
  dispatch(item, 'pointerdown', { clientX: 0, clientY: 0 });
  dispatch(item, 'pointermove', { clientX: 80, clientY: 5 });
  assert.ok(item.className.includes('task-item-swipe-right'));
  dispatch(item, 'pointerup', { clientX: 80, clientY: 5 });
  assert.ok(!item.className.includes('task-item-swipe-right'));

  dispatch(item, 'pointerdown', { clientX: 0, clientY: 0 });
  dispatch(item, 'pointermove', { clientX: -80, clientY: 5 });
  assert.ok(item.className.includes('task-item-swipe-left'));
  dispatch(item, 'pointerup', { clientX: -80, clientY: 5 });
  assert.ok(!item.className.includes('task-item-swipe-left'));
});

test('pointercancel сбрасывает индикаторы', () => {
  const item = createTaskItem(task, {
    now: new Date('2026-12-12T00:00:00Z'),
    onOpen: () => {},
    onDone: () => {},
    onMenu: () => {},
  });
  item.offsetWidth = 100;
  dispatch(item, 'pointerdown', { clientX: 0, clientY: 0 });
  dispatch(item, 'pointermove', { clientX: 80, clientY: 0 });
  assert.ok(item.className.includes('task-item-swipe-right'));
  dispatch(item, 'pointercancel', { clientX: 0, clientY: 0 });
  assert.ok(!item.className.includes('task-item-swipe-right'));
});

test('drag-follow: карточка следует за пальцем (translateX) и сбрасывается при отпускании', () => {
  const item = createTaskItem(task, {
    now: new Date('2026-12-12T00:00:00Z'),
    onOpen: () => {},
    onDone: () => {},
    onMenu: () => {},
  });
  dispatch(item, 'pointerdown', { clientX: 0, clientY: 0 });
  dispatch(item, 'pointermove', { clientX: 40, clientY: 2 });
  assert.equal(item.querySelector('.task-item-card').style.transform, 'translateX(40px)');
  assert.ok(item.className.includes('task-item-tracking'));
  dispatch(item, 'pointerup', { clientX: 40, clientY: 2 });
  assert.equal(item.querySelector('.task-item-card').style.transform, '');
  assert.ok(!item.className.includes('task-item-tracking'));
});

test('drag-follow: сдвиг < порога — без срабатывания и без translateX после отпускания', () => {
  const calls = { done: 0, menu: 0 };
  const item = createTaskItem(task, {
    now: new Date('2026-12-12T00:00:00Z'),
    onOpen: () => {},
    onDone: () => calls.done++,
    onMenu: () => calls.menu++,
  });
  item.offsetWidth = 100; // порог = 48
  dispatch(item, 'pointerdown', { clientX: 0, clientY: 0 });
  dispatch(item, 'pointermove', { clientX: 40, clientY: 2 });
  dispatch(item, 'pointerup', { clientX: 40, clientY: 2 });
  assert.deepEqual(calls, { done: 0, menu: 0 });
  assert.equal(item.querySelector('.task-item-card').style.transform, '');
});

test('доступное состояние свайпа: data-атрибуты и getSwipeState', () => {
  const item = createTaskItem(task, {
    now: new Date('2026-12-12T00:00:00Z'),
    onOpen: () => {},
    onDone: () => {},
    onMenu: () => {},
  });
  item.offsetWidth = 300; // порог = 99
  dispatch(item, 'pointerdown', { clientX: 0, clientY: 0 });
  dispatch(item, 'pointermove', { clientX: 120, clientY: 5 });
  assert.equal(item.getAttribute('data-swipe-direction'), 'right');
  assert.equal(item.getAttribute('data-swipe-threshold-met'), 'true');
  const state = item.swipeState();
  assert.equal(state.direction, 'right');
  assert.equal(state.thresholdMet, true);
  assert.ok(state.progress > 0);
  dispatch(item, 'pointerup', { clientX: 120, clientY: 5 });
  assert.equal(item.getAttribute('data-swipe-direction'), '');
  assert.equal(item.getAttribute('data-swipe-threshold-met'), 'false');
  assert.equal(item.swipeState().direction, null);
});

test('индикаторы: свайп вправо — слева зелёный (стрелка), справа скрыт', () => {
  const item = createTaskItem(task, {
    now: new Date('2026-12-12T00:00:00Z'),
    onOpen: () => {},
    onDone: () => {},
    onMenu: () => {},
  });
  item.offsetWidth = 300; // порог = 99
  dispatch(item, 'pointerdown', { clientX: 0, clientY: 0 });
  dispatch(item, 'pointermove', { clientX: 60, clientY: 0 });
  const left = item.querySelector('.task-swipe-indicator-left');
  const right = item.querySelector('.task-swipe-indicator-right');
  assert.ok(Number(left.style.opacity) > 0, 'слева индикатор виден');
  assert.equal(right.style.opacity, '0', 'справа индикатор скрыт');
  assert.ok(left.querySelector('svg'), 'зелёный индикатор содержит стрелку');
  assert.ok(!right.querySelector('svg') || right.style.opacity === '0', 'справа скрыт');
});

test('индикаторы: свайп влево — справа голубой (три полоски), слева скрыт', () => {
  const item = createTaskItem(task, {
    now: new Date('2026-12-12T00:00:00Z'),
    onOpen: () => {},
    onDone: () => {},
    onMenu: () => {},
  });
  item.offsetWidth = 300;
  dispatch(item, 'pointerdown', { clientX: 0, clientY: 0 });
  dispatch(item, 'pointermove', { clientX: -60, clientY: 0 });
  const left = item.querySelector('.task-swipe-indicator-left');
  const right = item.querySelector('.task-swipe-indicator-right');
  assert.ok(Number(right.style.opacity) > 0, 'справа индикатор виден');
  assert.equal(left.style.opacity, '0', 'слева индикатор скрыт');
  assert.ok(right.querySelector('svg'), 'голубой индикатор содержит иконку');
});

test('индикаторы: исчезают при pointercancel и при сбросе при отпускании', () => {
  const item = createTaskItem(task, {
    now: new Date('2026-12-12T00:00:00Z'),
    onOpen: () => {},
    onDone: () => {},
    onMenu: () => {},
  });
  item.offsetWidth = 300;
  dispatch(item, 'pointerdown', { clientX: 0, clientY: 0 });
  dispatch(item, 'pointermove', { clientX: 60, clientY: 0 });
  dispatch(item, 'pointercancel', { clientX: 0, clientY: 0 });
  const left = item.querySelector('.task-swipe-indicator-left');
  const right = item.querySelector('.task-swipe-indicator-right');
  assert.equal(left.style.opacity, '0');
  assert.equal(right.style.opacity, '0');

  dispatch(item, 'pointerdown', { clientX: 0, clientY: 0 });
  dispatch(item, 'pointermove', { clientX: 60, clientY: 0 });
  dispatch(item, 'pointerup', { clientX: 60, clientY: 0 });
  const left2 = item.querySelector('.task-swipe-indicator-left');
  const right2 = item.querySelector('.task-swipe-indicator-right');
  assert.equal(left2.style.opacity, '0');
  assert.equal(right2.style.opacity, '0');
});
