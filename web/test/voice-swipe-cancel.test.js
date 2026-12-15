// Регресс: свайп влево по кнопке «+» отменяет запись — НЕ открывает экран
// создания задачи (0.4.3).
//
// Путь, который ловим: жест (свайп влево) → отмена → нативный click по кнопке
// «+». На стейл-коде нативный click срабатывает после свайпа и открывает экран
// создания (dock onAdd → show('create')); после правки он должен быть заглушен
// жестом (capture-listener на .add-cell), и экран создания не открывается.
//
// Зафиксировано также:
// - обычный тап по «+» открывает экран создания (тап → onText → onCreate) ровно
//   один раз и не оставляет после себя нативный click (двойное открытие);
// - отмена не отправляет ничего: ни загрузки записи, ни задачи, ни карточки
//   создания в экране «Голос».

import test from 'node:test';
import assert from 'node:assert/strict';
import { mock } from 'node:test';

import { attachAddGesture, HOLD_MS } from '../src/components/add-gesture.js';
import { createDock } from '../src/components/nav.js';
import { createVoiceScreen } from '../src/screens/voice/index.js';

// --- Минимальная модель DOM (как в components.test.js / add-gesture.test.js) ---
class TestNode {
  constructor(tag) {
    this.tag = tag;
    this.className = '';
    this.attributes = new Map();
    this.childNodes = [];
    this._text = null;
    this.listeners = new Map(); // type -> [{ handler, capture }]
    this.parentElement = null;
    this.style = {};
  }
  get firstChild() {
    return this.childNodes[0] ?? null;
  }
  append(...nodes) {
    for (const node of nodes) {
      if (node) {
        node.parentElement = this;
        this.childNodes.push(node);
      }
    }
    return this;
  }
  removeChild(child) {
    const i = this.childNodes.indexOf(child);
    if (i !== -1) this.childNodes.splice(i, 1);
    child.parentElement = null;
    return child;
  }
  replaceChildren(...nodes) {
    this._text = null;
    this.childNodes = [];
    this.append(...nodes);
  }
  setAttribute(name, value) { this.attributes.set(name, String(value)); }
  getAttribute(name) { return this.attributes.get(name); }
  addEventListener(type, handler, options = {}) {
    const list = this.listeners.get(type) ?? [];
    list.push({ handler, capture: Boolean(options?.capture) });
    this.listeners.set(type, list);
  }
  removeEventListener(type, handler) {
    const list = (this.listeners.get(type) ?? []).filter((e) => e.handler !== handler);
    this.listeners.set(type, list);
  }
  setPointerCapture() {}
  releasePointerCapture() {}
  get classList() {
    const self = this;
    return {
      add: (c) => { if (!self.className.split(' ').includes(c)) self.className = `${self.className} ${c}`.trim(); },
      remove: (c) => { self.className = self.className.split(' ').filter((x) => x !== c).join(' '); },
      contains: (c) => self.className.split(' ').includes(c),
      has: (c) => self.className.split(' ').includes(c),
    };
  }
  querySelector(sel) {
    const match = (node) => {
      if (!node || node.tag === '#text') return null;
      if (sel.startsWith('.')) {
        const want = sel.slice(1);
        return (node.className ?? '').split(' ').includes(want) ? node : null;
      }
      const attrMatch = sel.match(/^\[([a-zA-Z-]+)="([^"]+)"\]$/);
      if (attrMatch) {
        return node.getAttribute(attrMatch[1]) === attrMatch[2] ? node : null;
      }
      return node.tag === sel ? node : null;
    };
    const visit = (node) => {
      const hit = match(node);
      if (hit) return hit;
      for (const child of node.childNodes ?? []) {
        const found = visit(child);
        if (found) return found;
      }
      return null;
    };
    return visit(this);
  }
  set textContent(value) {
    this._text = String(value);
    this.childNodes = [];
  }
  get textContent() {
    let out = this._text ?? '';
    for (const child of this.childNodes ?? []) out += child.textContent;
    return out;
  }
  // --- события (как в браузере: capture → target → bubble) ---
  dispatch(type, event = {}) {
    const path = [];
    let node = this;
    while (node) { path.unshift(node); node = node.parentElement ?? node.parentNode; }
    const evt = {
      type,
      clientX: 200,
      clientY: 300,
      pointerId: 1,
      _stopped: false,
      preventDefault() {},
      stopPropagation() { evt._stopped = true; },
      stopImmediatePropagation() { evt._stopped = true; },
      ...event,
    };
    // capture: корень → родитель цели
    for (let i = 0; i < path.length - 1; i++) {
      for (const { handler, capture } of path[i].listeners.get(type) ?? []) {
        if (!capture) continue;
        handler(evt);
        if (evt._stopped) return;
      }
    }
    // цель: все слушатели (захватные и обычные) в порядке регистрации
    for (const { handler } of this.listeners.get(type) ?? []) {
      handler(evt);
      if (evt._stopped) return;
    }
    // bubble: родитель цели → корень
    for (let i = path.length - 2; i >= 0; i--) {
      for (const { handler, capture } of path[i].listeners.get(type) ?? []) {
        if (capture) continue;
        handler(evt);
        if (evt._stopped) return;
      }
    }
  }
}

globalThis.document ??= {
  createElement: (tag) => new TestNode(tag),
  createElementNS: (_ns, tag) => new TestNode(tag),
};

function makeButton() {
  const cell = new TestNode('div');
  cell.className = 'add-cell';
  const caption = new TestNode('span');
  caption.className = 'add-caption';
  caption.textContent = '';
  cell.append(caption);
  const btn = new TestNode('button');
  btn.className = 'sq-btn sq-add';
  btn.setAttribute('data-role', 'add');
  cell.append(btn);
  btn.setAttribute('data-role', 'add');
  return { btn, cell, caption };
}

function flush() {
  return new Promise((resolve) => setImmediate(resolve));
}

function installFakeMedia() {
  const origNav = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  const origMR = Object.getOwnPropertyDescriptor(globalThis, 'MediaRecorder');
  const origRAF = Object.getOwnPropertyDescriptor(globalThis, 'requestAnimationFrame');
  const state = { getUserMediaCalls: 0, stopCalls: 0 };
  Object.defineProperty(globalThis, 'navigator', {
    value: {
      mediaDevices: {
        getUserMedia: async () => {
          state.getUserMediaCalls++;
          return { getTracks: () => [{ stop() {} }] };
        },
      },
      vibrate() {},
    },
    configurable: true,
    writable: true,
  });
  class FakeRecorder {
    constructor() {
      this.state = 'inactive';
      this.mimeType = 'audio/webm';
      this._listeners = {};
      this.chunks = [];
    }
    addEventListener(type, handler) { (this._listeners[type] ??= []).push(handler); }
    start() { this.state = 'recording'; }
    stop() {
      this.state = 'inactive';
      state.stopCalls++;
      const data = this._listeners.dataavailable ?? [];
      this._listeners.dataavailable = [];
      for (const h of data) h({ data: new Blob(['chunk']) });
      const stop = this._listeners.stop ?? [];
      this._listeners.stop = [];
      for (const h of stop) h();
    }
    cancel() { this.state = 'inactive'; }
  }
  Object.defineProperty(globalThis, 'MediaRecorder', { value: FakeRecorder, configurable: true, writable: true });
  Object.defineProperty(globalThis, 'requestAnimationFrame', { value: undefined, configurable: true, writable: true });
  return {
    state,
    restore() {
      if (origNav) Object.defineProperty(globalThis, 'navigator', origNav);
      else delete globalThis.navigator;
      if (origMR) Object.defineProperty(globalThis, 'MediaRecorder', origMR);
      else delete globalThis.MediaRecorder;
      if (origRAF) Object.defineProperty(globalThis, 'requestAnimationFrame', origRAF);
      else delete globalThis.requestAnimationFrame;
    },
  };
}

test('свайп влево: отмена, НИ РАЗУ не открывает экран создания (регресс 0.4.3)', async () => {
  const fake = installFakeMedia();
  try {
    const container = new TestNode('section');
    const client = {
      uploads: 0,
      posts: 0,
      upload: async () => { client.uploads++; return { id: 'job-1' }; },
      get: async () => ({ status: 'done' }),
      post: async () => { client.posts++; return { id: 'task-new' }; },
    };
    const voice = createVoiceScreen({ client, container, onApproved() {} });
    await voice.mount();

    // Продакшен-связка: док с onAdd + жест на кнопке «+» (как в tma.js).
    // Экран создания моделируется onText/onAdd-колбэком.
    let createOpened = 0;
    const dock = createDock({
      view: 'list',
      onAdd: () => { createOpened++; },
    });
    const addBtn = dock.root.querySelector('[data-role="add"]');
    assert.ok(addBtn, 'в доке есть кнопка «+»');

    let feedCalls = 0;
    const gesture = attachAddGesture(addBtn, {
      onText: () => { createOpened++; },
      onVoiceRecorded: (result) => {
        feedCalls++;
        voice.feedRecording(result);
      },
      onUnsupported: null,
    });

    mock.timers.enable({ apis: ['setTimeout'] });
    try {
      addBtn.dispatch('pointerdown', { clientX: 200, clientY: 300 });
      mock.timers.tick(HOLD_MS);
      await flush();

      assert.equal(fake.state.getUserMediaCalls, 1, 'микрофон должен открыться');
      assert.equal(addBtn.classList.has('recording'), true, 'кнопка в режиме записи');

      // Свайп влево 50 px — отмена записи.
      addBtn.dispatch('pointermove', { clientX: 150, clientY: 300 });
      await flush();

      assert.equal(addBtn.classList.has('recording'), false, 'запись снята после свайпа влево');

      // Нативный click по кнопке (как шлёт браузер после pointerdown/up) —
      // НЕ должен открывать экран создания.
      addBtn.dispatch('click');
      await flush();

      assert.equal(createOpened, 0, 'свайп-отмена + нативный click не открывают экран создания');

      // Подъём пальца после отмены — ничего не отправляет.
      addBtn.dispatch('pointerup', { clientX: 150, clientY: 300 });
      await flush();
      assert.equal(createOpened, 0, 'после подъёма пальца экран создания не открыт');
      assert.equal(feedCalls, 0, 'отмена не вызывает обработчик результата (feedRecording)');
      assert.equal(client.uploads, 0, 'запись не должна уезжать на загрузку');
      assert.equal(client.posts, 0, 'задача не создаётся');
    } finally {
      mock.timers.reset();
    }
    gesture.destroy();

    await voice.mount();
    assert.equal(container.querySelector('.confirm'), null, 'после возврата нет карточки подтверждения');
    assert.equal(container.querySelector('.created'), null, 'после возврата нет карточки создания');
    assert.equal(client.posts, 0, 'после возврата задачи нет');
    assert.equal(container.querySelector('.task-item'), null, 'в DOM экрана нет строки задачи');
  } finally {
    fake.restore();
  }
});

test('тап по «+» по-прежнему открывает экран создания ровно один раз (0.4.3)', async () => {
  const fake = installFakeMedia();
  try {
    let createOpened = 0;
    const dock = createDock({
      view: 'list',
      onAdd: () => { createOpened++; },
    });
    const addBtn = dock.root.querySelector('[data-role="add"]');
    assert.ok(addBtn, 'в доке есть кнопка «+»');

    let feedCalls = 0;
    const gesture = attachAddGesture(addBtn, {
      onText: () => { createOpened++; },
      onVoiceRecorded: () => { feedCalls++; },
      onUnsupported: null,
    });

    // Обычный тап: pointerdown → pointerup, затем нативный click браузера.
    addBtn.dispatch('pointerdown', { clientX: 200, clientY: 300 });
    addBtn.dispatch('pointerup', { clientX: 200, clientY: 300 });
    addBtn.dispatch('click');
    await flush();

    assert.equal(feedCalls, 0, 'тап не запускает запись');
    assert.equal(createOpened, 1, 'тап открывает экран создания ровно один раз (дубль через click исключён)');
    gesture.destroy();
  } finally {
    fake.restore();
  }
});

test('pointercancel во время записи: отмена, экран создания не открыт', async () => {
  const fake = installFakeMedia();
  try {
    const dock = createDock({
      view: 'list',
      onAdd: () => { throw new Error('pointercancel не должен открывать экран создания'); },
    });
    const addBtn = dock.root.querySelector('[data-role="add"]');
    let createOpened = 0;
    const gesture = attachAddGesture(addBtn, {
      onText: () => { createOpened++; },
      onVoiceRecorded: () => { throw new Error('pointercancel не должен отправлять запись'); },
      onUnsupported: null,
    });

    mock.timers.enable({ apis: ['setTimeout'] });
    try {
      addBtn.dispatch('pointerdown', { clientX: 200, clientY: 300 });
      mock.timers.tick(HOLD_MS);
      await flush();
      assert.equal(addBtn.classList.has('recording'), true, 'кнопка в режиме записи');

      addBtn.dispatch('pointercancel', { clientX: 200, clientY: 300 });
      await flush();

      assert.equal(addBtn.classList.has('recording'), false, 'запись снята по pointercancel');
      assert.equal(createOpened, 0, 'pointercancel не открывает экран создания');

      // Нативный click тоже не должен открывать (кнопка вернулась в idle).
      addBtn.dispatch('click');
      await flush();
      assert.equal(createOpened, 0, 'после pointercancel и нативного click экран создания не открыт');
    } finally {
      mock.timers.reset();
    }
    gesture.destroy();
  } finally {
    fake.restore();
  }
});

test('кнопка «Отменить» на экране подтверждения отменяет подтверждение, а не запись', async () => {
  const fake = installFakeMedia();
  try {
    const container = new TestNode('section');
    let posts = 0;
    const client = {
      uploads: 0,
      posts: 0,
      upload: async () => ({ id: 'job-1' }),
      get: async () => ({ status: 'done' }),
      post: async () => { posts++; return { id: 'task-new' }; },
    };
    const voice = createVoiceScreen({ client, container, onApproved() {} });
    await voice.mount();

    // Симуляция готового результата: запись → загрузка → разбор → confirm.
    client.uploads++;
    voice.feedRecording({ durationSec: 1.2, durationMs: 1200, taskId: 'talk-1' });
    await flush();
    await flush();
    await flush();

    // Экран подтверждения должен показать кнопки.
    const buttons = collectButtons(container);
    const cancelBtn = buttons.find((b) => b.textContent.includes('Отменить'));
    assert.ok(cancelBtn, 'на экране подтверждения есть кнопка «Отменить»');

    cancelBtn.dispatch('click');
    await flush();

    // После отмены подтверждения: экран idle (не confirm), задача НЕ создаётся.
    assert.equal(container.querySelector('.created'), null, 'задача не создаётся');
    assert.equal(client.posts, 0, 'POST /tasks не вызывается');
    assert.equal(cancelBtn, null); // заменяем ниже в assert
    const after = collectButtons(container);
    assert.equal(after.find((b) => b.textContent.includes('Отменить')), undefined,
      'после отмены подтверждения экран подтверждения закрыт');
  } finally {
    fake.restore();
  }
});

function collectButtons(node) {
  const out = [];
  const visit = (n) => {
    if (!n) return;
    if (n.tag === 'button') out.push(n);
    for (const child of n.childNodes ?? []) visit(child);
  };
  visit(node);
  return out;
}
