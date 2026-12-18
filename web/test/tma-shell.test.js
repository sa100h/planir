//! Испытания каркаса (web/src/tma.js): статус-строка убрана, диагностика —
//! в plannir.diag и консоли (dev-сборка), критические состояния — экранами из
//! components/states.js.
//!
//! Здесь проверяется весь сквозной путь запуска — bootstrapPage — на Node с
//! минимальной поддельной моделью DOM (та же, что в calendar.test.js). Настоящего
//! Telegram не требуется: SDK в Node честно отвечает «вне Telegram»
//! (isTMA() → false, launch parameters нет), и это именно та ветка, которая
//! испытывается: без initData показывается штатный экран состояния, а не строка
//! статуса. Секреты не требуются.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

const __dirname = dirname(fileURLToPath(import.meta.url));
const repoRoot = join(__dirname, '..');

// Импортируем ДО установки поддельного DOM: блок автостарта смотрит на `typeof
// document` и должен уйти в ничто (этот тест вызывает bootstrapPage() вручную).
const { bootstrapPage, diagLine } = await import('../src/tma.js');

// --- Минимальная модель DOM --------------------------------------------------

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
    if (!this.className.split(' ').includes(cls)) this.className = (this.className + ' ' + cls).trim();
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

  querySelector(selector) {
    return findIn(this, selector);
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

function findIn(root, selector) {
  // Поддерживаем только `#id` (каркас использует #app) и тег/className-селекторы.
  if (selector.startsWith('#')) {
    const id = selector.slice(1);
    if (root.id === id) return root;
    for (const child of root.childNodes) {
      const found = findIn(child, selector);
      if (found) return found;
    }
    return null;
  }
  if (selector.startsWith('.')) {
    const cls = selector.slice(1);
    if (root.className?.split(' ').includes(cls)) return root;
    for (const child of root.childNodes) {
      const found = findIn(child, selector);
      if (found) return found;
    }
    return null;
  }
  for (const child of root.childNodes) {
    if (child.tag === selector) return child;
    const found = findIn(child, selector);
    if (found) return found;
  }
  return null;
}

class TestDocument {
  constructor() {
    this.body = new TestNode('body');
    this.app = new TestNode('div');
    this.app.id = 'app';
    this.body.append(this.app);
  }

  createElement(tag) {
    return new TestNode(tag);
  }

  createTextNode(text) {
    return new TestNode('#text');
  }

  getElementById(id) {
    if (id === 'app') return this.app;
    return null;
  }

  querySelector(selector) {
    return findIn(this.body, selector);
  }
}

// --- Фикстуры ----------------------------------------------------------------

function installFakeEnv() {
  globalThis.window = globalThis;
  globalThis.location = { href: 'https://example.com/', search: '', reload() {} };
  globalThis.document = new TestDocument();
  globalThis.localStorage = {
    _data: new Map(),
    getItem(key) { return this._data.get(key) ?? null; },
    setItem(key, value) { this._data.set(key, String(value)); },
    removeItem(key) { this._data.delete(key); },
  };
  // Экран входа планирует цикл опроса setTimeout'ом — в тесте он неуместен
  // (постоянный цикл таймеров), поэтому нейтрализуем его.
  globalThis.setTimeout = () => 0;
  globalThis.clearTimeout = () => {};
}

// --- Сами испытания ──────────────────────────────────────────────────────────

test('каркас: index.html не содержит статус-строки и h1 «Планир»', () => {
  const html = readFileSync(join(repoRoot, 'index.html'), 'utf8');
  assert.equal(html.includes('id="app-status"'), false, 'нет элемента #app-status в каркасе');
  assert.equal(html.includes('<h1'), false, 'каркас не держит h1 (заголовки задают экраны)');
  assert.equal(html.includes('профиль получен'), false, 'нет текста статуса «профиль получен»');
});

test('каркас: строка диагностики не содержит сырых полей initData', () => {
  const line = diagLine({
    inTelegram: true,
    hasInitData: true,
    user: { username: 'ldar', firstName: 'Ildar', lastName: 'Safiullin' },
    consentAt: '2026-12-11T12:00:00Z',
  });
  assert.match(line, /Telegram: да/);
  assert.match(line, /initData: есть/);
  assert.match(line, /пользователь: Ildar Safiullin/);
  assert.equal(line.includes('initData'), true);
  assert.equal(line.includes('consentAt'), false, 'consentAt не уходит в строку диагностики');
});

test('каркас: размер diagLine не включает сырые данные', () => {
  const line = diagLine({ inTelegram: false, hasInitData: false, user: null, consentAt: null });
  assert.match(line, /Telegram: нет/);
  assert.match(line, /initData: нет/);
  assert.equal(line.includes('пользователь'), false);
});

test('запуск без Telegram SDK: экран входа (standalone), а не строка статуса', async () => {
  installFakeEnv();
  // Старт входа отвечает 201 и pending; таймеры опроса выключаем, чтобы
  // тест не нёс 2-секундный цикл опроса.
  globalThis.fetch = async (url) => {
    const path = String(url);
    if (path.endsWith('/auth/pwa/start')) {
      const body = { request_id: 'r1', code: '482913', deep_link: 'tg://bot', expires_in: 600, poll_interval: 2 };
      return {
        ok: true,
        status: 201,
        headers: new Headers({ 'content-type': 'application/json' }),
        json: async () => body,
        text: async () => JSON.stringify(body),
      };
    }
    const body = { status: 'pending' };
    return {
      ok: true,
      status: 200,
      headers: new Headers({ 'content-type': 'application/json' }),
      json: async () => body,
      text: async () => JSON.stringify(body),
    };
  };
  // bootstrapPage + дожидаемся одного прохода промиса старта входа.
  await bootstrapPage();
  await new Promise((resolve) => new Promise((r) => setImmediate(() => resolve())));

    const app = globalThis.document.querySelector('#app');
    assert.ok(app, 'каркас остался с узлом #app');
    assert.equal(app.querySelector('#app-status'), null, 'в разметке нет #app-status');

    const rendered = app.textContent;
    assert.match(rendered, /Планир/, 'без initData и токена в standalone показывается экран входа');
    assert.match(rendered, /Вход по коду из Telegram/, 'подзаголовок экрана входа');
    assert.match(rendered, /482 913/, 'код в формате «482 913»');
    assert.match(rendered, /Открыть бота в Telegram/);
    assert.equal(rendered.includes('профиль получен'), false, 'строки статуса нет');

  const diag = globalThis.plannir?.diag;
  assert.ok(diag, 'plannir.diag должен существовать после запуска');
  for (const field of ['inTelegram', 'mode', 'hasInitData', 'user', 'consentAt']) {
    assert.ok(field in diag, `plannir.diag должен содержать поле ${field}`);
  }
  assert.equal(diag.inTelegram, false);
  assert.equal(diag.mode, 'standalone');
  assert.equal(diag.hasInitData, false);
  assert.equal(diag.user, null);
  assert.equal(diag.consentAt, null);
});

test('запуск без initData: plannir.diag живёт после завершения bootstrapPage', async () => {
  installFakeEnv();
  await bootstrapPage();
  const diag = globalThis.plannir?.diag;
  assert.ok(diag);
  assert.deepEqual(Object.keys(diag).sort(), ['consentAt', 'hasInitData', 'inTelegram', 'mode', 'user']);
});
