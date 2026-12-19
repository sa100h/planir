//! Юнит-тесты long-press drag-по-зонам (0.4.5).
//!
//! Модель DOM та же, что в components.test.js; дополнительно — document-level
//! слушатели (оверлей ловит pointermove/pointerup/keydown на document).

import { test } from 'node:test';
import assert from 'node:assert/strict';

import { createTaskItem } from '../src/components/task-item.js';

// --- Минимальная модель DOM --------------------------------------------------

class TestNode {
  constructor(tag) {
    this.tag = tag;
    this.className = '';
    this.attributes = new Map();
    this.listeners = new Map();
    this.childNodes = [];
    this._text = null;
    this.style = {};
    this.parentNode = null;
  }

  get classList() {
    return {
      add: (cls) => this.addClass(cls),
      remove: (cls) => this.removeClass(cls),
      contains: (cls) => this.className.split(' ').includes(cls),
    };
  }

  addClass(cls) {
    if (!this.className.split(' ').includes(cls)) {
      this.className = (this.className + ' ' + cls).trim();
    }
  }

  removeClass(cls) {
    this.className = this.className
      .split(' ')
      .filter((c) => c !== cls)
      .join(' ')
      .trim();
  }

  append(...nodes) {
    for (const node of nodes) {
      if (node) {
        node.parentNode = this;
        this.childNodes.push(node);
      }
    }
  }

  remove() {
    const parent = this.parentNode;
    if (parent) {
      const i = parent.childNodes.indexOf(this);
      if (i !== -1) parent.childNodes.splice(i, 1);
      this.parentNode = null;
    }
  }

  removeChild(child) {
    const index = this.childNodes.indexOf(child);
    if (index !== -1) this.childNodes.splice(index, 1);
    child.parentNode = null;
    return child;
  }

  setAttribute(name, value) { this.attributes.set(name, String(value)); }
  getAttribute(name) { return this.attributes.get(name); }

  addEventListener(type, handler) {
    const handlers = this.listeners.get(type) ?? [];
    if (!handlers.includes(handler)) handlers.push(handler);
    this.listeners.set(type, handlers);
  }

  removeEventListener(type, handler) {
    const handlers = this.listeners.get(type) ?? [];
    const index = handlers.indexOf(handler);
    if (index !== -1) handlers.splice(index, 1);
    if (handlers.length === 0) this.listeners.delete(type);
    else this.listeners.set(type, handlers);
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
    this.listeners = new Map();
  }

  createElement(tag) { return new TestNode(tag); }

  addEventListener(type, handler) {
    const handlers = this.listeners.get(type) ?? [];
    if (!handlers.includes(handler)) handlers.push(handler);
    this.listeners.set(type, handlers);
  }

  removeEventListener(type, handler) {
    const handlers = this.listeners.get(type) ?? [];
    const index = handlers.indexOf(handler);
    if (index !== -1) handlers.splice(index, 1);
    if (handlers.length === 0) this.listeners.delete(type);
    else this.listeners.set(type, handlers);
  }

  dispatch(type, ev = {}) {
    const evObj = { preventDefault() {}, ...ev };
    for (const handler of [...(this.listeners.get(type) ?? [])]) {
      handler(evObj);
    }
  }
}

// --- Хелперы ------------------------------------------------------------------

function installDocument() {
  const doc = new TestDocument();
  globalThis.document = doc;
  return doc;
}

function dispatch(node, event, ev = {}) {
  const evObj = { preventDefault() {}, target: node, ...ev };
  for (const handler of node.listeners.get(event) ?? []) {
    handler(evObj);
  }
}

function findByClass(root, cls) {
  const walk = (node) => {
    if (node.className?.split(' ').includes(cls)) return node;
    for (const child of node.childNodes) {
      const found = walk(child);
      if (found) return found;
    }
    return null;
  };
  return walk(root);
}

function wait(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function setup({ onDragAction } = {}) {
  const doc = installDocument();
  const task = { id: 't-1', title: 'Длинное нажатие', status: 'active', priority: 1, dueAt: null, tags: [] };
  let opened = 0;
  let action = undefined;
  const item = createTaskItem(task, {
    now: new Date(2026, 9, 17, 10, 0),
    onOpen: () => { opened += 1; },
    onDragAction: (taskArg, act) => {
      action = act;
      onDragAction?.(taskArg, act);
    },
  });
  return {
    doc,
    item,
    task,
    get opened() { return opened; },
    get action() { return action; },
  };
}

// --- Тесты --------------------------------------------------------------------

test('long-press: после порога 350 мс оверлей зон появляется и подсветка активной', async () => {
  const { doc, item } = setup();
  dispatch(item, 'pointerdown', { clientX: 100, clientY: 100, pointerType: 'touch' });
  await wait(400);

  const overlay = findByClass(doc.body, 'drag-overlay');
  assert.ok(overlay, 'оверлей появился');
  assert.ok(item.classList.contains('task-item-dragging'));

  const grid = overlay.childNodes.find((n) => n.className === 'drag-zones');
  assert.ok(grid, 'сетка зон есть');
  const zones = grid.childNodes.filter((n) => n.className.includes('drag-zone-p'));
  assert.equal(zones.length, 4, 'четыре зоны приоритета');
  assert.ok(overlay.childNodes.some((n) => n.className === 'drag-zone drag-zone-delete'));
});

test('long-press: pointerup над зоной P0 → action priority 0; оверлей убран', async () => {
  const s = setup(); const { doc, item } = s;
  dispatch(item, 'pointerdown', { clientX: 100, clientY: 100, pointerType: 'touch' });
  await wait(400);
  const overlay = findByClass(doc.body, 'drag-overlay');
  const zone = overlay.childNodes
    .find((n) => n.className === 'drag-zones')
    .childNodes
    .find((n) => n.className.includes('drag-zone-p0'));
  dispatch(zone, 'pointerenter');
  assert.ok(zone.classList.contains('drag-zone-active'));

  doc.dispatch('pointerup', { clientX: 100, clientY: 100 });

  assert.deepEqual(s.action, { type: 'priority', priority: 0 });
  assert.equal(findByClass(doc.body, 'drag-overlay'), null, 'оверлей убран');
  assert.ok(!item.classList.contains('task-item-dragging'));
});

test('long-press: pointerup вне зон → action null (отмена)', async () => {
  const s = setup(); const { doc, item } = s;
  dispatch(item, 'pointerdown', { clientX: 20, clientY: 20, pointerType: 'touch' });
  await wait(400);
  assert.ok(findByClass(doc.body, 'drag-overlay'));

  doc.dispatch('pointerup', { clientX: 500, clientY: 500 });

  assert.equal(s.action, null);
  assert.equal(findByClass(doc.body, 'drag-overlay'), null);
});

test('long-press: Escape во время drag → отмена, оверлей убран', async () => {
  const s = setup(); const { doc, item } = s;
  dispatch(item, 'pointerdown', { clientX: 20, clientY: 20, pointerType: 'touch' });
  await wait(400);
  assert.ok(findByClass(doc.body, 'drag-overlay'));

  doc.dispatch('keydown', { key: 'Escape' });

  assert.equal(s.action, null);
  assert.equal(findByClass(doc.body, 'drag-overlay'), null);
});

test('long-press: перемещение > 12 px до порога отменяет drag (свайп)', async () => {
  const s = setup(); const { doc, item } = s;
  dispatch(item, 'pointerdown', { clientX: 20, clientY: 20, pointerType: 'touch' });
  dispatch(item, 'pointermove', { clientX: 90, clientY: 20 });
  await wait(400);

  assert.equal(findByClass(doc.body, 'drag-overlay'), null, 'оверлей не появился');
  assert.equal(s.action, undefined, 'action не вызван');
});

test('long-press: клик после drag не открывает карточку', async () => {
  const s = setup(); const { doc, item } = s;
  dispatch(item, 'pointerdown', { clientX: 20, clientY: 20, pointerType: 'touch' });
  await wait(400);
  doc.dispatch('pointerup', { clientX: 20, clientY: 20 });

  dispatch(item, 'click');

  assert.equal(s.opened, 0, 'клик после drag не открывает карточку');
  assert.equal(s.action, null);
});

test('long-press: зона «Удалить» → action delete', async () => {
  const s = setup(); const { doc, item } = s;
  dispatch(item, 'pointerdown', { clientX: 20, clientY: 20, pointerType: 'touch' });
  await wait(400);

  const overlay = findByClass(doc.body, 'drag-overlay');
  const deleteZone = overlay.childNodes.find((n) => n.className === 'drag-zone drag-zone-delete');
  assert.ok(deleteZone, 'зона удаления найдена');
  dispatch(deleteZone, 'pointerenter');
  doc.dispatch('pointerup', { clientX: 20, clientY: 20 });

  assert.deepEqual(s.action, { type: 'delete' });
});

test('long-press: pointerup над зоной P1 → action priority 1', async () => {
  const s = setup(); const { doc, item } = s;
  dispatch(item, 'pointerdown', { clientX: 20, clientY: 20, pointerType: 'touch' });
  await wait(400);

  const overlay = findByClass(doc.body, 'drag-overlay');
  const zone = overlay.childNodes
    .find((n) => n.className === 'drag-zones')
    .childNodes
    .find((n) => n.className.includes('drag-zone-p1'));
  dispatch(zone, 'pointerenter');
  assert.ok(zone.classList.contains('drag-zone-active'), 'зона под курсором — active');

  doc.dispatch('pointerup', { clientX: 20, clientY: 20 });

  assert.deepEqual(s.action, { type: 'priority', priority: 1 });
});

test('long-press: pointercancel во время drag → отмена, оверлей убран', async () => {
  const s = setup(); const { doc, item } = s;
  dispatch(item, 'pointerdown', { clientX: 20, clientY: 20, pointerType: 'touch' });
  await wait(400);

  doc.dispatch('pointercancel');

  assert.equal(s.action, null);
  assert.equal(findByClass(doc.body, 'drag-overlay'), null);
});

test('long-press: обычное нажатие (без drag) клик открывает карточку', async () => {
  const s = setup(); const { doc, item } = s;
  dispatch(item, 'pointerdown', { clientX: 20, clientY: 20, pointerType: 'touch' });
  dispatch(item, 'pointerup', { clientX: 20, clientY: 20 });

  dispatch(item, 'click');

  assert.equal(s.opened, 1);
});

test('long-press: ненулевой rect → ghost получает transform без ReferenceError', async () => {
  const { doc, item } = setup();
  item.getBoundingClientRect = () => ({ left: 10, top: 20, width: 100, height: 40, right: 110, bottom: 60 });
  dispatch(item, 'pointerdown', { clientX: 60, clientY: 40, pointerType: 'touch' });
  await wait(400);

  const overlay = findByClass(doc.body, 'drag-overlay');
  assert.ok(overlay, 'оверлей появился');
  const ghost = overlay.childNodes.find((n) => n.className === 'drag-ghost');
  assert.ok(ghost, 'ghost есть');
  assert.match(ghost.style.transform ?? '', /translate\(60px, 40px\)/, 'ghost позиционирован по rect');
});

test('long-press: выбор зоны по координатам pointermove (тач с implicit capture)', async () => {
  const s = setup(); const { doc, item } = s;
  dispatch(item, 'pointerdown', { clientX: 20, clientY: 20, pointerType: 'touch' });
  await wait(400);

  const overlay = findByClass(doc.body, 'drag-overlay');
  const zoneP2 = overlay.childNodes
    .find((n) => n.className === 'drag-zones')
    .childNodes
    .find((n) => n.className.includes('drag-zone-p2'));
  zoneP2.getBoundingClientRect = () => ({ left: 100, top: 200, right: 200, bottom: 280, width: 100, height: 80 });

  doc.dispatch('pointermove', { clientX: 150, clientY: 240 });
  assert.ok(zoneP2.classList.contains('drag-zone-active'), 'зона P2 активирована по координатам');

  doc.dispatch('pointerup', { clientX: 150, clientY: 240 });
  assert.deepEqual(s.action, { type: 'priority', priority: 2 });
});

test('0.6.1-2: long-press блокирует скролл (touch-action none + body.drag-active + preventDefault touchmove) и снимает после drag', async () => {
  const s = setup(); const { doc, item } = s;
  item.style.touchAction = 'pan-y';
  let prevented = 0;

  dispatch(item, 'pointerdown', { clientX: 20, clientY: 20, pointerType: 'touch' });
  await wait(400);

  assert.equal(item.style.touchAction, 'none', 'у карточки touch-action: none во время drag');
  assert.ok(doc.body.classList.contains('drag-active'), 'body.drag-active во время drag');
  doc.dispatch('touchmove', { cancelable: true, preventDefault() { prevented += 1; } });
  assert.equal(prevented, 1, 'touchmove подавлен preventDefault');

  doc.dispatch('pointerup', { clientX: 20, clientY: 20 });
  assert.equal(item.style.touchAction, 'pan-y', 'touch-action восстановлен после drag');
  assert.ok(!doc.body.classList.contains('drag-active'), 'body.drag-active снят после drag');
});

test('0.6.1-2: contextmenu на карточке подавляется (не появляется контекстное меню)', () => {
  const { doc, item } = setup();
  let prevented = false;
  dispatch(item, 'contextmenu', { preventDefault() { prevented = true; } });
  assert.ok(prevented, 'contextmenu подавлен');
});
