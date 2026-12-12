//! Меню действий задачи (0.3.0-10): кнопка «Редактировать», сегмент-переключатель
//! приоритетов P0–P3 и «Удалить» — всё через DOM-заглушки, как в components.test.js.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import { createTaskMenuSheet } from '../src/components/task-menu-sheet.js';

function dispatch(node, event, ev = {}) {
  for (const handler of node.listeners.get(event) ?? []) {
    handler({ preventDefault() {}, target: node, ...ev });
  }
}

function click(node) {
  dispatch(node, 'click');
}

class TestNode {
  constructor(tag) {
    this.tag = tag;
    this.className = '';
    this.attributes = new Map();
    this.listeners = new Map();
    this.childNodes = [];
    this._text = null;
    this.parentNode = null;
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

const task = { id: 't1', title: 'Тест-задача', status: 'todo', priority: 1, tags: [] };

/** Класс name-based: find all buttons in subtree. */
function allButtons(node) {
  const out = [];
  const walk = (n) => {
    if (n.tag === 'button') out.push(n);
    for (const child of n.childNodes) walk(child);
  };
  walk(node);
  return out;
}

test('кнопка «Редактировать» вызывает onEdit с задачей', () => {
  const calls = [];
  const sheet = createTaskMenuSheet({ task, onEdit: (t) => calls.push(['edit', t]), onPriority: () => {}, onDelete: () => {}, onClose: () => {} });
  const [editBtn] = allButtons(sheet.root).filter((b) => b.getAttribute?.('data-role') === 'edit');
  assert.ok(editBtn, 'нет кнопки редактирования');
  click(editBtn);
  assert.deepEqual(calls, [['edit', task]]);
});

test('приоритеты P0–P3: клик по P2 вызывает onPriority с задачей и 2', () => {
  const calls = [];
  const sheet = createTaskMenuSheet({ task, onEdit: () => {}, onPriority: (t, p) => calls.push(['priority', t, p]), onDelete: () => {}, onClose: () => {} });
  const seg = allButtons(sheet.root).filter((b) => b.getAttribute?.('data-priority'));
  assert.deepEqual(seg.map((b) => b.getAttribute('data-priority')), ['0', '1', '2', '3']);
  click(seg[2]);
  assert.deepEqual(calls, [['priority', task, 2]]);
});

test('кнопка «Удалить» вызывает onDelete с задачей', () => {
  const calls = [];
  const sheet = createTaskMenuSheet({ task, onEdit: () => {}, onPriority: () => {}, onDelete: (t) => calls.push(t), onClose: () => {} });
  const [deleteBtn] = allButtons(sheet.root).filter((b) => b.getAttribute?.('data-role') === 'delete');
  click(deleteBtn);
  assert.deepEqual(calls, [task]);
});

test('клик по маске (сам mask) закрывает лист и вызывает onClose', () => {
  const calls = [];
  const sheet = createTaskMenuSheet({ task, onEdit: () => {}, onPriority: () => {}, onDelete: () => {}, onClose: () => calls.push('closed') });
  dispatch(sheet.root, 'click', { target: sheet.root });
  assert.deepEqual(calls, ['closed']);
});

test('клик по содержимому листа не закрывает его', () => {
  const calls = [];
  const sheet = createTaskMenuSheet({ task, onEdit: () => {}, onPriority: () => {}, onDelete: () => {}, onClose: () => calls.push('closed') });
  dispatch(sheet.root, 'click', { target: sheet.root.childNodes[0]?.childNodes?.[0] ?? sheet.root.childNodes[0] });
  assert.deepEqual(calls, []);
});

test('показывает ошибку в листе, если errorMessage задан', () => {
  const sheet = createTaskMenuSheet({ task, errorMessage: 'Не удалось выполнить', onEdit: () => {}, onPriority: () => {}, onDelete: () => {}, onClose: () => {} });
  assert.ok(sheet.root.textContent.includes('Не удалось выполнить'));
});

test('без errorMessage — пустого уведомления нет', () => {
  const sheet = createTaskMenuSheet({ task, onEdit: () => {}, onPriority: () => {}, onDelete: () => {}, onClose: () => {} });
  assert.ok(!sheet.root.textContent.includes('Не удалось выполнить'));
});
