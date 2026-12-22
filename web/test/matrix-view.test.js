//! Переключатель видов экрана «Задачи» и сетка «Матрица» (0.3.0-3).
//!
//! Регрессия дефекта: раньше `setView` был объявлен дважды в возвращаемом
//! объекте экрана, и «Матрица» превращалась в «Список» (ближний ключ победил).
//! Теперь — единая функция с единым списком допустимых видов `VIEW_IDS`.

import { test } from 'node:test';
import assert from 'node:assert/strict';

// Минимальный DOM: `document.createElement` + тестовые узлы с слушателями.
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
    // Поддержка только простых селекторов вида '.class' и 'input.search-input'.
    const match = selector.match(/^(?:([a-z-]+)\.)?(?:\.([a-z-]+))$/i);
    if (!match) return null;
    const tag = match[1] ?? null;
    const cls = match[2];
    return findByClass(this, cls, tag);
  }
  replaceChild(newChild, oldChild) {
    const index = this.children.indexOf(oldChild);
    if (index >= 0) {
      this.children[index] = newChild;
    }
    newChild.parentNode = this;
    oldChild.parentNode = null;
    return oldChild;
  }
  get firstChild() {
    return this.children[0] ?? null;
  }
}

function findByClass(node, cls, tag = null) {
  if (node.tagName === 'TEXT_NODE') return null;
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

function findAllByAttr(node, attr, value, out = []) {
  if (node.attrs && node.attrs[attr] === value) out.push(node);
  for (const child of node.children ?? []) findAllByAttr(child, attr, value, out);
  return out;
}

globalThis.document = {
  createElement: (tag) => new TestNode(tag),
};

function makeTask(id, priority) {
  return {
    id,
    title: `Задача ${id}`,
    status: 'todo',
    priority,
    dueAt: null,
    dueHasTime: true,
    tags: [],
  };
}

function makeClient(tasks) {
  return {
    async get(path) {
      if (path === '/tasks') {
        return { tasks, cursor: null, hasMore: false };
      }
      if (path === '/tasks/counts') {
        return { all: tasks.length, done: 0, p0: 1, p1: 1, p2: 1, p3: 1 };
      }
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

test('setView: matrix → matrix; gantt/cal → свои; unknown → list', async () => {
  const { screen } = await makeScreen([]);

  screen.setView('matrix');
  assert.equal(screen.view, 'matrix');

  screen.setView('gantt');
  assert.equal(screen.view, 'gantt');

  screen.setView('cal');
  assert.equal(screen.view, 'cal');

  screen.setView('unknown');
  assert.equal(screen.view, 'list');
});

test('сетка матрицы: 4 задачи P0..P3 → по одной в каждом квадранте, счётчики = 1', async () => {
  const tasks = [0, 1, 2, 3].map((p) => makeTask(`task-p${p}`, p));
  const { screen, container } = await makeScreen(tasks, { view: 'matrix' });
  assert.equal(screen.view, 'matrix');

  const quads = findAllByClass(container, 'quad');
  assert.equal(quads.length, 4);

  for (const quad of quads) {
    const cnt = findByClass(quad, 'quad-cnt');
    assert.equal(cnt?.textContent, '1');
    const items = findAllByClass(quad, 'q-item');
    assert.equal(items.length, 1);
  }

  // Каждая задача в своём квадранте (data-quad 0..3 ↔ priority 0..3).
  for (const quad of quads) {
    const id = quad.attrs['data-quad'];
    assert.ok(['0', '1', '2', '3'].includes(id), `неизвестный квадрант: ${id}`);
    const card = findByClass(quad, 'q-item');
    assert.ok(card, `квадрант ${id}: нет карточки задачи`);
    const taskId = card.attrs['data-task-id'];
    assert.equal(taskId, `task-p${id}`);
  }
});

test('пустой квадрант показывает заглушку, а не пустой блок', async () => {
  const tasks = [makeTask('only-p0', 0)];
  const { container } = await makeScreen(tasks, { view: 'matrix' });

  const quads = findAllByClass(container, 'quad');
  assert.equal(quads.length, 4);

  const quad0 = quads.find((quad) => quad.attrs['data-quad'] === '0');
  assert.equal(findByClass(quad0, 'q-empty'), null);

  for (const id of ['1', '2', '3']) {
    const quad = quads.find((quad) => quad.attrs['data-quad'] === id);
    const empty = findByClass(quad, 'q-empty');
    assert.ok(empty, `квадрант ${id}: заглушка отсутствует`);
    assert.match(empty.textContent, /нет задач в категории/);
    const cnt = findByClass(quad, 'quad-cnt');
    assert.equal(cnt?.textContent, '0');
  }
});

test('по обратному переключению список и календарь рендерятся без регрессии', async () => {
  const { screen, container } = await makeScreen([makeTask('t1', 2)], { view: 'matrix' });
  assert.equal(findAllByClass(container, 'matrix').length, 1);

  screen.setView('list');
  assert.equal(screen.view, 'list');
  assert.equal(findAllByClass(container, 'task-list').length, 1);

  screen.setView('cal');
  assert.equal(screen.view, 'cal');
  assert.ok(findAllByClass(container, 'matrix').length === 0);
});

test('nav.js VIEWS id-м совпадают с VIEW_IDS из экрана (кнопка «Матрица» ведёт в setView)', async () => {
  const { VIEWS } = await import('../src/components/nav.js');
  const { VIEW_IDS } = await import('../src/screens/backlog/index.js');
  assert.deepEqual([...VIEWS.map((v) => v.id)].sort(), [...VIEW_IDS].sort());
});

// --- Пользовательские приоритеты: заголовки квадрантов ────────────────────────

test('матрица: пользовательские категории → заголовки квадрантов из них', async () => {
  const { STORAGE_KEY } = await import('../src/lib/user-priorities.js');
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
  const quads = findAllByClass(container, 'quad');
  assert.equal(quads.length, 4);
  const titles = quads.map((q) => findByClass(q, 'quad-ico')?.textContent?.replace(/\s+/g, ' ').trim() ?? '');
  assert.match(titles[0], /дорого \+ рискованно/);
  assert.match(titles[1], /рискованно, не дорого/);
  assert.match(titles[2], /дорого, не рискованно/);
  assert.match(titles[3], /не дорого \+ не рискованно/);

  map.delete(STORAGE_KEY);
  delete globalThis.localStorage;
});
