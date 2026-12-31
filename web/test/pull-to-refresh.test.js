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

// ---------------------------------------------------------------------------
// 0.7.19 (t_f7fa2423): индикатор переживает перерендер container
// ---------------------------------------------------------------------------

/**
 * Stub-контейнер с родителем: container.parentNode — отдельный узел,
 * который НЕ очищается при перерендере container. Это имитирует реальную
 * структуру app-shell.js: body (.shell-body) — container, а его родитель
 * (shell) остаётся стабильным.
 *
 * Отличия от makeContainer(): tracking children + insertBefore + parentNode.
 */
function makeContainerWithParent() {
  const parent = makeContainer();
  const container = makeContainer();

  // Parent tracks children.
  parent.children = [];
  parent.insertBefore = function (node, ref) {
    const idx = ref ? this.children.indexOf(ref) : -1;
    if (idx >= 0) this.children.splice(idx, 0, node);
    else this.children.push(node);
    node.parentNode = this;
  };
  parent.removeChild = function (node) {
    const idx = this.children.indexOf(node);
    if (idx >= 0) this.children.splice(idx, 1);
    node.parentNode = null;
  };

  // Container tracks children + parentNode.
  container.children = [];
  container.insertBefore = function (node, ref) {
    const idx = ref ? this.children.indexOf(ref) : -1;
    if (idx >= 0) this.children.splice(idx, 0, node);
    else this.children.push(node);
    node.parentNode = this;
  };
  container.removeChild = function (node) {
    const idx = this.children.indexOf(node);
    if (idx >= 0) this.children.splice(idx, 1);
    node.parentNode = null;
  };
  Object.defineProperty(container, 'firstChild', {
    get() { return this.children[0] ?? null; },
  });

  container.parentNode = parent;
  parent.children = [container];

  return { parent, container };
}

test('pull-to-refresh 0.7.19: индикатор переживает clear()+mount() container', async () => {
  setupDocumentStub();
  try {
    const { parent, container } = makeContainerWithParent();
    let refreshCount = 0;
    let refreshFinished = false;
    const { createPullToRefresh } = await import('../src/components/pull-to-refresh.js');

    const ptr = createPullToRefresh({
      container,
      onRefresh: async () => {
        refreshCount++;
        // Имитация перерендера: clear() + mount() (как в backlog/index.js render()).
        // Это сносит ВСЕХ детей container, но НЕ родителя.
        while (container.firstChild) {
          container.removeChild(container.firstChild);
        }
        // Добавляем новый «экран» (имитация mount()).
        const screen = { className: 'screen', children: [] };
        container.children.push(screen);
        await new Promise((r) => setTimeout(r, 100));
        refreshFinished = true;
      },
      window: { scrollY: 0 },
    });

    // Запускаем refresh.
    container._dispatch('touchstart', { touches: [{ clientY: 100 }] });
    container._dispatch('touchmove', { touches: [{ clientY: 170 }], preventDefault() {} });
    container._dispatch('touchend', { changedTouches: [{ clientY: 170 }] });

    // Проверяем индикатор ВО ВРЕМЯ обновления (до 300ms success-timeout).
    await new Promise((r) => setTimeout(r, 50));
    assert.equal(refreshCount, 1, 'onRefresh должен вызваться');
    assert.equal(refreshFinished, false, 'обновление ещё не завершено');

    // Индикатор должен быть виден на родителе (не на container, который был очищен).
    const indicator = parent.children.find((c) => c.className === 'ptr-indicator');
    assert.ok(indicator, 'индикатор не найден на родителе container после перерендера');
    assert.equal(indicator.parentNode, parent, 'индикатор должен быть ребёнком родителя, не container');

    // Кружок виден (display: block) — в фазе обновления.
    const circle = indicator.children.find((c) => c.className === 'ptr-circle');
    assert.ok(circle, 'кружок не найден внутри индикатора');
    assert.equal(circle.style.display, 'block', 'кружок должен быть виден во время обновления');

    // Ждём завершения refresh + 300ms на success.
    await new Promise((r) => setTimeout(r, 400));

    // После успеха индикатор убран.
    const gone = parent.children.find((c) => c.className === 'ptr-indicator');
    assert.equal(gone, undefined, 'после успеха индикатор должен быть убран');

    ptr.stop();
  } finally {
    teardownDocumentStub();
  }
});

test('pull-to-refresh 0.7.19: фаза .ptr-dragging — класс на индикаторе (кружок вращается)', async () => {
  setupDocumentStub();
  try {
    const { parent, container } = makeContainerWithParent();
    const { createPullToRefresh } = await import('../src/components/pull-to-refresh.js');

    const ptr = createPullToRefresh({
      container,
      onRefresh: async () => {},
      window: { scrollY: 0 },
    });

    container._dispatch('touchstart', { touches: [{ clientY: 100 }] });
    // deltaY = 40 < порога 60 — фаза перетаскивания, refresh ещё не начат.
    container._dispatch('touchmove', { touches: [{ clientY: 140 }], preventDefault() {} });

    const indicator = parent.children.find((c) => c.className === 'ptr-indicator');
    assert.ok(indicator, 'индикатор должен появиться при перетаскивании');
    // Ревью t_667515db: без syncStateClasses() в showProgress() фаза не
    // попадала на индикатор и кружок при перетаскивании не вращался.
    assert.equal(indicator.classList.contains('ptr-dragging'), true,
      'на индикаторе должна быть фаза ptr-dragging');
    assert.equal(indicator.classList.contains('ptr-refreshing'), false,
      'фаза обновления ещё не началась');

    container._dispatch('touchend', { changedTouches: [{ clientY: 140 }] });
    ptr.stop();
  } finally {
    teardownDocumentStub();
  }
});

test('pull-to-refresh 0.7.19: без родителя индикатор вставляется внутрь container', async () => {
  setupDocumentStub();
  try {
    const container = makeContainer();
    container.children = [];
    container.insertBefore = function (node, ref) {
      const idx = ref ? this.children.indexOf(ref) : -1;
      if (idx >= 0) this.children.splice(idx, 0, node);
      else this.children.push(node);
      node.parentNode = this;
    };
    container.removeChild = function (node) {
      const idx = this.children.indexOf(node);
      if (idx >= 0) this.children.splice(idx, 1);
      node.parentNode = null;
    };
    Object.defineProperty(container, 'firstChild', { get() { return this.children[0] ?? null; } });

    const { createPullToRefresh } = await import('../src/components/pull-to-refresh.js');
    const ptr = createPullToRefresh({
      container,
      onRefresh: async () => {},
      window: { scrollY: 0 },
    });

    container._dispatch('touchstart', { touches: [{ clientY: 100 }] });
    container._dispatch('touchmove', { touches: [{ clientY: 140 }], preventDefault() {} });

    const indicator = container.children.find((c) => c.className === 'ptr-indicator');
    assert.ok(indicator, 'без родителя индикатор должен быть первым ребёнком container');
    assert.equal(indicator.parentNode, container);

    container._dispatch('touchend', { changedTouches: [{ clientY: 140 }] });
    ptr.stop();
  } finally {
    teardownDocumentStub();
  }
});

test('pull-to-refresh 0.7.19: после ответа индикатор убран', async () => {
  setupDocumentStub();
  try {
    const { parent, container } = makeContainerWithParent();
    const { createPullToRefresh } = await import('../src/components/pull-to-refresh.js');

    const ptr = createPullToRefresh({
      container,
      onRefresh: async () => {
        await new Promise((r) => setTimeout(r, 50));
      },
      window: { scrollY: 0 },
    });

    container._dispatch('touchstart', { touches: [{ clientY: 100 }] });
    container._dispatch('touchmove', { touches: [{ clientY: 170 }], preventDefault() {} });
    container._dispatch('touchend', { changedTouches: [{ clientY: 170 }] });

    // Ждём завершения refresh + 300ms на success.
    await new Promise((r) => setTimeout(r, 400));

    // Индикатор должен быть убран из DOM.
    const indicator = parent.children.find((c) => c.className === 'ptr-indicator');
    assert.equal(indicator, undefined, 'индикатор не должен оставаться в DOM после успеха');

    ptr.stop();
  } finally {
    teardownDocumentStub();
  }
});

test('pull-to-refresh 0.7.19: при ошибке индикатор убран после 2s', async () => {
  setupDocumentStub();
  try {
    const { parent, container } = makeContainerWithParent();
    let errorSeen = null;
    const { createPullToRefresh } = await import('../src/components/pull-to-refresh.js');

    const ptr = createPullToRefresh({
      container,
      onRefresh: async () => {
        throw new Error('setka');
      },
      onError: (err) => { errorSeen = err; },
      window: { scrollY: 0 },
    });

    container._dispatch('touchstart', { touches: [{ clientY: 100 }] });
    container._dispatch('touchmove', { touches: [{ clientY: 170 }], preventDefault() {} });
    container._dispatch('touchend', { changedTouches: [{ clientY: 170 }] });

    // Ждём 2100ms (ошибка ждёт 2000ms перед hideProgress).
    await new Promise((r) => setTimeout(r, 2100));

    assert.ok(errorSeen, 'onError должен быть вызван');
    assert.equal(errorSeen.message, 'setka');

    // Индикатор убран.
    const indicator = parent.children.find((c) => c.className === 'ptr-indicator');
    assert.equal(indicator, undefined, 'индикатор не должен оставаться в DOM после ошибки');

    ptr.stop();
  } finally {
    teardownDocumentStub();
  }
});