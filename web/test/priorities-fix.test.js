//! Регрессии 0.7.4: (1) ввод в поле категории не должен ломать фокус/клавиатуру
//! на iOS — инпут не должен перерисовываться на каждом нажатии; (2) матрица
//! должна сразу отразить сохранённые категории приоритетов из настроек.

import { test } from 'node:test';
import assert from 'node:assert/strict';

// Минимальный DOM (тот же паттерн, что в task-edit.test.js / settings.test.js).
class TestNode {
  constructor(tag) {
    this.tagName = tag;
    this.style = {};
    this.children = [];
    this.parentNode = null;
    this.attrs = {};
    this.className = '';
    this._textContent = '';
    this.listeners = {};
    this.value = '';
    this.checked = false;
    this.classList = {
      add: (name) => {
        if (!this.className.split(' ').includes(name)) {
          this.className = this.className ? `${this.className} ${name}` : name;
        }
      },
      remove: (name) => {
        this.className = this.className
          .split(' ')
          .filter((part) => part !== name)
          .join(' ');
      },
      contains: (name) => this.className.split(' ').includes(name),
    };
  }
  set textContent(value) {
    this.children = [];
    this._textContent = String(value);
  }
  get textContent() {
    if (this.children.length > 0) {
      return this.children.map((child) => child.textContent).join('');
    }
    return this._textContent;
  }
  append(...nodes) {
    for (const node of nodes) {
      if (!node) continue;
      node.parentNode = this;
      this.children.push(node);
    }
  }
  removeChild(child) {
    this.children = this.children.filter((node) => node !== child);
    child.parentNode = null;
    return child;
  }
  replaceChild(newChild, oldChild) {
    const index = this.children.indexOf(oldChild);
    if (index >= 0) {
      this.children[index] = newChild;
    }
    newChild.parentNode = this;
    oldChild.parentNode = null;
    return oldChild;
  }
  get firstChild() {
    return this.children[0] ?? null;
  }
  setAttribute(name, value) {
    this.attrs[name] = String(value);
    if (name === 'value') this.value = String(value);
  }
  getAttribute(name) {
    return name in this.attrs ? this.attrs[name] : null;
  }
  addEventListener(type, handler) {
    if (!this.listeners[type]) this.listeners[type] = [];
    this.listeners[type].push(handler);
  }
  dispatch(type, event = {}) {
    const handlers = this.listeners[type] ?? [];
    for (const handler of handlers) handler({ target: this, ...event });
  }
}

globalThis.document = {
  createElement: (tag) => new TestNode(tag),
};

function makeStorage() {
  const map = new Map();
  return {
    getItem: (k) => (map.has(k) ? map.get(k) : null),
    setItem: (k, v) => { map.set(k, String(v)); },
    removeItem: (k) => { map.delete(k); },
    _map: map,
  };
}

function tick() {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

function walk(node) {
  const out = [];
  (function visit(n) {
    if (!n) return;
    out.push(n);
    for (const child of n.children ?? []) visit(child);
  })(node);
  return out;
}

function findByRole(node, role) {
  return walk(node).find((n) => n.attrs && n.attrs['data-role'] === role) ?? null;
}

async function waitFor(predicate, tries = 100) {
  for (let i = 0; i < tries; i++) {
    if (predicate()) return;
    await new Promise((resolve) => setTimeout(resolve, 2));
  }
  throw new Error('condition not met');
}

function makeTask() {
  return {
    id: 'task-1',
    title: 'Первая задача',
    description: 'Описание задачи',
    status: 'todo',
    priority: 1,
    dueAt: new Date(Date.now() + 86_400_000).toISOString(),
    dueHasTime: true,
    startAt: null,
    tags: [],
    createdAt: '2026-12-10T00:00:00Z',
    updatedAt: '2026-12-10T00:00:00Z',
  };
}

test('ввод в поле категории не перерисовывает инпут (фокус и клавиатура на iOS)', async () => {
  const { createSettingsScreen } = await import('../src/screens/settings/index.js');
  globalThis.localStorage = makeStorage();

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

  const inputBefore = findByRole(container, 'priority-name-0');
  assert.ok(inputBefore, 'нет ввода названия категории 0');
  inputBefore.value = 'дорого';
  inputBefore.dispatch('input');
  await tick();

  const inputAfter = findByRole(container, 'priority-name-0');
  assert.ok(inputAfter, 'ввод названия категории 0 пропал после ввода');
  assert.equal(
    inputAfter,
    inputBefore,
    'инпут перерисован на каждом нажатии — фокус и клавиатура на iOS теряются',
  );
});

test('матрица сразу отражает сохранённые категории из настроек', async () => {
  // Стабы для глобального события «приоритеты изменены» (тот же путь, что и в проде).
  const listeners = new Map();
  globalThis.addEventListener = (type, fn) => {
    if (!listeners.has(type)) listeners.set(type, []);
    listeners.get(type).push(fn);
  };
  globalThis.dispatchEvent = (event) => {
    for (const fn of listeners.get(event.type) ?? []) fn(event);
    return true;
  };
  globalThis.CustomEvent = class CustomEvent {
    constructor(type) { this.type = type; }
  };
  globalThis.localStorage = makeStorage();

  const { createBacklogScreen } = await import('../src/screens/backlog/index.js');
  const { saveUserPriorities, DEFAULT_PRIORITIES } = await import('../src/lib/user-priorities.js');

  const tasks = [makeTask()];
  const container = new TestNode('main');
  const client = {
    async get(path) {
      if (path === '/tasks') return { tasks: [...tasks], cursor: null, hasMore: false };
      if (path === '/tasks/counts') return { all: 1, done: 0, p0: 0, p1: 1, p2: 0, p3: 0 };
      throw new Error(`unexpected path: ${path}`);
    },
    async patch(path, body) {
      const task = tasks.find((item) => item.id === path.split('/')[2]);
      if (!task) throw new Error('missing task');
      Object.assign(task, body);
      return { ...task };
    },
    async del() {},
  };

  const screen = createBacklogScreen({ client, container, view: 'matrix' });
  await screen.mount();
  await waitFor(() => findByRole(container, 'matrix') !== null || walk(container).some((n) => n.className?.split(' ').includes('matrix')));

  const matrixTextBefore = walk(container).map((n) => n.textContent).join(' ');
  assert.match(matrixTextBefore, /Срочно/, 'матрица на старте показывает дефолтные подписи');

  // Сохраняем категории через тот же путь, что и экран настроек:
  // localStorage + глобальное событие PRIORITIES_CHANGED_EVENT.
  const saved = saveUserPriorities([
    { position: 0, name: 'дорого', negativeName: 'не дорого', isActive: true },
    { position: 1, name: 'важно-два', negativeName: 'не важно', isActive: true },
  ]);
  assert.ok(saved.ok, 'сохранение категорий прошло');

  await waitFor(() => walk(container).some((n) => n.textContent && n.textContent.includes('дорого')));
  const matrixTextAfter = walk(container).map((n) => n.textContent).join(' ');
  assert.match(matrixTextAfter, /дорого/, 'матрица не показала новые категории после сохранения');
  assert.doesNotMatch(matrixTextAfter, /Срочно \+ Важно/, 'матрица не обновилась (дефолтные подписи остались)');
});

// --- Регрессии 0.7.4: внедрение, удаление и фокус (iOS 390x844 @3) ─────────────

test('ввод и удаление символов: инпут не пересоздаётся, значение отражает правки', async () => {
  const { createSettingsScreen } = await import('../src/screens/settings/index.js');
  globalThis.localStorage = makeStorage();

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

  const input = findByRole(container, 'priority-name-0');
  assert.ok(input, 'нет ввода названия категории 0');
  const initialNode = input;

  // Вставка символов (как ввод на iOS с клавиатурой).
  for (const value of ['д', 'до', 'дорого']) {
    input.value = value;
    input.dispatch('input');
    await tick();
    const same = findByRole(container, 'priority-name-0');
    assert.ok(same, 'инпут пропал после вставки');
    assert.equal(same, initialNode, 'инпут пересоздан при вставке — фокус/клавиатура на iOS теряются');
    assert.equal(same.value, value, `значение после вставки: ${same.value} !== ${value}`);
  }

  // Удаление символов (backspace): инпут должен остаться тем же узлом.
  for (const value of ['дорог', 'д', '']) {
    input.value = value;
    input.dispatch('input');
    await tick();
    const same = findByRole(container, 'priority-name-0');
    assert.ok(same, 'инпут пропал после удаления');
    assert.equal(same, initialNode, 'инпут пересоздан при удалении — фокус/клавиатура на iOS теряются');
    assert.equal(same.value, value, `значение после удаления: ${same.value} !== ${value}`);
  }
});

test('незавершённый ввод не сбрасывается при перезагрузке экрана', async () => {
  const { createSettingsScreen } = await import('../src/screens/settings/index.js');
  globalThis.localStorage = makeStorage();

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

  // Пользователь начал вводить название категории 0.
  const input = findByRole(container, 'priority-name-0');
  assert.ok(input, 'нет ввода названия категории 0');
  input.value = 'дорого';
  input.dispatch('input');
  await tick();
  assert.equal(input.value, 'дорого');

  // Перезагрузка экрана (например, обновление ленты) не должна сбросить ввод.
  await screen.reload();
  await tick();

  const after = findByRole(container, 'priority-name-0');
  assert.ok(after, 'инпут пропал после перезагрузки');
  assert.equal(after.value, 'дорого', 'незавершённый ввод сброшен перезагрузкой');
});

test('другие поля настроек не ломаются от правок приоритетов', async () => {
  const { createSettingsScreen } = await import('../src/screens/settings/index.js');
  globalThis.localStorage = makeStorage();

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

  // Сначала правим приоритеты — без перерисовки других инпутов.
  const nameInput = findByRole(container, 'priority-name-0');
  nameInput.value = 'дорого';
  nameInput.dispatch('input');
  await tick();

  // Поле сдвига напоминания: узел стабилен, значение сохраняется.
  const offsetInput = findByRole(container, 'offset');
  assert.ok(offsetInput, 'нет поля сдвига напоминания');
  const offsetNode = offsetInput;
  offsetInput.value = '45';
  offsetInput.dispatch('input');
  await tick();
  const offsetAfter = findByRole(container, 'offset');
  assert.equal(offsetAfter, offsetNode, 'поле сдвига пересоздано — регрессия в других полях');
  assert.equal(offsetAfter.value, '45');

  // Тумблер уведомлений: смена состояния отражается, узел стабилен.
  const notify = findByRole(container, 'notify');
  assert.ok(notify, 'нет тумблера уведомлений');
  const notifyNode = notify;
  notify.checked = false;
  notify.dispatch('change');
  await tick();
  const notifyAfter = findByRole(container, 'notify');
  assert.equal(notifyAfter, notifyNode, 'тумблер уведомлений пересоздан');
  assert.equal(notifyAfter.checked, false, 'тумблер не обновился');
});

test('матрица обновляет подписи квадрантов после изменения категорий', async () => {
  const listeners = new Map();
  globalThis.addEventListener = (type, fn) => {
    if (!listeners.has(type)) listeners.set(type, []);
    listeners.get(type).push(fn);
  };
  globalThis.dispatchEvent = (event) => {
    for (const fn of listeners.get(event.type) ?? []) fn(event);
    return true;
  };
  globalThis.CustomEvent = class CustomEvent {
    constructor(type) { this.type = type; }
  };
  globalThis.localStorage = makeStorage();

  const { createBacklogScreen } = await import('../src/screens/backlog/index.js');
  const { saveUserPriorities, DEFAULT_PRIORITIES } = await import('../src/lib/user-priorities.js');

  const tasks = [makeTask()];
  const container = new TestNode('main');
  const client = {
    async get(path) {
      if (path === '/tasks') return { tasks: [...tasks], cursor: null, hasMore: false };
      if (path === '/tasks/counts') return { all: 1, done: 0, p0: 0, p1: 1, p2: 0, p3: 0 };
      throw new Error(`unexpected path: ${path}`);
    },
    async patch() { return {}; },
    async del() {},
  };

  const screen = createBacklogScreen({ client, container, view: 'matrix' });
  await screen.mount();
  await waitFor(() => walk(container).some((n) => n.textContent && n.textContent.includes('Срочно')));

  const saved = saveUserPriorities([
    { position: 0, name: 'дорого', negativeName: 'не дорого', isActive: true },
    { position: 1, name: 'важно-два', negativeName: 'не важно', isActive: true },
  ]);
  assert.ok(saved.ok, 'сохранение категорий прошло');

  await waitFor(() => walk(container).some((n) => n.textContent && n.textContent.includes('дорого + важно-два')));
  const matrixText = walk(container).map((n) => n.textContent).join(' ');
  assert.match(matrixText, /дорого \+ важно-два/, 'матрица не показала новую подпись квадранта');
  assert.match(matrixText, /важно-два, не дорого/, 'матрица не показала вторую подпись квадранта');
  assert.doesNotMatch(matrixText, /Срочно \+ Важно/, 'матрица не обновилась (дефолтные подписи остались)');
});
