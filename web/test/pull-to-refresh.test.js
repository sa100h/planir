import test from 'node:test';
import assert from 'node:assert/strict';

// Stub DOM для тестирования createPullToRefresh (без реальной DOM).
// Pull-to-refresh использует el() из dom.js, который требует document.
// Добавляем document-заглушку в globalThis на время тестов.

function setupDocumentStub() {
  const document = {
    createElement(tag) {
      const node = {
        tagName: tag.toUpperCase(),
        children: [],
        style: {},
        dataset: {},
        classList: {
          _set: new Set(),
          add(...cls) { cls.forEach((c) => this._set.add(c)); },
          remove(...cls) { cls.forEach((c) => this._set.delete(c)); },
          contains(cls) { return this._set.has(cls); },
        },
        append(...nodes) { this.children.push(...nodes); },
        removeChild(node) {
          const idx = this.children.indexOf(node);
          if (idx >= 0) this.children.splice(idx, 1);
        },
        setAttribute(k, v) {
          // attrs.style — строка CSS; сохраняем в _rawStyle и парсим в style-объект.
          if (k === 'style' && typeof v === 'string') {
            this._rawStyle = v;
            this.style = this._parseStyle(v);
          } else {
            this[k] = v;
          }
        },
        textContent: '',
        _rawStyle: '',
        _parseStyle(cssText) {
          if (!cssText || typeof cssText !== 'string') return {};
          // Простой парсер "prop: value; prop: value" → style-объект.
          const style = {};
          const parts = cssText.split(';').map((s) => s.trim()).filter(Boolean);
          for (const part of parts) {
            const [prop, value] = part.split(':').map((s) => s?.trim());
            if (prop && value !== undefined) {
              // camelCase: width → width, border-top-color → borderTopColor
              const camelProp = prop.replace(/-([a-z])/g, (_, letter) => letter.toUpperCase());
              style[camelProp] = value;
            }
          }
          return style;
        },
      };
      return node;
    },
    createTextNode(text) {
      return { textContent: text, nodeType: 3 };
    },
    head: {
      append(node) {},
    },
    getElementById() { return null; },
  };
  globalThis.document = document;
}

function teardownDocumentStub() {
  delete globalThis.document;
}

function makeContainer() {
  const listeners = {};
  return {
    classList: {
      _set: new Set(),
      add(...cls) { cls.forEach((c) => this._set.add(c)); },
      remove(...cls) { cls.forEach((c) => this._set.delete(c)); },
      contains(cls) { return this._set.has(cls); },
    },
    addEventListener(type, fn, opts) {
      if (!listeners[type]) listeners[type] = [];
      listeners[type].push({ fn, opts });
    },
    removeEventListener(type, fn) {
      if (listeners[type]) {
        listeners[type] = listeners[type].filter((l) => l.fn !== fn);
      }
    },
    prepend() {},
    insertBefore() {},
    removeChild() {},
    get firstChild() { return null; },
    _listeners: listeners,
    _dispatch(type, event) {
      const handlers = listeners[type] || [];
      for (const h of handlers) h.fn(event);
    },
  };
}

test('pull-to-refresh: touchstart + touchmove + touchend запускают onRefresh наверху', async () => {
  setupDocumentStub();
  try {
    const container = makeContainer();
    let refreshCount = 0;
    const { createPullToRefresh } = await import('../src/components/pull-to-refresh.js');

    const ptr = createPullToRefresh({
      container,
      onRefresh: async () => { refreshCount++; },
      window: { scrollY: 0 },
    });

    // touchstart наверху (scrollY = 0)
    container._dispatch('touchstart', {
      touches: [{ clientY: 100 }],
    });

    // touchmove вниз (deltaY = 70 > threshold 60)
    container._dispatch('touchmove', {
      touches: [{ clientY: 170 }],
      preventDefault() {},
    });

    // touchend
    container._dispatch('touchend', {
      changedTouches: [{ clientY: 170 }],
    });

    // Дадим времени на промисы
    await new Promise((r) => setTimeout(r, 50));

    assert.equal(refreshCount, 1, 'onRefresh должен вызваться один раз');
    ptr.stop();
  } finally {
    teardownDocumentStub();
  }
});

test('pull-to-refresh: touchstart при прокрученном документе (scrollY > 0) → no refresh', async () => {
  setupDocumentStub();
  try {
    const container = makeContainer();
    let refreshCount = 0;
    const { createPullToRefresh } = await import('../src/components/pull-to-refresh.js');

    const ptr = createPullToRefresh({
      container,
      onRefresh: async () => { refreshCount++; },
      window: { scrollY: 379 }, // прокручено
    });

    container._dispatch('touchstart', {
      touches: [{ clientY: 100 }],
    });

    container._dispatch('touchmove', {
      touches: [{ clientY: 200 }],
      preventDefault() {},
    });

    container._dispatch('touchend', {
      changedTouches: [{ clientY: 200 }],
    });

    await new Promise((r) => setTimeout(r, 50));

    assert.equal(refreshCount, 0, 'при прокрученном документе refresh не вызывается');
    ptr.stop();
  } finally {
    teardownDocumentStub();
  }
});

test('pull-to-refresh: touchmove с deltaY < threshold → no refresh', async () => {
  setupDocumentStub();
  try {
    const container = makeContainer();
    let refreshCount = 0;
    const { createPullToRefresh } = await import('../src/components/pull-to-refresh.js');

    const ptr = createPullToRefresh({
      container,
      onRefresh: async () => { refreshCount++; },
      window: { scrollY: 0 },
    });

    container._dispatch('touchstart', {
      touches: [{ clientY: 100 }],
    });

    // deltaY = 50 < threshold 60
    container._dispatch('touchmove', {
      touches: [{ clientY: 150 }],
      preventDefault() {},
    });

    container._dispatch('touchend', {
      changedTouches: [{ clientY: 150 }],
    });

    await new Promise((r) => setTimeout(r, 50));

    assert.equal(refreshCount, 0, 'при недотянутом свайпе refresh не вызывается');
    ptr.stop();
  } finally {
    teardownDocumentStub();
  }
});

test('pull-to-refresh: touchmove вверх (deltaY < 0) → no refresh, сбрасываем dragging', async () => {
  setupDocumentStub();
  try {
    const container = makeContainer();
    let refreshCount = 0;
    const { createPullToRefresh } = await import('../src/components/pull-to-refresh.js');

    const ptr = createPullToRefresh({
      container,
      onRefresh: async () => { refreshCount++; },
      window: { scrollY: 0 },
    });

    container._dispatch('touchstart', {
      touches: [{ clientY: 200 }],
    });

    // Свайп вверх (deltaY < 0)
    container._dispatch('touchmove', {
      touches: [{ clientY: 150 }],
      preventDefault() {},
    });

    container._dispatch('touchend', {
      changedTouches: [{ clientY: 150 }],
    });

    await new Promise((r) => setTimeout(r, 50));

    assert.equal(refreshCount, 0, 'при свайпе вверх refresh не вызывается');
    ptr.stop();
  } finally {
    teardownDocumentStub();
  }
});

test('pull-to-refresh: start() программно запускает refresh', async () => {
  setupDocumentStub();
  try {
    const container = makeContainer();
    let refreshCount = 0;
    const { createPullToRefresh } = await import('../src/components/pull-to-refresh.js');

    const ptr = createPullToRefresh({
      container,
      onRefresh: async () => { refreshCount++; },
      window: { scrollY: 0 },
    });

    ptr.start();
    await new Promise((r) => setTimeout(r, 50));

    assert.equal(refreshCount, 1, 'start() должен вызвать onRefresh');
    ptr.stop();
  } finally {
    teardownDocumentStub();
  }
});

test('pull-to-refresh: touchstart с missing touches → no crash', async () => {
  setupDocumentStub();
  try {
    const container = makeContainer();
    const { createPullToRefresh } = await import('../src/components/pull-to-refresh.js');

    const ptr = createPullToRefresh({
      container,
      onRefresh: async () => {},
      window: { scrollY: 0 },
    });

    // touchstart без touches
    container._dispatch('touchstart', {});

    // touchmove без touches
    container._dispatch('touchmove', { preventDefault() {} });

    // touchend без changedTouches
    container._dispatch('touchend', {});

    ptr.stop();
  } finally {
    teardownDocumentStub();
  }
});