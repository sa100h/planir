//! Испытания экрана «Мои заявки» (0.5.0-3).
//!
//! Часть 1 — чистые функции list.js: форматирование даты.
//! Часть 2 — контроллер на подменённом клиенте API: рендер списка, статусы,
//! тип-бейджи, раскрытие строки, миниатюра скриншота, пусто, ошибка, повтор.

import { test, beforeEach } from 'node:test';
import assert from 'node:assert/strict';

import {
  createFeedbackListScreen,
  formatDayMonth,
} from '../src/screens/feedback/list.js';

// ────────────────────────────────────────────────────────────────────────────
// Подменённый DOM.
// ────────────────────────────────────────────────────────────────────────────

class TestNode {
  constructor(tag) {
    this.tagName = String(tag).toLowerCase();
    this.className = '';
    this.classList = {
      add: (cls) => {
        const set = new Set(this.className.split(/\s+/).filter(Boolean));
        set.add(cls);
        this.className = [...set].join(' ');
      },
      remove: (cls) => {
        this.className = this.className.split(/\s+/).filter((c) => c !== cls).join(' ');
      },
      contains: (cls) => this.className.split(/\s+/).includes(cls),
    };
    this.attributes = new Map();
    this.children = [];
    this.listeners = new Map();
    this._text = '';
    this.textContent = '';
  }

  get textContent() {
    return this._text;
  }
  set textContent(value) {
    this._text = String(value ?? '');
    this.children = [];
  }

  setAttribute(name, value) {
    this.attributes.set(name, String(value));
  }
  getAttribute(name) {
    return this.attributes.get(name) ?? null;
  }
  addEventListener(type, handler) {
    const list = this.listeners.get(type) ?? [];
    list.push(handler);
    this.listeners.set(type, list);
  }
  append(child) {
    if (!child) {
      return;
    }
    this.children.push(child);
  }
  removeChild(child) {
    const index = this.children.indexOf(child);
    if (index >= 0) {
      this.children.splice(index, 1);
    }
  }
  get firstChild() {
    return this.children[0] ?? null;
  }
  querySelector(selector) {
    const tag = selector.replace(/^\./, '');
    const nodes = this.descendants();
    return nodes.find((node) => node.className.split(/\s+/).includes(tag)) ?? null;
  }
  descendants() {
    const out = [];
    const walk = (node) => {
      for (const child of node.children ?? []) {
        out.push(child);
        walk(child);
      }
    };
    walk(this);
    return out;
  }
  find(predicate, root = this) {
    if (predicate(root)) {
      return root;
    }
    for (const child of root.children ?? []) {
      const found = this.find(predicate, child);
      if (found) {
        return found;
      }
    }
    return null;
  }
  findByRole(role) {
    return this.find((node) => node.attributes?.get('data-role') === role);
  }
  async trigger(type, event = {}) {
    const handlers = this.listeners.get(type) ?? [];
    await Promise.all(handlers.map((fn) => fn.call(this, event)));
  }
}

function setupFakeDom() {
  const fakeDocument = {
    createElement: (tag) => new TestNode(tag),
  };
  globalThis.document = fakeDocument;
}

const ITEMS = [
  { id: 'f1', kind: 'bug', title: 'Кнопка меню не открывается', body: 'Подробное описание ошибки.', status: 'new', created_at: '2026-12-10T09:00:00Z', has_screenshot: false },
  { id: 'f2', kind: 'ux', title: 'Много кликов до настроек', body: 'Хочу доступ быстрее.', status: 'done', created_at: '2026-12-11T10:00:00Z', has_screenshot: true },
  { id: 'f3', kind: 'feature', title: 'Экспорт в PDF', body: '', status: 'rejected', created_at: '2026-12-12T11:00:00Z', has_screenshot: false },
];

function mockClient(overrides = {}) {
  return {
    getMyFeedback: async () => ({ total: ITEMS.length, items: ITEMS }),
    getMyFeedbackScreenshot: async () => ({ __blob: true }),
    ...overrides,
  };
}

function mountOptions(client, overrides = {}) {
  return {
    client,
    mountNode: new TestNode('div'),
    onBack: () => {},
    ...overrides,
  };
}

beforeEach(() => {
  setupFakeDom();
  globalThis.URL = { createObjectURL: (blob) => `blob:fake-${Math.random().toString(36).slice(2)}` };
});

// ────────────────────────────────────────────────────────────────────────────
// Часть 1 — чистые функции.
// ────────────────────────────────────────────────────────────────────────────

test('formatDayMonth отдаёт dd.mm', () => {
  assert.equal(formatDayMonth('2026-12-01T08:00:00Z'), '01.12');
  assert.equal(formatDayMonth('2026-12-25T23:00:00Z'), '25.12');
  assert.equal(formatDayMonth('garbage'), '');
  assert.equal(formatDayMonth(''), '');
  assert.equal(formatDayMonth(null), '');
});

// ────────────────────────────────────────────────────────────────────────────
// Часть 2 — контроллер.
// ────────────────────────────────────────────────────────────────────────────

test('рендер: список с бейджами типа и статуса, дата dd.mm', async () => {
  const options = mountOptions(mockClient());
  const screen = createFeedbackListScreen(options);
  await screen.mount();

  const root = options.mountNode;
  assert.ok(root.findByRole('back'), 'back button');
  const rows = root.descendants().filter((node) => node.attributes?.get('data-role') === 'row');
  assert.equal(rows.length, 3);

  const first = rows.find((node) => node.getAttribute('data-id') === 'f1');
  assert.ok(first.querySelector('.fb-list-date')?.textContent.match(/^\d{2}\.\d{2}$/), 'date dd.mm');
  const kindBadge = first.find((node) => node.attributes?.get('data-role') === 'kind-badge');
  assert.equal(kindBadge?.textContent, 'Не работает');
  const statusBadge = first.find((node) => node.attributes?.get('data-role') === 'status-badge');
  assert.equal(statusBadge?.textContent, 'Новая');
  assert.match(statusBadge?.className ?? '', /fb-status-accent/);
});

test('рендер: цветовые статусы (done → зелёный, rejected → приглушённый)', async () => {
  const options = mountOptions(mockClient());
  const screen = createFeedbackListScreen(options);
  await screen.mount();

  const rows = options.mountNode.descendants().filter((node) => node.attributes?.get('data-role') === 'row');
  const done = rows.find((node) => node.getAttribute('data-id') === 'f2');
  const rejected = rows.find((node) => node.getAttribute('data-id') === 'f3');
  assert.match(done.find((node) => node.attributes?.get('data-role') === 'status-badge')?.className ?? '', /fb-status-done/);
  assert.match(rejected.find((node) => node.attributes?.get('data-role') === 'status-badge')?.className ?? '', /fb-status-muted/);
});

test('раскрытие строки: описание видно, aria-expanded переключается', async () => {
  const options = mountOptions(mockClient());
  const screen = createFeedbackListScreen(options);
  await screen.mount();

  const row = options.mountNode.descendants().find((node) => node.getAttribute && node.getAttribute('data-role') === 'row' && node.getAttribute('data-id') === 'f1');
  assert.ok(row);
  const before = options.mountNode.descendants().filter((node) => node.attributes?.get('data-role') === 'details');
  assert.equal(before.length, 0);

  await row.trigger('click');
  const after = options.mountNode.descendants().filter((node) => node.attributes?.get('data-role') === 'details');
  assert.equal(after.length, 1);
  const text = after[0].descendants().find((node) => node.className?.includes('fb-list-body-text'));
  assert.match(text?.textContent ?? '', /Подробное описание/);

  await row.trigger('click');
  const collapsed = options.mountNode.descendants().filter((node) => node.attributes?.get('data-role') === 'details');
  assert.equal(collapsed.length, 0);
});

test('раскрытие строки запрашивает миниатюру скриншота', async () => {
  let calls = 0;
  const client = mockClient({
    getMyFeedbackScreenshot: async () => {
      calls += 1;
      return { __blob: true };
    },
  });
  const options = mountOptions(client);
  const screen = createFeedbackListScreen(options);
  await screen.mount();

  const row = options.mountNode.descendants().find((node) => node.getAttribute && node.getAttribute('data-role') === 'row' && node.getAttribute('data-id') === 'f2');
  await row.trigger('click');
  assert.equal(calls, 1);

  // Ждём завершения обещания миниатюры.
  for (let i = 0; i < 10; i += 1) {
    await new Promise((resolve) => setTimeout(resolve, 5));
  }
  const thumb = options.mountNode.descendants().find((node) => node.attributes?.get('data-role') === 'thumb');
  assert.ok(thumb, 'thumbnail rendered');
  assert.ok(String(thumb.getAttribute('src') ?? '').startsWith('blob:'), 'blob src');
});

test('пустое состояние: «Вы ещё не отправляли заявок»', async () => {
  const options = mountOptions(mockClient({
    getMyFeedback: async () => ({ total: 0, items: [] }),
  }));
  const screen = createFeedbackListScreen(options);
  await screen.mount();

  const root = options.mountNode;
  assert.ok(root.find((node) => String(node.textContent ?? '').includes('Вы ещё не отправляли заявок')), 'empty title');
});

test('ошибка: показывает «Повторить», повтор перезагружает список', async () => {
  let attempts = 0;
  const options = mountOptions(mockClient({
    getMyFeedback: async () => {
      attempts += 1;
      if (attempts === 1) {
        throw new Error('boom');
      }
      return { total: 1, items: [{ id: 'f1', kind: 'bug', title: 'T', body: '', status: 'new', created_at: '2026-12-10T09:00:00Z', has_screenshot: false }] };
    },
  }));
  const screen = createFeedbackListScreen(options);
  await screen.mount();

  const root = options.mountNode;
  assert.ok(root.find((node) => String(node.textContent ?? '').includes('Не удалось показать заявки')), 'error title');

  const retry = root.find((node) => node.tagName === 'button' && String(node.textContent ?? '').includes('Повторить'));
  assert.ok(retry, 'retry button rendered');
  await retry.trigger('click');
  // Повторный вызов асинхронен — даём ему шанс завершиться.
  for (let i = 0; i < 10; i += 1) {
    await new Promise((resolve) => setTimeout(resolve, 5));
  }
  assert.ok(attempts >= 2, 'retry calls the API again');
});

test('кнопка «Новая заявка» вызывает onNew', async () => {
  let calls = 0;
  const options = mountOptions(mockClient(), {
    onNew: () => { calls += 1; },
  });
  const screen = createFeedbackListScreen(options);
  await screen.mount();

  const root = options.mountNode;
  const newBtn = root.find((node) => node.attributes?.get('data-role') === 'new-ticket');
  assert.ok(newBtn, 'new-ticket button rendered');
  assert.equal(newBtn.textContent, 'Новая заявка');
  await newBtn.trigger('click');
  assert.equal(calls, 1);
});

test('пустое состояние тоже предлагает «Новая заявка»', async () => {
  let calls = 0;
  const options = mountOptions(mockClient({
    getMyFeedback: async () => ({ total: 0, items: [] }),
  }), {
    onNew: () => { calls += 1; },
  });
  const screen = createFeedbackListScreen(options);
  await screen.mount();

  const root = options.mountNode;
  const newBtn = root.find((node) => node.attributes?.get('data-role') === 'new-ticket');
  assert.ok(newBtn, 'new-ticket button rendered in empty state');
  await newBtn.trigger('click');
  assert.equal(calls, 1);
});
