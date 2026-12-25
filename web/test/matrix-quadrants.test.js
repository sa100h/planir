//! Квадранты матрицы по значениям пользовательских осей (t_cee493a8).
//!
//! Регрессия: матрица должна группировать задачи по {A, B} значениям
//! пользовательских категорий, а не только по старому числовому приоритету.
//! Проверяется: чтение `task.priorities` (массив позиций/categoryId),
//! фолбэк на legacy priority 0..3, готовность матрицы (CTA вместо сетки)
//! и перестройка при смене категорий (событие + пересчёт).

import { test } from 'node:test';
import assert from 'node:assert/strict';

class TestNode {
  constructor(tag) {
    this.tagName = tag;
    this.style = {};
    this.children = [];
    this.parentNode = null;
    this.attrs = {};
    this.className = '';
    this._textContent = '';
    this.listeners = {};
    this.value = '';
    this.classList = {
      add: (name) => {
        if (!this.className.split(' ').includes(name)) {
          this.className = this.className ? `${this.className} ${name}` : name;
        }
      },
      remove: (name) => {
        this.className = this.className.split(' ').filter((part) => part !== name).join(' ');
      },
      contains: (name) => this.className.split(' ').includes(name),
    };
  }
  set textContent(value) {
    this.children = [];
    this._textContent = String(value);
  }
  get textContent() {
    if (this.children.length > 0) {
      return this.children.map((child) => child.textContent).join('');
    }
    return this._textContent;
  }
  append(...nodes) {
    for (const node of nodes) {
      if (!node) continue;
      node.parentNode = this;
      this.children.push(node);
    }
  }
  removeChild(child) {
    this.children = this.children.filter((node) => node !== child);
    child.parentNode = null;
    return child;
  }
  addEventListener(type, handler) {
    (this.listeners[type] ??= []).push(handler);
  }
  dispatch(type, event = {}) {
    for (const handler of this.listeners[type] ?? []) {
      handler(event);
    }
  }
  setAttribute(name, value) {
    this.attrs[name] = String(value);
  }
  getAttribute(name) {
    return name in this.attrs ? this.attrs[name] : null;
  }
  querySelector(selector) {
    const match = selector.match(/^(?:([a-z-]+)\.)?(?:\.([a-z-]+))$/i);
    if (!match) return null;
    return findByClass(this, match[2], match[1] ?? null);
  }
  replaceChild(newChild, oldChild) {
    const index = this.children.indexOf(oldChild);
    if (index >= 0) this.children[index] = newChild;
    newChild.parentNode = this;
    oldChild.parentNode = null;
    return oldChild;
  }
  get firstChild() {
    return this.children[0] ?? null;
  }
}

function findByClass(node, cls, tag = null) {
  if (node.className && node.className.split(' ').includes(cls) && (!tag || node.tagName === tag)) {
    return node;
  }
  for (const child of node.children ?? []) {
    const found = findByClass(child, cls, tag);
    if (found) return found;
  }
  return null;
}

function findAllByClass(node, cls, out = []) {
  if (node.className && node.className.split(' ').includes(cls)) out.push(node);
  for (const child of node.children ?? []) findAllByClass(child, cls, out);
  return out;
}

globalThis.document = {
  createElement: (tag) => new TestNode(tag),
};

// Минимальная подмена глобальных событий (в Node нет addEventListener на globalThis).
const listeners = new Map();
globalThis.addEventListener = (type, handler) => {
  if (!listeners.has(type)) listeners.set(type, []);
  listeners.get(type).push(handler);
};
globalThis.dispatchEvent = (event) => {
  for (const handler of listeners.get(event.type) ?? []) handler(event);
  return true;
};
globalThis.CustomEvent = class CustomEvent {
  constructor(type, init = {}) {
    this.type = type;
    this.detail = init.detail ?? null;
  }
};

function makeTask(id, priority, priorities) {
  return {
    id,
    title: `Задача ${id}`,
    status: 'todo',
    priority,
    priorities: priorities ?? undefined,
    dueAt: null,
    dueHasTime: true,
    tags: [],
  };
}

function makeClient(tasks) {
  return {
    async get(path) {
      if (path === '/tasks') return { tasks, cursor: null, hasMore: false };
      if (path === '/tasks/counts') return { all: tasks.length, done: 0, p0: 1, p1: 1, p2: 1, p3: 1 };
      throw new Error(`unexpected path: ${path}`);
    },
  };
}

async function makeScreen(tasks, opts = {}) {
  const { createBacklogScreen } = await import('../src/screens/backlog/index.js');
  const container = new TestNode('main');
  const screen = createBacklogScreen({
    client: makeClient(tasks),
    container,
    now: () => new Date('2026-12-11T12:00:00'),
    ...opts,
  });
  await screen.mount();
  return { screen, container };
}

test('groupMatrix: task.priorities по позициям → квадрант по {a,b}', async () => {
  const { groupMatrix } = await import('../src/screens/backlog/logic.js');
  const tasks = [
    // {position:0,isSet:true}, {position:1,isSet:false} → A + ¬B → quadrant '2'
    { id: 'x', priority: 3, priorities: [{ position: 0, isSet: true }, { position: 1, isSet: false }] },
    // {position:0,isSet:false}, {position:1,isSet:true} → ¬A + B → quadrant '1'
    { id: 'y', priority: 3, priorities: [{ position: 0, isSet: false }, { position: 1, isSet: true }] },
    // {position:0,isSet:true}, {position:1,isSet:true} → A + B → quadrant '0'
    { id: 'z', priority: 3, priorities: [{ position: 0, isSet: true }, { position: 1, isSet: true }] },
    // {position:0,isSet:false}, {position:1,isSet:false} → ¬A + ¬B → quadrant '3'
    { id: 'w', priority: 3, priorities: [{ position: 0, isSet: false }, { position: 1, isSet: false }] },
  ];
  const groups = groupMatrix(tasks);
  assert.deepEqual(groups['2'].map((t) => t.id), ['x']);
  assert.deepEqual(groups['1'].map((t) => t.id), ['y']);
  assert.deepEqual(groups['0'].map((t) => t.id), ['z']);
  assert.deepEqual(groups['3'].map((t) => t.id), ['w']);
  assert.deepEqual(groups.other, []);
});

test('groupMatrix: task.priorities с categoryId → резолвится через две категории', async () => {
  const { groupMatrix } = await import('../src/screens/backlog/logic.js');
  const priorities = [
    { position: 0, name: 'дорого', negativeName: 'не дорого', id: 'cat-a' },
    { position: 1, name: 'рискованно', negativeName: 'не рискованно', id: 'cat-b' },
  ];
  const tasks = [
    { id: 'x', priority: 3, priorities: [{ categoryId: 'cat-a', isSet: true }, { categoryId: 'cat-b', isSet: false }] },
    { id: 'y', priority: 3, priorities: [{ categoryId: 'cat-a', isSet: false }, { categoryId: 'cat-b', isSet: true }] },
  ];
  const groups = groupMatrix(tasks, priorities);
  assert.deepEqual(groups['2'].map((t) => t.id), ['x']);
  assert.deepEqual(groups['1'].map((t) => t.id), ['y']);
});

test('groupMatrix: legacy priority → {a,b} по миграции 0.7.3', async () => {
  const { groupMatrix } = await import('../src/screens/backlog/logic.js');
  const tasks = [
    { id: 'p0', priority: 0 },
    { id: 'p1', priority: 1 },
    { id: 'p2', priority: 2 },
    { id: 'p3', priority: 3 },
    { id: 'bad', priority: 9 },
  ];
  const groups = groupMatrix(tasks);
  assert.deepEqual(groups['0'].map((t) => t.id), ['p0']);
  assert.deepEqual(groups['1'].map((t) => t.id), ['p1']);
  assert.deepEqual(groups['2'].map((t) => t.id), ['p2']);
  assert.deepEqual(groups['3'].map((t) => t.id), ['p3']);
  assert.deepEqual(groups.other.map((t) => t.id), ['bad']);
});

test('matrixReadiness: null / одна неактивная / пустые названия → не готово; две активные → готово', async () => {
  const { matrixReadiness } = await import('../src/screens/backlog/logic.js');
  assert.equal(matrixReadiness(null).ok, false);
  assert.equal(matrixReadiness([{ position: 0, name: 'a', negativeName: 'na', isActive: true }]).ok, false);
  assert.equal(matrixReadiness([
    { position: 0, name: 'a', negativeName: 'na', isActive: false },
    { position: 1, name: 'b', negativeName: 'nb', isActive: true },
  ]).ok, false);
  assert.equal(matrixReadiness([
    { position: 0, name: 'a', negativeName: 'na', isActive: true },
    { position: 1, name: '', negativeName: 'nb', isActive: true },
  ]).ok, false);
  assert.equal(matrixReadiness([
    { position: 0, name: 'a', negativeName: 'na', isActive: true },
    { position: 1, name: 'b', negativeName: 'nb', isActive: true },
  ]).ok, true);
});

test('matrixView: неактивная категория → CTA вместо сетки', async () => {
  const { matrixView } = await import('../src/screens/backlog/matrix-view.js');
  const node = matrixView({ tasks: [], filters: { status: 'all', q: '' } }, {
    onOpen() {},
    priorities: [
      { position: 0, name: 'дорого', negativeName: 'не дорого', isActive: true },
      { position: 1, name: 'рискованно', negativeName: 'не рискованно', isActive: false },
    ],
  });
  assert.equal(node.className, 'matrix-cta');
  assert.equal(node.attrs['role'], 'status');
  assert.ok(findAllByClass(node, 'matrix-cta-text').length === 1);
  assert.equal(findAllByClass(node, 'quad').length, 0);
});

test('матрица перестраивает подписи и распределение после смены категорий (событие)', async () => {
  const { STORAGE_KEY, PRIORITIES_CHANGED_EVENT } = await import('../src/lib/user-priorities.js');
  const map = new Map();
  globalThis.localStorage = {
    getItem: (k) => (map.has(k) ? map.get(k) : null),
    setItem: (k, v) => { map.set(k, String(v)); },
    removeItem: (k) => { map.delete(k); },
  };
  map.set(STORAGE_KEY, JSON.stringify([
    { position: 0, name: 'дорого', negativeName: 'не дорого', isActive: true },
    { position: 1, name: 'рискованно', negativeName: 'не рискованно', isActive: true },
  ]));

  const tasks = [makeTask('task-p0', 0)];
  const { container } = await makeScreen(tasks, { view: 'matrix' });
  assert.equal(findAllByClass(container, 'quad').length, 4);
  const beforeTitles = findAllByClass(container, 'quad-ico').map((q) => q.textContent);
  assert.match(beforeTitles[0], /дорого \+ рискованно/);

  // Смена категорий через localStorage + событие (как в настройках).
  map.set(STORAGE_KEY, JSON.stringify([
    { position: 0, name: 'срочно', negativeName: 'не срочно', isActive: true },
    { position: 1, name: 'важно', negativeName: 'не важно', isActive: true },
  ]));
  globalThis.dispatchEvent(new globalThis.CustomEvent(PRIORITIES_CHANGED_EVENT));

  const quads = findAllByClass(container, 'quad');
  assert.equal(quads.length, 4);
  const afterTitles = quads.map((q) => findByClass(q, 'quad-ico')?.textContent ?? '');
  // Дефолтные подписи (через MATRIX_QUADRANTS): матрица отрисовалась снова.
  assert.match(afterTitles[0], /срочно \+ важно/);
  // Задачи не потеряны: p0 → quadrant 0.
  const quad0 = quads.find((q) => q.attrs['data-quad'] === '0');
  assert.ok(findByClass(quad0, 'q-item'));

  map.delete(STORAGE_KEY);
  delete globalThis.localStorage;
});

test('CSS: .matrix-cta/.quad/.q-empty/.matrix используют CSS-переменные (тёмная тема)', async () => {
  const fs = await import('node:fs');
  const css = fs.readFileSync(new URL('../src/styles.css', import.meta.url), 'utf8');
  const selectors = ['.matrix-cta', '.quad', '.quad-h', '.q-empty', '.q-item'];
  for (const sel of selectors) {
    const re = new RegExp(sel.replace('.', '\\.') + '\\s*\\{');
    const match = css.match(re);
    assert.ok(match, `селектор ${sel} отсутствует в styles.css`);
    const block = css.slice(match.index, css.indexOf('}', match.index));
    assert.ok(block.includes('var(--'), `селектор ${sel} не использует CSS-переменные: ${block}`);
  }
});
