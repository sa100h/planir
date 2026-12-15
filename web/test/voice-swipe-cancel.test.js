// Регресс: свайп влево по кнопке «+» отменяет запись — и НЕ создаёт задачу.
//
// Путь, который ловим: жест (свайп влево) → feedRecording → uploadRecord →
// pollJob → confirm. После отмены запись должна выродиться в ничего: ни
// загрузки, ни задачи, ни карточки/строки задачи в экране «Голос».
//
// Обычный тап по «+» (без удержания) — открывает экран создания текстовой
// задачи: этот путь зафиксирован, чтобы правка не сломала его молча.

import test from 'node:test';
import assert from 'node:assert/strict';
import { mock } from 'node:test';

import { attachAddGesture, HOLD_MS } from '../src/components/add-gesture.js';
import { createVoiceScreen } from '../src/screens/voice/index.js';

// --- Минимальная модель DOM (как в add-gesture.test.js / voice-progress.test.js) ---
class TestNode {
  constructor(tag) {
    this.tag = tag;
    this.className = '';
    this.attributes = new Map();
    this.childNodes = [];
    this._text = null;
    this.listeners = new Map();
  }
  get firstChild() {
    return this.childNodes[0] ?? null;
  }
  append(...nodes) {
    for (const node of nodes) {
      if (node) {
        node.parentNode = this;
        this.childNodes.push(node);
      }
    }
    return this;
  }
  removeChild(child) {
    const index = this.childNodes.indexOf(child);
    if (index !== -1) this.childNodes.splice(index, 1);
    return child;
  }
  setAttribute(name, value) { this.attributes.set(name, String(value)); }
  getAttribute(name) { return this.attributes.get(name); }
  addEventListener(type, handler) {
    const handlers = this.listeners.get(type) ?? [];
    handlers.push(handler);
    this.listeners.set(type, handlers);
  }
  removeEventListener(type, handler) {
    const handlers = (this.listeners.get(type) ?? []).filter((h) => h !== handler);
    this.listeners.set(type, handlers);
  }
  querySelector(sel) {
    const want = sel.replace(/^\./, '');
    const walk = (node) => {
      if (!node) return null;
      const cls = (node.className ?? '').split(' ').filter(Boolean);
      if (cls.includes(want)) return node;
      for (const child of node.childNodes ?? []) {
        const found = walk(child);
        if (found) return found;
      }
      return null;
    };
    return walk(this);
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
}

globalThis.document ??= {
  createElement: (tag) => new TestNode(tag),
  createElementNS: (_ns, tag) => new TestNode(tag),
};

function makeButton() {
  const classSet = new Set();
  const caption = { className: 'add-caption', textContent: '' };
  const cell = {
    querySelector: (sel) => (sel === '.add-caption' ? caption : null),
  };
  const listeners = new Map();
  const btn = {
    classList: {
      add: (c) => classSet.add(c),
      remove: (c) => classSet.delete(c),
      has: (c) => classSet.has(c),
    },
    style: {},
    textContent: '',
    parentElement: cell,
    setPointerCapture() {},
    releasePointerCapture() {},
    replaceChildren(...nodes) { btn._children = nodes.filter(Boolean); },
    _children: [],
    _caption: caption,
    _listeners: listeners,
    dispatch(type, event = {}) {
      const evt = { preventDefault() {}, stopPropagation() {}, clientX: 200, clientY: 300, pointerId: 1, ...event };
      for (const h of listeners.get(type) ?? []) h(evt);
    },
    addEventListener(type, handler) {
      const handlers = listeners.get(type) ?? [];
      handlers.push(handler);
      listeners.set(type, handlers);
    },
    removeEventListener(type, handler) {
      const handlers = (listeners.get(type) ?? []).filter((h) => h !== handler);
      listeners.set(type, handlers);
    },
  };
  return btn;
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
    addEventListener(type, handler) {
      (this._listeners[type] ??= []).push(handler);
    }
    start() {
      this.state = 'recording';
    }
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

test('свайп влево: запись отменяется, ни загрузки, ни задачи, ни карточки в DOM', async () => {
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

    const btn = makeButton();
    let feedCalls = 0;
    let tapCalls = 0;
    const gesture = attachAddGesture(btn, {
      onVoiceRecorded: (result) => {
        feedCalls++;
        voice.feedRecording(result);
      },
      onText: () => { tapCalls++; },
      onUnsupported: null,
    });

    mock.timers.enable({ apis: ['setTimeout', 'setInterval'] });
    try {
      btn.dispatch('pointerdown', { clientX: 200, clientY: 300 });
      mock.timers.tick(HOLD_MS);
      await flush();

      assert.equal(fake.state.getUserMediaCalls, 1, 'микрофон должен открыться');
      assert.equal(btn.classList.has('recording'), true, 'кнопка в режиме записи');

      // Свайп влево 50 px — отмена записи.
      btn.dispatch('pointermove', { clientX: 150, clientY: 300 });
      await flush();

      assert.equal(feedCalls, 0, 'отмена не вызывает обработчик результата (feedRecording)');
      assert.equal(tapCalls, 0, 'свайп влево не вызывает тап-обработчик');
      assert.equal(client.uploads, 0, 'запись не должна уезжать на загрузку');
      assert.equal(client.posts, 0, 'задача не создаётся');

      // Подъём пальца после отмены — ничего не отправляет.
      btn.dispatch('pointerup', { clientX: 150, clientY: 300 });
      await flush();
      assert.equal(feedCalls, 0, 'после отмены и подъёма ничего не отправляется');
      assert.equal(client.uploads, 0, 'после подъёма ничего не отправляется');
      assert.equal(client.posts, 0, 'задача не создаётся и после подъёма');
    } finally {
      mock.timers.reset();
    }
    gesture.destroy();

    // Отмена не оставляет «pending»/«created» состояния экрана: возврат на
    // экран (как возврат на список после отмены) не создаёт ничего.
    await voice.mount();
    assert.equal(container.querySelector('.confirm'), null, 'после возврата нет карточки подтверждения');
    assert.equal(container.querySelector('.created'), null, 'после возврата нет карточки создания');
    assert.equal(client.posts, 0, 'после возврата задачи нет');

    assert.equal(btn.classList.has('recording'), false, 'после отмены запись снята');
    assert.equal(container.querySelector('.task-item'), null, 'в DOM экрана нет строки задачи');
    assert.equal(container.querySelector('.confirm'), null, 'в DOM экрана нет карточки подтверждения');
    assert.equal(container.querySelector('.created'), null, 'в DOM экрана нет карточки создания');
  } finally {
    fake.restore();
  }
});

test('обычный тап по «+» всё ещё создаёт текстовую задачу', async () => {
  const fake = installFakeMedia();
  try {
    const btn = makeButton();
    let tapCalls = 0;
    const gesture = attachAddGesture(btn, {
      onText: () => { tapCalls++; },
      onVoiceRecorded: () => { throw new Error('тап не должен запускать обработчик записи'); },
      onUnsupported: null,
    });

    btn.dispatch('pointerdown', { clientX: 200, clientY: 300 });
    btn.dispatch('pointerup', { clientX: 200, clientY: 300 });

    assert.equal(tapCalls, 1, 'тап открывает экран создания текстовой задачи');
    gesture.destroy();
  } finally {
    fake.restore();
  }
});
