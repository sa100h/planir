//! Проверка значения сдвига напоминания (web/src/screens/settings/index.js).
//!
//! Запускается встроенным раннером Node (`node --test`) без DOM: модуль экрана
//! импортирует `components/dom.js`, `components/states.js` и `components/confirm.js`,
//! но на верхнем уровне они только объявляют функции (в `dom.js` — Intl-форматтеры),
//! а проверяемая `parseReminderOffset` чистая и DOM не трогает.
//!
//! Зачем это испытание: непригодное число минут уходило бы на сервер, и человек
//! видел бы отказ 422 вместо подсказки рядом с полем.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import { OFFSET_MAX, OFFSET_MIN, parseReminderOffset } from '../src/screens/settings/index.js';

test('parseReminderOffset принимает границы и середину диапазона', () => {
  assert.deepEqual(parseReminderOffset('0'), { ok: true, value: 0 });
  assert.deepEqual(parseReminderOffset(60), { ok: true, value: 60 });
  assert.deepEqual(parseReminderOffset(String(OFFSET_MAX)), { ok: true, value: OFFSET_MAX });
});

test('parseReminderOffset игнорирует пробелы вокруг числа', () => {
  assert.deepEqual(parseReminderOffset(' 45 '), { ok: true, value: 45 });
});

test('parseReminderOffset отвергает не-целое, отрицательное и пустое', () => {
  for (const raw of ['', '   ', 'abc', '-5', '1.5', '1e3', null, undefined]) {
    const result = parseReminderOffset(raw);
    assert.equal(result.ok, false, `ожидался отказ для ${JSON.stringify(raw)}`);
    assert.equal(typeof result.message, 'string');
  }
});

test('parseReminderOffset отвергает значение больше недели', () => {
  const result = parseReminderOffset(String(OFFSET_MAX + 1));
  assert.equal(result.ok, false);
  assert.match(result.message, /недели/);
});

test('границы сдвига совпадают с валидацией API', () => {
  assert.equal(OFFSET_MIN, 0);
  assert.equal(OFFSET_MAX, 10080);
});

test('formatDeviceTime: валидная дата форматируется, невалидная → пустая строка', async () => {
  const { formatDeviceTime } = await import('../src/screens/settings/index.js');
  assert.equal(formatDeviceTime(''), '');
  assert.equal(formatDeviceTime(null), '');
  assert.equal(formatDeviceTime(undefined), '');
  assert.equal(formatDeviceTime('not-a-date'), '');
  const formatted = formatDeviceTime('2026-12-18T12:00:00Z');
  assert.notEqual(formatted, '');
  assert.match(formatted, /18/);
});

test('isIOSUserAgent детектирует iPhone/iPad/iPod, не iOS-не-устройства', async () => {
  const { isIOSUserAgent, installActionLabel, installInstruction, shouldShowInstall } =
    await import('../src/screens/settings/index.js');
  assert.equal(isIOSUserAgent('Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X)'), true);
  assert.equal(isIOSUserAgent('Mozilla/5.0 (iPad; CPU OS 17_0 like Mac OS X)'), true);
  assert.equal(isIOSUserAgent('Mozilla/5.0 (iPod touch; CPU iPhone OS 17_0 like Mac OS X)'), true);
  assert.equal(isIOSUserAgent('Mozilla/5.0 (Macintosh; Intel Mac OS X)'), false);
  assert.equal(isIOSUserAgent('Mozilla/5.0 (Windows NT 10.0; Win64; x64)'), false);
  assert.equal(isIOSUserAgent(''), false);
});

test('install labels и instruction зависят от iOS', async () => {
  const { isIOSUserAgent, installActionLabel, installInstruction, shouldShowInstall } =
    await import('../src/screens/settings/index.js');
  assert.match(installActionLabel(true), /Домой/);
  assert.match(installActionLabel(false), /Установить/);
  assert.match(installInstruction(true), /Поделиться/);
  assert.match(installInstruction(false), /Установить приложение/);
});

test('shouldShowInstall: видна только вне standalone', async () => {
  const { shouldShowInstall } = await import('../src/screens/settings/index.js');
  assert.equal(shouldShowInstall({ standalone: false }), true);
  assert.equal(shouldShowInstall({ standalone: true }), false);
  assert.equal(shouldShowInstall({}), true);
});

// --- Регресс-тест: экран монтируется при standalone=true -------------------------

class TestNode {
  constructor(tag) {
    this.tag = tag;
    this.className = '';
    this.attributes = new Map();
    this.listeners = new Map();
    this.childNodes = [];
    this._text = null;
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

class TestDocument {
  constructor() {
    this.body = new TestNode('body');
  }
  createElement(tag) {
    return new TestNode(tag);
  }
}

function tick() {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

test('экран «Настройки» монтируется при standalone=true (регресс: ReferenceError message)', async () => {
  const { createSettingsScreen } = await import('../src/screens/settings/index.js');
  globalThis.document = new TestDocument();
  const client = {
    getMe: async () => ({ reminderOffsetMin: 30, notifyEnabled: true }),
    listDevices: async () => ({ devices: [] }),
    updateMe: async () => ({}),
    deleteMe: async () => ({}),
    deleteDevice: async () => ({}),
    logoutPwa: async () => ({}),
  };
  const container = new TestNode('div');
  const screen = createSettingsScreen({ client, container, standalone: true });
  await screen.mount();
  await tick();
  assert.match(container.textContent, /Настройки/);
});

// --- Секция «Свои приоритеты» (0.7.3) ──────────────────────────────────────────

function walk(node) {
  const out = [];
  (function visit(n) {
    if (!n) return;
    out.push(n);
    for (const child of n.childNodes ?? []) visit(child);
  })(node);
  return out;
}

function findByRole(node, role) {
  return walk(node).find((n) => n.attributes?.get?.('data-role') === role) ?? null;
}

function dispatch(node, type, event = {}) {
  const handlers = node.listeners?.get?.(type) ?? [];
  for (const handler of handlers) handler({ target: node, ...event });
}

function makeStorage() {
  const map = new Map();
  return {
    getItem: (k) => (map.has(k) ? map.get(k) : null),
    setItem: (k, v) => { map.set(k, String(v)); },
    removeItem: (k) => { map.delete(k); },
    _map: map,
  };
}

test('секция «Свои приоритеты»: монтируется, сохраняется и сбрасывается', async () => {
  const { STORAGE_KEY, DEFAULT_PRIORITIES } = await import('../src/lib/user-priorities.js');
  const { createSettingsScreen } = await import('../src/screens/settings/index.js');
  const storage = makeStorage();
  globalThis.localStorage = storage;
  globalThis.document = new TestDocument();

  const client = {
    getMe: async () => ({ reminderOffsetMin: 30, notifyEnabled: true }),
    listDevices: async () => ({ devices: [] }),
    updateMe: async () => ({}),
    deleteMe: async () => ({}),
    deleteDevice: async () => ({}),
    logoutPwa: async () => ({}),
  };
  const container = new TestNode('div');
  const screen = createSettingsScreen({ client, container, standalone: true });
  await screen.mount();
  await tick();

  const section = findByRole(container, 'priorities-section');
  assert.ok(section, 'секция «Свои приоритеты» не смонтирована');
  assert.match(section.textContent, /Свои приоритеты/);

  // Оба ввода категории 0 доступны.
  const nameInput = findByRole(section, 'priority-name-0');
  const negInput = findByRole(section, 'priority-negative-name-0');
  assert.ok(nameInput, 'нет ввода названия категории 0');
  assert.ok(negInput, 'нет ввода отрицательного названия категории 0');

  // Пользователь правит название категории 0 и сохраняет.
  nameInput.value = 'дорого';
  dispatch(nameInput, 'input');
  await tick();
  const saveButton = findByRole(section, 'priorities-save');
  assert.ok(saveButton, 'нет кнопки «Сохранить»');
  dispatch(saveButton, 'click');
  await tick();

  const saved = JSON.parse(storage.getItem(STORAGE_KEY));
  assert.equal(saved[0].name, 'дорого');
  assert.equal(saved[1].name, 'важно');

  // Сброс восстанавливает дефолты.
  const resetButton = findByRole(section, 'priorities-reset');
  assert.ok(resetButton, 'нет кнопки «Сбросить»');
  dispatch(resetButton, 'click');
  await tick();
  const afterReset = JSON.parse(storage.getItem(STORAGE_KEY));
  assert.deepEqual(afterReset, DEFAULT_PRIORITIES);
});

test('секция «Свои приоритеты»: пустые названия отклоняются и не сохраняются', async () => {
  const { STORAGE_KEY } = await import('../src/lib/user-priorities.js');
  const { createSettingsScreen } = await import('../src/screens/settings/index.js');
  const storage = makeStorage();
  globalThis.localStorage = storage;
  globalThis.document = new TestDocument();

  const client = {
    getMe: async () => ({ reminderOffsetMin: 30, notifyEnabled: true }),
    listDevices: async () => ({ devices: [] }),
    updateMe: async () => ({}),
    deleteMe: async () => ({}),
    deleteDevice: async () => ({}),
    logoutPwa: async () => ({}),
  };
  const container = new TestNode('div');
  const screen = createSettingsScreen({ client, container, standalone: true });
  await screen.mount();
  await tick();

  const nameInput = findByRole(container, 'priority-name-0');
  nameInput.value = '   ';
  dispatch(nameInput, 'input');
  await tick();
  dispatch(findByRole(container, 'priorities-save'), 'click');
  await tick();

  assert.equal(storage.getItem(STORAGE_KEY), null, 'пустые названия не должны сохраняться');
  const section = findByRole(container, 'priorities-section');
  assert.match(section.textContent, /нельзя|не пуст|не должно|не длиннее|пуст/i);
});
