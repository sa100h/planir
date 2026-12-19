//! Счётчики на иконках фильтров берут цифры у сервера (0.3.0-2).
//!
//! Регрессия дефекта: раньше `index.js` считал счётчики по `state.tasks` —
//! отфильтрованной странице (лимит 50) — и при 120 задачах счётчик показывал
//! 50 и менялся при переключении фильтра. Теперь панель читает агрегат
//! `GET /tasks/counts` (по всем задачам) и не меняется при переключении.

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
  setAttribute(name, value) {
    this.attrs[name] = String(value);
  }
  getAttribute(name) {
    return name in this.attrs ? this.attrs[name] : null;
  }
  addEventListener(type, handler) {
    (this.listeners[type] ??= []).push(handler);
  }
  dispatch(type, event = {}) {
    for (const handler of this.listeners[type] ?? []) {
      handler(event);
    }
  }
}

globalThis.document = {
  createElement: (tag) => new TestNode(tag),
};

function findAll(node, tag) {
  const out = [];
  for (const child of node.children) {
    if (child.tagName === tag) out.push(child);
    out.push(...findAll(child, tag));
  }
  return out;
}

function badges(container) {
  const found = {};
  for (const button of findAll(container, 'button')) {
    const filter = button.attrs['data-f'];
    if (!filter) continue;
    const counter = button.children.find((child) => child.className === 'b');
    found[filter] = counter ? counter.textContent : null;
  }
  return found;
}

async function waitFor(predicate, tries = 100) {
  for (let i = 0; i < tries; i++) {
    if (predicate()) return;
    await new Promise((resolve) => setTimeout(resolve, 2));
  }
  throw new Error('condition not met');
}

test('счётчики на иконках не меняются при переключении фильтра', async () => {
  // Страница — 2 задачи (лимит 50), агрегат — по всем 120.
  const client = {
    async get(path) {
      if (path === '/tasks') {
        return {
          tasks: [
            { id: 'task-1', title: 'Первая', status: 'todo', priority: 0, dueAt: null, dueHasTime: true, tags: [] },
            { id: 'task-2', title: 'Вторая', status: 'todo', priority: 2, dueAt: null, dueHasTime: true, tags: [] },
          ],
          cursor: null,
          hasMore: false,
        };
      }
      if (path === '/tasks/counts') {
        return { all: 120, done: 2, p0: 29, p1: 29, p2: 30, p3: 30 };
      }
      throw new Error(`unexpected path: ${path}`);
    },
  };

  // Импортируем экран только после установки document.
  const { createBacklogScreen } = await import('../src/screens/backlog/index.js');
  const container = new TestNode('main');
  const screen = createBacklogScreen({ client, container });

  await screen.mount();

  await waitFor(() => badges(container).all === '120');

  assert.deepEqual(badges(container), {
    all: '120',
    done: '2',
    '0': '29',
    '1': '29',
    '2': '30',
    '3': '30',
  });

  // Переключаем фильтр — цифры обязаны остаться прежними.
  const p0Button = findAll(container, 'button').find((button) => button.attrs['data-f'] === '0');
  assert.ok(p0Button, 'кнопка P0 присутствует');
  p0Button.dispatch('click');

  // Дождёмся перерисовки после смены фильтра (кнопка получила active-класс).
  await waitFor(() => {
    const active = findAll(container, 'button').find((button) => button.attrs['data-f'] === '0');
    return active && active.className.split(' ').includes('active');
  });

  assert.deepEqual(badges(container), {
    all: '120',
    done: '2',
    '0': '29',
    '1': '29',
    '2': '30',
    '3': '30',
  });

  // Переключаем обратно на «все» — те же цифры.
  const allButton = findAll(container, 'button').find((button) => button.attrs['data-f'] === 'all');
  allButton.dispatch('click');
  await waitFor(() => {
    const active = findAll(container, 'button').find((button) => button.attrs['data-f'] === 'all');
    return active && active.className.split(' ').includes('active');
  });

  assert.deepEqual(badges(container), {
    all: '120',
    done: '2',
    '0': '29',
    '1': '29',
    '2': '30',
    '3': '30',
  });
});
