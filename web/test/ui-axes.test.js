//! Регрессии UI осей вместо P0–P3 (t_9a921c78): карточка, фильтры, меню,
//! drag-зоны используют заголовки квадрантов из осей (`matrixQuadrants`),
//! а не «P0 · Срочно» и т.п. DOM — заглушки, как в components.test.js.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import { createTaskItem } from '../src/components/task-item.js';
import { createFilterBar } from '../src/components/filters.js';
import { createTaskMenuSheet } from '../src/components/task-menu-sheet.js';
import { attachTaskDrag } from '../src/components/drag-overlay.js';

// --- Минимальная модель DOM (как в drag-overlay.test.js) ───────────────────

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
    this.className = this.className.split(' ').filter((c) => c !== cls).join(' ').trim();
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

function installDocument() {
  const doc = new TestDocument();
  globalThis.document = doc;
  return doc;
}

function dispatch(node, event, ev = {}) {
  const evObj = { preventDefault() {}, target: node, ...ev };
  for (const handler of [...(node.listeners.get(event) ?? [])]) {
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

function allNodes(root, predicate) {
  const out = [];
  const walk = (node) => {
    if (predicate(node)) out.push(node);
    for (const child of node.childNodes) walk(child);
  };
  walk(root);
  return out;
}

function wait(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

// --- Пользовательские оси ───────────────────────────────────────────────────

const CUSTOM_PRIORITIES = [
  { id: 'cat-a', name: 'горячее', negativeName: 'холодный', position: 0 },
  { id: 'cat-b', name: 'важно', negativeName: 'неважно', position: 1 },
];

const TASK = { id: 't1', title: 'Тест-задача', status: 'todo', priority: 1, tags: [] };

test('карточка: бейдж приоритета — заголовок квадранта из осей, не «P1»', () => {
  installDocument();
  const node = createTaskItem(TASK, { onOpen() {}, onMenu() {}, onDone() {}, priorities: CUSTOM_PRIORITIES });
  const chips = allNodes(node, (n) => n.className.includes('chip chip-priority'));
  assert.equal(chips.length, 1, 'один бейдж приоритета');
  assert.equal(chips[0].textContent, 'важно, холодный');
  assert.ok(!chips[0].textContent.includes('P1'), 'нет префикса P1');
});

test('фильтры: aria/title кнопок 0..3 — заголовки квадрантов из осей', () => {
  installDocument();
  const bar = createFilterBar({ value: { filter: 'all', q: '' }, onChange() {}, counts: null, priorities: CUSTOM_PRIORITIES });
  const buttons = allNodes(bar, (n) => n.tag === 'button');
  const byFilter = Object.fromEntries(buttons.map((b) => [b.getAttribute('data-f'), b]));
  assert.equal(byFilter['1'].getAttribute('aria-label'), 'важно, холодный');
  assert.equal(byFilter['0'].getAttribute('aria-label'), 'горячее + важно');
  assert.equal(byFilter['2'].getAttribute('aria-label'), 'горячее, неважно');
  assert.equal(byFilter['3'].getAttribute('aria-label'), 'холодный + неважно');
});

test('меню: кнопки приоритета — заголовки квадрантов из осей', () => {
  installDocument();
  const sheet = createTaskMenuSheet({ task: TASK, onEdit() {}, onPriority() {}, onDelete() {}, onClose() {}, priorities: CUSTOM_PRIORITIES });
  const buttons = allNodes(sheet.root, (n) => n.tag === 'button' && n.getAttribute('data-priority'));
  const byPriority = Object.fromEntries(buttons.map((b) => [b.getAttribute('data-priority'), b]));
  assert.equal(byPriority['1'].textContent, 'важно, холодный');
  assert.equal(byPriority['1'].getAttribute('aria-label'), 'важно, холодный');
  assert.ok(!byPriority['1'].textContent.includes('P1'), 'нет префикса P1');
});

test('drag-зоны: aria-label и подпись — заголовки квадрантов из осей', async () => {
  const doc = installDocument();
  const item = doc.createElement('div');
  item.style = {};
  let action = null;
  attachTaskDrag(item, TASK, { onAction: (_task, act) => { action = act; }, priorities: CUSTOM_PRIORITIES });

  dispatch(item, 'pointerdown', { clientX: 100, clientY: 100, pointerType: 'touch' });
  await wait(400);

  const overlay = findByClass(doc.body, 'drag-overlay');
  assert.ok(overlay, 'оверлей показан');
  const zone = overlay.childNodes
    .find((n) => n.className === 'drag-zones')
    .childNodes
    .find((n) => n.className.includes('drag-zone-p1'));
  assert.ok(zone, 'зона P1 есть');
  assert.equal(zone.getAttribute('aria-label'), 'важно, холодный');
  assert.ok(!zone.textContent.includes('P1'), 'нет префикса P1');

  doc.dispatch('pointerup', { clientX: 500, clientY: 500 });
  assert.equal(action, null, 'сброс — без зоны');
});
