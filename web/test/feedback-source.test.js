//! Испытания B1: автоконтекст «Обратная связь» (§2.2/§4) — экран-источник
//! должен сохраняться от навигации через show() до freshState()/POST.
//!
//! Проходит через РЕАЛЬНЫЙ bootstrapPage() и реальный show() — без шпионов:
//! открывает экран X, вызывает show('feedback'), заполняет форму и отправляет
//! её; затем проверяет, что POST /api/v1/feedback нести screen=X, context.screen
//! =X и context.route="#X". Та же проверка повторяет вход из самого feedback.
//!
//! Fake DOM/Telegram-окружение — те же приёмы, что в tma-shell.test.js, но
//! location несёт полный initData (файл не импортируется до установки).

import { test } from 'node:test';
import assert from 'node:assert/strict';

// Импортируем ДО установки поддельного DOM: блок автостарта смотрит на
// `typeof document` и должен уйти в ничто (bootstrap вызываем вручную).
const { bootstrapPage } = await import('../src/tma.js');

// --- Минимальная модель DOM ────────────────────────────────────────────────

class TestNode {
  constructor(tag) {
    this.tag = tag;
    this.className = '';
    this.attributes = new Map();
    this.listeners = new Map();
    this.childNodes = [];
    this._text = null;
    this._value = null;
    this.parentNode = null;
    this.style = {};
    this.checked = false;
    this.disabled = false;
  }

  get firstChild() {
    return this.childNodes[0] ?? null;
  }

  focus() {}

  blur() {}

  click() {
    this.fire('click');
  }

  get innerHTML() {
    return this.textContent;
  }

  set innerHTML(value) {
    this.textContent = value;
  }

  get classList() {
    const self = this;
    return {
      add: (cls) => self.addClass(cls),
      remove: (cls) => self.removeClass(cls),
      contains: (cls) => self.className.split(' ').includes(cls),
      toggle: (cls, force) => self.toggleClass(cls, force),
    };
  }

  addClass(cls) {
    if (!this.className.split(' ').includes(cls)) this.className = (this.className + ' ' + cls).trim();
  }

  removeClass(cls) {
    this.className = this.className.split(' ').filter((c) => c !== cls).join(' ');
  }

  toggleClass(cls, force) {
    const has = this.className.split(' ').includes(cls);
    const want = force === undefined ? !has : force;
    if (want && !has) this.addClass(cls);
    if (!want && has) this.removeClass(cls);
    return want;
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

  fire(type, event = {}) {
    const handlers = this.listeners.get(type) ?? [];
    for (const handler of handlers) {
      handler(event);
    }
  }

  querySelector(selector) {
    return findNode(this, selector);
  }

  get textContent() {
    let out = this._text ?? '';
    for (const child of this.childNodes) out += child.textContent;
    return out;
  }

  set textContent(value) {
    this._text = String(value);
    this.childNodes = [];
  }

  get value() {
    return this._value;
  }

  set value(v) {
    this._value = String(v);
  }
}

function findNode(root, selector) {
  if (selector.startsWith('#')) {
    const id = selector.slice(1);
    if (root.id === id) return root;
  } else if (selector.startsWith('[')) {
    const match = selector.match(/^\[([\w-]+)="([^"]+)"\]$/);
    if (match && root.attributes?.get?.(match[1]) === match[2]) return root;
  } else if (selector.startsWith('.')) {
    const cls = selector.slice(1);
    if (root.className?.split(' ').includes(cls)) return root;
  } else if (root.tag === selector) {
    return root;
  }
  for (const child of root.childNodes ?? []) {
    const found = findNode(child, selector);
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
    const node = new TestNode('#text');
    node._text = String(text);
    return node;
  }

  getElementById(id) {
    if (id === 'app') return this.app;
    return findNode(this.body, `#${id}`);
  }

  querySelector(selector) {
    return findNode(this.body, selector);
  }
}

function flush(ms = 20) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

const RAW_INIT_DATA =
  'auth_date=1760000000&hash=abc123test&signature=def456test&user={"id":123,"first_name":"Ildar","last_name":"Safiullin","username":"ldar"}';

function buildHref(raw) {
  const params = new URLSearchParams();
  params.set('tgWebAppPlatform', 'tdesktop');
  params.set('tgWebAppVersion', '6.0');
  params.set('tgWebAppData', raw);
  return `https://example.com/?${params.toString()}`;
}

const fetchCalls = [];

function jsonResponse(body, status = 200) {
  return {
    ok: status >= 200 && status < 300,
    status,
    json: async () => body,
    text: async () => JSON.stringify(body),
    headers: new Headers(),
  };
}

function installFakeEnv() {
  const href = buildHref(RAW_INIT_DATA);
  globalThis.window = globalThis;
globalThis.addEventListener = () => {};
globalThis.removeEventListener = () => {};
globalThis.localStorage = { getItem: () => null, setItem: () => {}, removeItem: () => {}, clear: () => {} };
globalThis.sessionStorage = globalThis.localStorage;
globalThis.TelegramWebviewProxy = { postEvent: () => {} };
  globalThis.location = { href, search: `?${new URLSearchParams(href.split('?')[1]).toString()}`, origin: 'https://example.com', reload() {} };
  globalThis.document = new TestDocument();
  globalThis.localStorage = {
    _data: new Map(),
    getItem(key) { return this._data.get(key) ?? null; },
    setItem(key, value) { this._data.set(key, String(value)); },
    removeItem(key) { this._data.delete(key); },
  };
  globalThis.innerWidth = 390;
  globalThis.innerHeight = 844;
  globalThis.devicePixelRatio = 2;
  globalThis.fetch = async (url, opts = {}) => {
    const text = String(url);
    const method = String(opts?.method ?? 'GET').toUpperCase();
    const body = opts?.body;
    if (text.includes('/feedback') && method === 'POST' && body instanceof FormData) {
      fetchCalls.push({ url: text, method, body });
      return jsonResponse({ id: '1234567890abcdef', shortId: '12345678' });
    }
    if (text.includes('/auth/whoami') && method === 'POST') {
      return jsonResponse({ consentAt: new Date().toISOString() });
    }
    if (text.includes('/tasks/counts')) {
      return jsonResponse({ all: 0, done: 0, p0: 0, p1: 0, p2: 0, p3: 0 });
    }
    if (text.includes('/tasks')) {
      return jsonResponse({ tasks: [], hasMore: false, nextCursor: null });
    }
    if (text.includes('/categories')) {
      return jsonResponse([]);
    }
    if (text.includes('/me')) {
      return jsonResponse({
        id: 'u1',
        firstName: 'Ildar',
        lastName: 'Safiullin',
        username: 'ldar',
        notifyEnabled: true,
        reminderOffsetMin: 30,
      });
    }
    return jsonResponse({});
  };
  return { href };
}

function app() {
  return globalThis.document.querySelector('#app');
}

function resetBody() {
  const a = app();
  if (a) {
    while (a.firstChild) a.removeChild(a.firstChild);
  }
}

function fillAndSubmit(appNode, kind = 'bug') {
  // Тип — клик по сегменту (render() пересоберёт экран!)
  let screenRoot = appNode.querySelector('.screen');
  const kindButtons = findAllByAttr(screenRoot, 'data-role', 'set-kind');
  const target = kindButtons.find((b) => b.attributes.get('data-value') === kind);
  assert.ok(target, 'кнопка типа заявки найдена');
  target.fire('click');

  // Рендер заменил экран — перечитываем корень
  screenRoot = appNode.querySelector('.screen');

  // Заголовок
  const titleInput = screenRoot.querySelector('[data-role="title"]');
  titleInput.value = 'Заголовок для B1 теста';
  titleInput.fire('input', { target: titleInput });

  // Описание
  const bodyInput = screenRoot.querySelector('[data-role="body"]');
  bodyInput.value = 'Описание для B1 теста — достаточно длинное.';
  bodyInput.fire('input', { target: bodyInput });

  // Отправить
  screenRoot = appNode.querySelector('.screen');
  const submit = screenRoot.querySelector('[data-role="submit"]');
  submit.fire('click');
}

function findAllByAttr(root, attr, value) {
  const out = [];
  walk(root, (node) => {
    if (node.attributes?.get?.(attr) === value) out.push(node);
  });
  return out;
}

function findByAttr(root, attr, value) {
  const found = findAllByAttr(root, attr, value);
  return found[0] ?? null;
}

function walk(root, visit) {
  visit(root);
  for (const child of root.childNodes ?? []) walk(child, visit);
}

function lastPost() {
  return fetchCalls[fetchCalls.length - 1] ?? null;
}

async function flushUntilSubmitted(timeoutMs = 2000) {
  for (let i = 0; i < timeoutMs / 25; i += 1) {
    await flush(25);
    // Опрос: появились записи POST? (fetch — синхронный mock; отправка
    // асинхронна). Достаточно проверить, что fetch был вызван.
    if (fetchCalls.length > 0) return true;
  }
  return false;
}

test('B1: исходный экран переживает show(\'feedback\') → freshState/context/POST', async () => {
  installFakeEnv();
  await bootstrapPage();
  const plannir = globalThis.plannir;
  assert.ok(plannir, 'bootstrapPage должен установить plannir');
  assert.equal(typeof plannir.show, 'function');

  const sources = [
    ['backlog', 'backlog'],
    ['settings', 'settings'],
    ['voice', 'voice'],
    ['create', 'create'],
  ];

  for (const [source, expected] of sources) {
    fetchCalls.length = 0;
    await plannir.show(source);
    await flush(30);
    await plannir.show('feedback');
    await flush(50);

    assert.equal(
      globalThis.plannir.screens?.feedback?.getState?.()?.screen,
      expected,
      `state.screen (автоконтекст) = ${expected} из ${source}`,
    );

    const appNode = app();
    assert.ok(appNode, 'каркас смонтирован в #app');
    const screenRoot = appNode.querySelector('.screen');
    assert.ok(screenRoot, 'экран feedback смонтирован');

    fillAndSubmit(appNode);
    const ok = await flushUntilSubmitted(3000);
    assert.ok(ok, 'POST /api/v1/feedback должен быть вызван');

    const post = lastPost();
    assert.equal(post.method, 'POST');
    const fd = post.body;
    assert.equal(fd.get('screen'), expected, `POST screen = ${expected} (из ${source})`);
    const context = JSON.parse(fd.get('context'));
    assert.equal(context.screen, expected, `context.screen = ${expected} (из ${source})`);
    assert.equal(context.route, `#${expected}`, `context.route = #${expected} (из ${source})`);
  }

  // Повторный вход из самого feedback — источник остаётся 'feedback'.
  fetchCalls.length = 0;
  await plannir.show('feedback');
  await flush(50);
  assert.equal(
    globalThis.plannir.screens?.feedback?.getState?.()?.screen,
    'feedback',
    'повторный вход из feedback → источник feedback',
  );

  const appNode = app();
  const screenRoot = appNode.querySelector('.screen');
  fillAndSubmit(appNode);
  const ok = await flushUntilSubmitted(3000);
  assert.ok(ok, 'POST должен быть вызван при повторном входе из feedback');
  const post = lastPost();
  const fd = post.body;
  assert.equal(fd.get('screen'), 'feedback', 'POST screen = feedback (повторный вход)');
  const context = JSON.parse(fd.get('context'));
  assert.equal(context.screen, 'feedback');
  assert.equal(context.route, '#feedback');
});
