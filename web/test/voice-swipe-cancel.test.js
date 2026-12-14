// Регресс: свайп влево по кнопке «+» отменяет запись — и НИКАКОГО побочного
// эффекта: ни загрузки файла, ни создания задачи, ни «pending» в экране «Голос».
//
// Путь, который ловим: gesture (свайп влево) → feedRecording → uploadRecord →
// pollJob → confirm. После отмены запись должна выродиться в ничего.
//
// Обычный тап по «+» (без удержания) — отчётно создаёт текстовую задачу:
// этот путь тоже зафиксирован здесь, чтобы правка не сломала его молча.

import test from 'node:test';
import assert from 'node:assert/strict';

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
  addClass(cls) {
    if (!(this.className ?? '').split(' ').includes(cls)) {
      this.className = ((this.className ?? '') + ' ' + cls).trim();
    }
  }
  removeClass(cls) {
    this.className = (this.className ?? '').split(' ').filter((c) => c !== cls).join(' ');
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
  dispatch(type, event = {}) {
    for (const handler of this.listeners.get(type) ?? []) {
      handler({ preventDefault() {}, stopPropagation() {}, pointerId: 1, currentTarget: this, target: this, ...event });
    }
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
  replaceChildren(...nodes) {
    this.childNodes = nodes.filter(Boolean);
    this._text = null;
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
    addEventListener() {},
    removeEventListener() {},
    replaceChildren(...nodes) { btn._children = nodes.filter(Boolean); },
    _children: [],
    _caption: caption,
  };
  // DOM-подобная подписка: жесты привязываются через addEventListener.
  const listeners = new Map();
  const origAdd = btn.addEventListener;
  btn.addEventListener = (t, h) => { (listeners.get(t) ?? listeners.set(t, []).get(t)).push(h); };
  btn.removeEventListener = (t, h) => { const l = listeners.get(t) ?? []; const i = l.indexOf(h); if (i !== -1) l.splice(i, 1); };
  btn.dispatch = (type, event = {}) => {
    for (const h of listeners.get(type) ?? []) {
      h({ preventDefault() {}, stopPropagation() {}, clientX: 200, clientY: 300, pointerId: 1, ...event });
    }
  };
  return btn;
}

const wait = (ms) => new Promise((r) => setTimeout(r, ms));

function installFakeMedia() {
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
  return state;
}

test('свайп влево: запись отменяется, в сторе/DOM/клиенте нет новой задачи', async () => {
  installFakeMedia();
  const container = new TestNode('section');
  const client = {
    uploadCalls: 0,
    upload: async () => { client.uploadCalls++; return { id: 'job-1' }; },
    get: async () => ({ status: 'done' }),
    postCalls: 0,
    post: async () => { client.postCalls++; return { id: 'task-new' }; },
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

  // удержание > HOLD_MS → запись; свайп влево по горизонтали ≥ 36 px
  btn.dispatch('pointerdown', { clientX: 200, clientY: 300 });
  await wait(HOLD_MS + 40);
  btn.dispatch('pointermove', { clientX: 150, clientY: 300 });
  btn.dispatch('pointerup', { clientX: 150, clientY: 300 });
  await wait(30);

  assert.equal(feedCalls, 0, 'отмена записи не должна вызывать обработчик результата (feedRecording)');
  assert.equal(tapCalls, 0, 'свайп влево не должен вызывать тап-обработчик');
  assert.equal(client.uploadCalls, 0, 'upload не вызывался — поток «Голос» не стартовал');
  assert.equal(client.postCalls, 0, 'задача через текстовый путь не создаётся');

  // DOM экрана: не должно быть карточки/строки задачи
  const taskNode = container.querySelector('.task-item');
  const confirmNode = container.querySelector('.confirm');
  assert.equal(taskNode, null, 'в DOM экрана нет строки задачи');
  assert.equal(confirmNode, null, 'в DOM экрана нет карточки подтверждения');
  gesture.destroy();
});

test('обычный тап по «+» всё ещё создаёт текстовую задачу (как и раньше)', async () => {
  installFakeMedia();
  let tapCalls = 0;
  const btn = makeButton();
  const gesture = attachAddGesture(btn, {
    onText: () => { tapCalls++; },
    onVoiceRecorded: () => { throw new Error('тап не должен запускать обработчик записи'); },
    onUnsupported: null,
  });

  btn.dispatch('pointerdown', { clientX: 200, clientY: 300 });
  await wait(20); // тап короче удержания
  btn.dispatch('pointerup', { clientX: 200, clientY: 300 });
  await wait(30);

  assert.equal(tapCalls, 1, 'тап открывает экран создания текстовой задачи');
  gesture.destroy();
});
