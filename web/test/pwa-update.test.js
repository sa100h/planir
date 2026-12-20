// Регрессия (заявка #dc9ce16e, iOS WKWebView): кнопка «Перезагрузить» баннера
// обновления должна реально перезагружать приложение. Проверяется:
//   (а) клик шлёт SKIP_WAITING ожидающему SW;
//   (б) клик перезагружает страницу и без controllerchange (фолбэк-таймер);
//   (в) клик без ожидающего/устанавливающегося воркера перезагружает напрямую;
//   (г) controllerchange вызывает перезагрузку, один раз за сеанс;
//   (д) повторный клик по заблокированной кнопке не перезагружает.

import { test } from 'node:test';
import assert from 'node:assert/strict';

function makeEl(tag) {
  const el = {
    tag,
    className: '',
    attributes: new Map(),
    listeners: new Map(),
    children: [],
    textContent: null,
    disabled: false,
    setAttribute(name, value) { this.attributes.set(name, value); },
    addEventListener(type, fn) { this.listeners.set(type, fn); },
    append(...nodes) { for (const n of nodes) this.children.push(n); },
  };
  return el;
}

function installEnv({ waiting = null, installing = null, controller = {} } = {}) {
  const state = {
    reloads: 0,
    appended: [],
    controllerchangeListeners: [],
    registration: {
      waiting,
      installing,
      addEventListener() {},
    },
    messages: [],
  };
  if (waiting) {
    state.registration.waiting = {
      postMessage: (msg) => { state.messages.push(msg); },
    };
  }
  globalThis.window = {
    addEventListener: (type, fn) => {
      if (type === 'controllerchange') state.controllerchangeListeners.push(fn);
    },
    location: { reload: () => { state.reloads += 1; } },
  };
  globalThis.document = {
    querySelector: () => null,
    createElement: (tag) => makeEl(tag),
    body: { append: (...els) => { state.appended.push(...els); } },
  };
  Object.defineProperty(globalThis, 'navigator', {
    configurable: true,
    writable: true,
    value: {
      serviceWorker: {
        controller,
        register: async () => state.registration,
        getRegistration: async () => state.registration,
      },
    },
  });
  return state;
}

async function importFresh(name) {
  // Кэш модулей общий — query-суффикс заставляет Node переимпортировать свежий модуль.
  return await import(`../src/tma.js?case=${encodeURIComponent(name)}`);
}

async function waitFallback() {
  // Ждём срабатывания фолбэк-таймера (800 мс), чтобы не протечь в следующий тест.
  await new Promise((r) => setTimeout(r, 900));
}

async function showBanner(module) {
  module.showUpdateBanner();
  await new Promise((r) => setTimeout(r, 10));
}

function getButton(banner) {
  return banner.children.find((c) => c.tag === 'button');
}

test('клик шлёт SKIP_WAITING ожидающему воркеру', async () => {
  const state = installEnv({ waiting: {} });
  const module = await importFresh('skip-waiting');
  module.registerServiceWorker();
  await showBanner(module);
  const btn = getButton(state.appended[0]);
  btn.listeners.get('click')();
  await new Promise((r) => setTimeout(r, 10));
  assert.deepEqual(state.messages, [{ type: 'SKIP_WAITING' }]);
  assert.equal(btn.disabled, true, 'кнопка должна заблокироваться после клика');
  await waitFallback();
});

test('клик без controllerchange перезагружает страницу фолбэк-таймером', async () => {
  const state = installEnv({ waiting: {}, controller: null });
  const module = await importFresh('fallback-timer');
  module.registerServiceWorker();
  await showBanner(module);
  const btn = getButton(state.appended[0]);
  btn.listeners.get('click')();
  // Ждём фолбэк-таймер (800 мс).
  await new Promise((r) => setTimeout(r, 900));
  assert.equal(state.reloads, 1, 'фолбэк-таймер не перезагрузил страницу');
});

test('клик без ожидающего воркера перезагружает страницу напрямую', async () => {
  const state = installEnv({ waiting: null, installing: null, controller: null });
  const module = await importFresh('direct-reload');
  module.registerServiceWorker();
  await showBanner(module);
  const btn = getButton(state.appended[0]);
  btn.listeners.get('click')();
  await new Promise((r) => setTimeout(r, 20));
  assert.equal(state.reloads, 1, 'без воркера клик не перезагрузил страницу');
  await waitFallback();
});

test('controllerchange перезагружает один раз за сеанс', async () => {
  const state = installEnv({});
  const module = await importFresh('controller-change');
  module.registerServiceWorker();
  assert.equal(state.controllerchangeListeners.length, 1, 'controllerchange не подписан');
  for (const fn of state.controllerchangeListeners) fn();
  assert.equal(state.reloads, 1);
  for (const fn of state.controllerchangeListeners) fn();
  assert.equal(state.reloads, 1, 'повторный controllerchange не должен перезагружать');
});

test('повторный клик по заблокированной кнопке не перезагружает', async () => {
  const state = installEnv({ waiting: null, controller: null });
  const module = await importFresh('double-click');
  module.registerServiceWorker();
  await showBanner(module);
  const btn = getButton(state.appended[0]);
  btn.listeners.get('click')();
  await new Promise((r) => setTimeout(r, 20));
  assert.equal(state.reloads, 1);
  const reloadsBefore = state.reloads;
  btn.listeners.get('click')();
  await new Promise((r) => setTimeout(r, 20));
  assert.equal(state.reloads, reloadsBefore, 'повторный клик перезагрузил страницу');
  await waitFallback();
});

test('баннер показывается и без controller (iOS WKWebView)', async () => {
  const state = installEnv({ waiting: {}, controller: null });
  const module = await importFresh('ios-banner');
  module.registerServiceWorker();
  await new Promise((r) => setTimeout(r, 10));
  assert.equal(state.appended.length, 1, 'баннер не показан без controller');
});
