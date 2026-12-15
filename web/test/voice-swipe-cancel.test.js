// Регресс 0.4.3: свайп влево по кнопке «+» отменяет запись — НЕ открывает экран
// создания задачи.
//
// Путь, который ловим: жест (свайп влево) → отмена → нативный click по кнопке
// «+» (браузер шлёт click после pointerdown/pointerup). На коде без фикса
// нативный click срабатывает после свайпа и открывает экран создания через
// dock onAdd → show('create'); после фикса click заглушается жестом
// (capture-listener на .add-cell) и экран создания не открывается.
//
// Зафиксировано также:
// - обычный тап по «+» открывает экран создания ровно один раз (тап → onText);
// - отмена ничего не отправляет: ни загрузки записи, ни задачи, ни confirm.

import test from 'node:test';
import assert from 'node:assert/strict';
import { mock } from 'node:test';

import { attachAddGesture, HOLD_MS } from '../src/components/add-gesture.js';
import { createDock } from '../src/components/nav.js';

// --- Минимальная модель DOM — нужно, чтобы capture/bubble работать по-настоящему ---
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
  get firstChild() { return this.childNodes[0] ?? null; }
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
    const index = this.childNodes.indexOf(child);
    if (index !== -1) {
      this.childNodes.splice(index, 1);
      child.parentElement = null;
    }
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
      add: (c) => {
        if (!self.className.split(' ').includes(c)) self.className = `${self.className} ${c}`.trim();
      },
      remove: (c) => { self.className = self.className.split(' ').filter((x) => x !== c).join(' '); },
      contains: (c) => self.className.split(' ').includes(c),
      has: (c) => self.className.split(' ').includes(c),
    };
  }
  querySelector(sel) {
    const match = (node) => {
      if (!node) return null;
      if (sel.startsWith('.')) {
        const want = sel.slice(1);
        return (node.className ?? '').split(' ').includes(want) ? node : null;
      }
      const attrMatch = sel.match(/^\[([a-zA-Z-]+)="([^"]+)"\]$/);
      if (attrMatch) return node.getAttribute(attrMatch[1]) === attrMatch[2] ? node : null;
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
    for (let i = 0; i < path.length - 1; i++) {
      for (const { handler, capture } of path[i].listeners.get(type) ?? []) {
        if (!capture) continue;
        handler(evt);
        if (evt._stopped) return;
      }
    }
    for (const { handler } of this.listeners.get(type) ?? []) {
      handler(evt);
      if (evt._stopped) return;
    }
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

function makeButton(parent = null) {
  const cell = parent ?? new TestNode('div');
  cell.className = 'add-cell';
  const caption = new TestNode('span');
  caption.className = 'add-caption';
  caption.textContent = '';
  cell.append(caption);
  const btn = new TestNode('button');
  btn.className = 'sq-btn sq-add';
  btn.setAttribute('data-role', 'add');
  cell.append(btn);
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
          // track: stop() нужен рекордеру; чанки после stop() шлём сразу.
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
    // Продакшен-связка: док с onAdd + жест на кнопке «+» (как реально собрано в tma.js).
    // Экран создания моделируется onText/onAdd-колбэком.
    let createOpened = 0;
    const dock = createDock({
      view: 'list',
      onAdd: () => { createOpened++; },
    });
    const addBtn = dock.root.querySelector('[data-role="add"]');
    assert.ok(addBtn, 'в доке есть кнопка «+»');

    let feedCalls = 0;
    let uploads = 0;
    let posts = 0;
    const gesture = attachAddGesture(addBtn, {
      onText: () => { createOpened++; },
      onVoiceRecorded: () => {
        feedCalls++;
        uploads++;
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

      // Нативный click по кнопке (браузер шлёт после pointerdown/pointerup) —
      // НЕ должен открывать экран создания.
      addBtn.dispatch('click');
      await flush();

      assert.equal(createOpened, 0, 'свайп-отмена + нативный click не открывают экран создания');

      // Подъём пальца после отмены — ничего не отправляет.
      addBtn.dispatch('pointerup', { clientX: 150, clientY: 300 });
      await flush();
      assert.equal(createOpened, 0, 'после подъёма пальца экран создания не открыт');
      assert.equal(feedCalls, 0, 'отмена не вызывает обработчик результата');
      assert.equal(uploads, 0, 'запись не отправляется');
      assert.equal(posts, 0, 'задача не создаётся');
    } finally {
      mock.timers.reset();
    }
    gesture.destroy();

    // Кнопка вернулась в исходное состояние (не recording/locked, подпись пустая).
    assert.equal(addBtn.classList.has('recording'), false);
    assert.equal(addBtn.classList.has('locked'), false);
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
    assert.equal(createOpened, 1, 'тап открывает экран создания ровно один раз (дубликат через click исключён)');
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
    assert.ok(addBtn, 'в доке есть кнопка «+»');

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

      // Нативный click после pointercancel — тоже не открывает.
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

test('кнопка «Отменить» на экране подтверждения отменяет ПОДТВЕРЖДЕНИЕ, а не запись (регресс 0.4.3)', async () => {
  // Реальный путь: mount → feedRecording → удалённый сервер «дочитывается» → confirm.
  // Наш долг факультативно: проверить, что «Отменить» доходит до cancelConfirm,
  // а не до cancelRecording (ляп 0.4.3: confirmView прокидывал handlers целиком).
  const fake = installFakeMedia();
  try {
    const container = new TestNode('section');
    const client = {
      uploads: 0,
      posts: 0,
      gets: 0,
      upload: async () => { client.uploads++; return { id: 'job-1' }; },
      get: async () => {
        client.gets++;
        return { status: 'done', pendingId: 'pending-1', fields: { title: 'Позвонить маме', confidence: 0.9 } };
      },
      post: async () => { client.posts++; return { id: 'task-new' }; },
    };

    const { createVoiceScreen } = await import('../src/screens/voice/index.js');
    const voice = createVoiceScreen({
      client,
      container,
      onApproved() {},
      pollIntervalMs: 1,
    });
    await voice.mount();

    await voice.feedRecording({ blob: new Blob(['chunk']), mimeType: 'audio/webm', seconds: 1.2 });
    await flush();

    assert.equal(container.textContent.includes('Проверьте задачу'), true, 'экран подтверждения открыт');
    assert.equal(client.posts, 0, 'до отмены задача не создана');

    const cancelBtn = collectButtons(container).find((b) => b.textContent.trim() === 'Отменить');
    assert.ok(cancelBtn, 'на экране подтверждения есть кнопка «Отменить»');

    cancelBtn.dispatch('click');
    await flush();

    assert.equal(container.textContent.includes('Проверьте задачу'), false, 'экран подтверждения закрыт');
    assert.equal(container.textContent.includes('Задача не создана'), true,
      'отмена подтверждения — hint cancelConfirm, а не cancelRecording');
    assert.equal(client.posts, 0, 'задача не создана');
  } finally {
    fake.restore();
  }
});

test('attachAddGesture на bottom-dock НЕ глушит клики по видам, меню ☰ и кнопке «Отмена»', async () => {
  const fake = installFakeMedia();
  try {
    const selectedViews = [];
    let menuClicks = 0;
    let cancelClicks = 0;
    let addClicks = 0;
    const dock = createDock({
      view: 'list',
      onMenu: () => { menuClicks += 1; },
      onSelectView: (id) => selectedViews.push(id),
      onAdd: () => { addClicks += 1; },
      onCancel: () => { cancelClicks += 1; },
    });

    const addBtn = collectButtons(dock.root).find((b) => b.getAttribute('data-role') === 'add');
    assert.ok(addBtn, 'кнопка + найдена в доке');
    const gesture = attachAddGesture(addBtn, {
      onText: () => {},
      onVoiceRecorded: () => {},
      isSupported: () => true,
    });

    try {
      const viewBtns = collectButtons(dock.root).filter((b) => b.getAttribute('data-view'));
      assert.equal(viewBtns.length >= 3, true, 'кнопки переключения видов найдены');
      for (const btn of viewBtns) {
        btn.dispatch('click', { target: btn });
      }
      assert.deepEqual(
        selectedViews,
        viewBtns.map((b) => b.getAttribute('data-view')),
        'все кнопки видов срабатывают при клике',
      );

      const menuBtn = collectButtons(dock.root).find((b) => b.getAttribute('aria-label') === 'Меню');
      assert.ok(menuBtn, 'кнопка меню ☰ найдена');
      menuBtn.dispatch('click', { target: menuBtn });
      assert.equal(menuClicks, 1, 'кнопка меню ☰ срабатывает при клике');

      dock.setRecording(true);
      dock.cancelBtn.dispatch('click', { target: dock.cancelBtn });
      assert.equal(cancelClicks, 1, 'кнопка «Отмена» срабатывает при клике');

      addBtn.dispatch('click', { target: addBtn });
      assert.equal(addClicks, 0, 'нативный click по кнопке + по-прежнему глушится');
    } finally {
      gesture.destroy();
    }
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
