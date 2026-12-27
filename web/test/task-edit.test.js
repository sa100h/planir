//! Bottom-sheet редактирования задачи (0.3.0-4): открывается по тапу на
//! карточку, сохраняет изменения через mock API, откатывается при ошибке.
//!
//! Регрессия дефекта: после создания задачу было невозможно изменить — в API
//! был только PATCH `/status`, экран редактирования отсутствовал.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { statusChoices } from '../src/components/statuses.js';

// Минимальный DOM (тот же паттерн, что в task-counts.test.js).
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
    (this.listeners[type] ??= []).push(handler);
  }
  dispatch(type, event = {}) {
    for (const handler of this.listeners[type] ?? []) {
      handler(event);
    }
  }
}

globalThis.document = {
  createElement: (tag) => new TestNode(tag),
};

function findAll(node, tag) {
  const out = [];
  for (const child of node.children) {
    if (child.tagName === tag) out.push(child);
    out.push(...findAll(child, tag));
  }
  return out;
}

function findAllByClass(node, className) {
  const out = [];
  for (const child of node.children) {
    if (child.className && child.className.split(' ').includes(className)) out.push(child);
    out.push(...findAllByClass(child, className));
  }
  return out;
}

function findEl(container, predicate) {
  const all = [];
  (function visit(node) {
    all.push(node);
    for (const child of node.children) visit(child);
  })(container);
  return all.find(predicate);
}

async function waitFor(predicate, tries = 100) {
  for (let i = 0; i < tries; i++) {
    if (predicate()) return;
    await new Promise((resolve) => setTimeout(resolve, 2));
  }
  throw new Error('condition not met');
}

function makeTask(overrides = {}) {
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
    ...overrides,
  };
}

function defaultCategories() {
  return [
    { id: 'cat-1', name: 'дом' },
    { id: 'cat-2', name: 'работа' },
    { id: 'cat-3', name: 'личное' },
  ];
}

function baseClient(tasks, calls = [], categories = defaultCategories()) {
  return {
    async get(path) {
      if (path === '/tasks') {
        return { tasks: [...tasks], cursor: null, hasMore: false };
      }
      if (path === '/tasks/counts') {
        return { all: tasks.length, done: 0, p0: 0, p1: 0, p2: 0, p3: 0 };
      }
      if (path === '/categories') {
        return { categories };
      }
      throw new Error(`unexpected path: ${path}`);
    },
    async patch(path, body) {
      calls.push({ path, body });
      const match = path.match(/^\/tasks\/([^/]+)(\/status)?$/);
      if (!match) throw new Error(`unexpected path: ${path}`);
      const task = tasks.find((item) => item.id === match[1]);
      if (!task) throw new Error(`missing task: ${path}`);
      Object.assign(task, body);
      return { ...task, updatedAt: new Date().toISOString() };
    },
    async del(path) {
      calls.push({ path });
      const match = path.match(/^\/tasks\/([^/]+)$/);
      if (!match) throw new Error(`unexpected path: ${path}`);
      const index = tasks.findIndex((item) => item.id === match[1]);
      if (index >= 0) tasks.splice(index, 1);
      return {};
    },
  };
}

async function makeScreen(tasks, calls = []) {
  const container = new TestNode('main');
  const { createBacklogScreen } = await import('../src/screens/backlog/index.js');
  const screen = createBacklogScreen({ client: baseClient(tasks, calls), container });
  await screen.mount();
  await waitFor(() => findAll(container, 'li').length > 0);
  return { screen, container };
}

async function openSheet(container, taskId) {
  const card = findEl(container, (node) => node.attrs && node.attrs['data-task-id'] === taskId);
  assert.ok(card, `карточка ${taskId} присутствует`);
  card.dispatch('click');
  await waitFor(() => findAllByClass(container, 'sheet-edit').length > 0);
}

async function changeTitle(container, value) {
  const input = findEl(container, (node) => node.tagName === 'input' && node.attrs.name === 'title');
  assert.ok(input, 'поле названия присутствует');
  input.value = value;
  input.dispatch('input', { target: input });
}

async function save(container) {
  const button = findAll(container, 'button').find((node) => node.textContent.includes('Сохранить'));
  assert.ok(button, 'кнопка «Сохранить» присутствует');
  button.dispatch('click');
}

test('bottom-sheet открывается по тапу на карточку', async () => {
  const { container } = await makeScreen([makeTask()]);

  await openSheet(container, 'task-1');

  const sheet = findAllByClass(container, 'sheet-edit')[0];
  assert.ok(sheet, 'sheet-edit присутствует');
  const input = findEl(container, (node) => node.tagName === 'input' && node.attrs.name === 'title');
  assert.equal(input.value, 'Первая задача', 'черновик синхронизирован с задачей');

  // Ошибок нет, видны кнопки статуса.
  const statusButtons = findAll(container, 'button').filter((node) => node.className.split(' ').includes('button-status'));
  assert.ok(statusButtons.length > 0, 'есть кнопки статуса');
});

test('bottom-sheet сохраняет изменения через API', async () => {
  const tasks = [makeTask()];
  const calls = [];
  const { container } = await makeScreen(tasks, calls);

  await openSheet(container, 'task-1');
  await changeTitle(container, 'Первая задача — обновлено');
  await save(container);

  await waitFor(() => calls.some((call) => call.path === '/tasks/task-1'));
  const call = calls.find((call) => call.path === '/tasks/task-1');
  assert.equal(call.body.title, 'Первая задача — обновлено');
  assert.equal(call.body.description, 'Описание задачи');

  // Список обновился без перезагрузки, sheet закрыт.
  await waitFor(() => findAllByClass(container, 'sheet-edit').length === 0);
  await waitFor(() => findAll(container, 'h3').some((node) => node.textContent === 'Первая задача — обновлено'));
});

test('bottom-sheet откатывается при ошибке', async () => {
  const tasks = [makeTask()];
  const calls = [];
  const container = new TestNode('main');
  const { createBacklogScreen } = await import('../src/screens/backlog/index.js');
  const failingClient = {
    async get(path) {
      if (path === '/tasks') return { tasks: [...tasks], cursor: null, hasMore: false };
      if (path === '/tasks/counts') return { all: 1, done: 0, p0: 0, p1: 1, p2: 0, p3: 0 };
      throw new Error(`unexpected path: ${path}`);
    },
    async patch(path, body) {
      calls.push({ path, body });
      const error = new Error('generic failure');
      error.userMessage = 'Слишком длинное название.';
      throw error;
    },
    async del() {},
  };
  const screen = createBacklogScreen({ client: failingClient, container });
  await screen.mount();
  await waitFor(() => findAll(container, 'li').length > 0);

  await openSheet(container, 'task-1');
  await changeTitle(container, 'Слишком длинное название нового вида');
  await save(container);

  // Sheet остаётся открытым, список откатился к старому заголовку.
  await waitFor(() => findAllByClass(container, 'sheet-edit').length > 0);
  assert.equal(tasks[0].title, 'Первая задача', 'задача в списке возвращена');
  const errorBlock = findAllByClass(container, 'state-error')[0];
  assert.ok(errorBlock, 'есть блок ошибки');
  assert.match(errorBlock.textContent, /Слишком длинное название/);
});

test('bottom-sheet меняет приоритет и статус', async () => {
  const tasks = [makeTask()];
  const calls = [];
  const { container } = await makeScreen(tasks, calls);

  await openSheet(container, 'task-1');

  // Приоритет: оси — «срочно» (позиция 0) включена, «важно» (позиция 1) выключена → 2.
  const axisBoxes = findAll(container, 'input').filter(
    (node) => node.attrs.type === 'checkbox' && node.attrs.name === 'axis-0',
  );
  assert.ok(axisBoxes.length > 0, 'галочка оси 0 присутствует');
  const axis0 = axisBoxes[0];
  // Задача по умолчанию priority 1 → {0: false, 1: true}: снять ось 1 и включить ось 0.
  axis0.checked = true;
  axis0.dispatch('change', { target: { checked: true } });
  const axis1 = findAll(container, 'input').find(
    (node) => node.attrs.type === 'checkbox' && node.attrs.name === 'axis-1',
  );
  axis1.checked = false;
  axis1.dispatch('change', { target: { checked: false } });

  // Статус → В работу (метка берётся из того же словаря, что и в UI).
  const doingLabel = statusChoices('todo').find((choice) => choice.status === 'doing').label;
  const doing = findAll(container, 'button').find((node) => node.className.split(' ').includes('button-status') && node.textContent === doingLabel);
  assert.ok(doing, 'кнопка перехода в «В работу» присутствует');
  doing.dispatch('click');

  await waitFor(() => calls.some((call) => call.path === '/tasks/task-1/status'));
  const statusCall = calls.find((call) => call.path === '/tasks/task-1/status');
  assert.equal(statusCall.body.status, 'doing');

  await save(container);
  await waitFor(() => calls.some((call) => call.path === '/tasks/task-1'));
  const patch = calls.find((call) => call.path === '/tasks/task-1');
  assert.equal(patch.body.priority, 2, 'приоритет отправлен (ось 0 → 2)');
  assert.equal(patch.body.status, undefined, 'статус PATCH /tasks/{id} не меняет');
});

test('bottom-sheet редактирует категорию существующей задачи (регресс)', async () => {
  const tasks = [makeTask({ tags: ['дом'] })];
  const calls = [];
  const { container } = await makeScreen(tasks, calls);

  await openSheet(container, 'task-1');

  const tagCheckboxes = () =>
    findAll(container, 'input').filter((node) => node.attrs.type === 'checkbox' && node.attrs.name === 'tags');

  assert.ok(
    tagCheckboxes().some((node) => node.value === 'дом' && node.checked),
    'тег «дом» из задачи уже отмечен',
  );
  // ожидаем, пока справочник категорий наконец загрузится и вогнётся в sheet
  await waitFor(() => tagCheckboxes().some((node) => node.value === 'работа'));
  const workBox = tagCheckboxes().find((node) => node.value === 'работа');
  assert.ok(workBox, 'категория «работа» доступна в форме');
  workBox.checked = true;
  workBox.dispatch('change');

  await save(container);
  await waitFor(() => calls.some((call) => call.path === '/tasks/task-1'));
  const call = calls.find((call) => call.path === '/tasks/task-1');
  assert.deepEqual(
    [...call.body.tags].sort(),
    ['дом', 'работа'].sort(),
    'PATCH несёт новые теги',
  );

  // Регресс: правка видна в списке сразу после сохранения.
  await waitFor(() =>
    findAll(container, 'span').some((node) => node.textContent === '#работа'),
  );
  assert.ok(
    findAll(container, 'span').some((node) => node.textContent === '#дом'),
    'старый тег «дом» тоже виден в списке',
  );
});

test('bottom-sheet сохраняет пустое поле категорий (снять тег)', async () => {
  const tasks = [makeTask({ tags: ['дом'] })];
  const calls = [];
  const { container } = await makeScreen(tasks, calls);

  await openSheet(container, 'task-1');

  const houseBox = findAll(container, 'input').find(
    (node) => node.attrs.type === 'checkbox' && node.attrs.name === 'tags' && node.value === 'дом',
  );
  assert.ok(houseBox && houseBox.checked, 'тег «дом» отмечен');
  houseBox.checked = false;
  houseBox.dispatch('change');

  await save(container);
  await waitFor(() => calls.some((call) => call.path === '/tasks/task-1'));
  const call = calls.find((call) => call.path === '/tasks/task-1');
  assert.deepEqual(call.body.tags, [], 'PATCH несёт пустой список тегов');

  await waitFor(() => findAll(container, 'span').some((node) => node.textContent === 'Первая задача') === false || findAll(container, 'span').every((node) => node.textContent !== '#дом'));
  assert.ok(
    !findAll(container, 'span').some((node) => node.textContent === '#дом'),
    'тег «дом» исчез из списка',
  );
});
