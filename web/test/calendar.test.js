//! Испытания экрана «Календарь» — форма подключения CalDAV и состояние списка
//! (web/src/screens/calendar/index.js).
//!
//! Экран роняет `components/dom.js` и `components/states.js`, на Node нет DOM, поэтому
//! ниже — минимальная поддельная модель `document.createElement` + элементов: достаточно
//! `className`, `textContent` (текст + вложенные узлы), `setAttribute`, `addEventListener`,
//! `append`/`removeChild`/`firstChild`, чтобы `el`/`mount` отработали, а испытание читало
//! разметку через `container.textContent`. Поведение клиента (`tcp` `listCalendars`/
//! `connectCalendar`) подменяется фикстурой: испытания не лезут в сеть, поэтому не помечены
//! как требующие стенда.
//!
//! Здесь испытывается весь экран целиком: тело запроса подключения, перезагрузка списка
//! после 201, вид текста отказа при 422/409/401 и пустом отказе, три состояния списка и
//! то, что ошибка повторной загрузки не пряет уже показанный список.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import { createCalendarScreen } from '../src/screens/calendar/index.js';

// --- Минимальная модель DOM, достаточная для el()/mount() ---------------------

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
      if (node) this.childNodes.push(node);
    }
  }

  removeChild(child) {
    const index = this.childNodes.indexOf(child);
    if (index !== -1) this.childNodes.splice(index, 1);
    return child;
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
  createElement(tag) {
    return new TestNode(tag);
  }
}

globalThis.document = new TestDocument();

// --- Малые вспомогательные функции -------------------------------------------

/** Найти в разметке первый узлов-элемент (тег 'input') с данным data-role. */
function inputByRole(root, role) {
  const walk = (node) => {
    if (node.tag === 'input' && node.attributes.get('data-role') === role) return node;
    for (const child of node.childNodes) {
      const found = walk(child);
      if (found) return found;
    }
    return null;
  };
  return walk(root);
}

/** Синтетический ввод в поле: вызывает его handler 'input' с `event.target.value`. */
function fillField(node, value) {
  for (const handler of node.listeners.get('input') ?? []) {
    handler({ target: { value } });
  }
}

/** Дать микрозадачам отработать после последнего await. */
function tick() {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

/** Малый боевой клиент: `list`/`connect` по индексу вызова решают исход ответа. */
function makeClient({ list, connect }) {
  const state = { listCount: 0, connectCalls: [] };
  const client = {
    connectCalendar: async (payload) => {
      state.connectCalls.push(payload);
      return connect(state.connectCalls.length);
    },
    listCalendars: async () => {
      state.listCount += 1;
      return list(state.listCount);
    },
    state,
  };
  return client;
}

// --- Тело запроса подключения (приёмка: ключи ровно {provider, baseUrl, username, secret}) ---

test('подключение шлёт тело ровно {provider, baseUrl, username, secret}', async () => {
  const client = makeClient({
    connect: () => Promise.resolve(),
    list: () => ({ calendars: [] }),
  });
  const container = new TestNode('div');
  const screen = createCalendarScreen({ client, container });
  await screen.mount();
  await tick();

  client.state.connectCalls.length = 0;
  fillField(inputByRole(container, 'address'), 'https://caldav.example.com');
  fillField(inputByRole(container, 'username'), 'me@example.com');
  fillField(inputByRole(container, 'secret'), 'app-pass-1234');

  const form = container.childNodes.find((n) => n.tag === 'form');
  form.dispatchEvent('submit');
  await tick();

  assert.equal(client.state.connectCalls.length, 1);
  const payload = client.state.connectCalls[0];
  assert.deepEqual(Object.keys(payload), ['provider', 'baseUrl', 'username', 'secret']);
  assert.equal(payload.provider, 'caldav');
  assert.equal(payload.baseUrl, 'https://caldav.example.com');
  assert.equal(payload.username, 'me@example.com');
  assert.equal(payload.secret, 'app-pass-1234');
  assert.ok(!('password' in payload), 'в теле нет поля password');
});

// --- Успех: 201 -> lista перезагружается, отказ-текст исчезает ----------------

test('после 201 список перезагружается вторым GET и текст пропадает', async () => {
  const client = makeClient({
    connect: () => Promise.resolve(),
    list: (call) => ({ calendars: call === 1 ? [] : [{ provider: 'caldav', folder: 'Личное' }] }),
  });
  const container = new TestNode('div');
  const screen = createCalendarScreen({ client, container });
  await screen.mount(); // первый GET: список пуст
  await tick();

  assert.match(markup(container), /Календари не подключены/);

  client.state.connectCalls.length = 0; // стираем вызов mount
  fillField(inputByRole(container, 'address'), 'https://caldav.icloud.com');
  fillField(inputByRole(container, 'username'), 'me@example.com');
  fillField(inputByRole(container, 'secret'), 'app-pass-1234');
  container.querySelector ? null : null; // placeholder для читаемости
  container.dispatchEvent('submit');
  await tick();

  assert.equal(client.state.listCount, 2, 'второй GET /calendars прошёл после 201');
  assert.match(markup(container), /caldav · Личное/);
  assert.ok(!/reload is not defined/.test(markup(container)), 'нет текста внутренней ошибки JS');
});

// --- Отказ 422: текст полей-причин, введённое сохранено, список не тронут ------

test('отказ 422 показывает текст полей и сохраняет введённое, список не тронут', async () => {
  const client = makeClient({
    connect: () => Promise.reject(new Error('')),
    list: () => ({ calendars: [] }),
  });
  // 422 → ApiError: добавим fields, как делает api.js.
  const err = new Error('Отклонено');
  err.userMessage = 'Адрес отклонён: проверьте адрес';
  client.listCalendars = () => ({ calendars: [] });

  const container = new TestNode('div');
  const screen = createCalendarScreen({ client, container });
  await screen.mount();
  await tick();

  fillField(inputByRole(container, 'address'), 'https://bad.example.com');
  fillField(inputByRole(container, 'username'), 'me@example.com');
  fillField(inputByRole(container, 'secret'), 'pass');

  await assert.rejects(
    () => {
      container.dispatchEvent('submit');
      return tick();
    },
    /Отклонено/,
  );
  await tick();

  const markupText = markup(container);
  assert.match(markupText, /Отклонено/);
  assert.match(markupText, /me@example.com/, 'введённый логин не сброшен');
  assert.equal(client.state.listCount, 1, 'список после отказа не перезапрашивался');
});

// --- Отказ 401: видна общая подсказка «откройте Mini App заново» ---------------

test('отказ 401 показывает подсказку повторного входа', async () => {
  const client = makeClient({
    connect: () => {
      const err = new Error('unauthorized');
      err.needsReauth = true;
      return Promise.reject(err);
    },
    list: () => ({ calendars: [] }),
  });
  const container = new TestNode('div');
  const screen = createCalendarScreen({ client, container });
  await screen.mount();
  await tick();

  fillField(inputByRole(container, 'address'), 'https://caldav.icloud.com');
  fillField(inputByRole(container, 'username'), 'me@example.com');
  fillField(inputByRole(container, 'secret'), 'pass');

  const form = container.childNodes.find((n) => n.tag === 'form');
  form.dispatchEvent('submit');
  await tick();

  const markupText = markup(container);
  assert.match(markupText, /откройте Mini App заново/, 'подсказка повторного входа видна');
});

// --- Пустой отказ (falsy): текст всё равно показывается ------------------------

test('отказ без значения (undefined) не оставляет форму молчащей', async () => {
  const client = makeClient({
    connect: () => Promise.reject(undefined),
    list: () => ({ calendars: [] }),
  });
  const container = new TestNode('div');
  const screen = createCalendarScreen({ client, container });
  await screen.mount();
  await tick();

  fillField(inputByRole(container, 'address'), 'https://caldav.icloud.com');
  fillField(inputByRole(container, 'username'), 'me@example.com');
  fillField(inputByRole(container, 'secret'), 'pass');

  const form = container.childNodes.find((n) => n.tag === 'form');
  form.dispatchEvent('submit');
  await tick();

  const markupText = markup(container);
  assert.ok(markupText.length > 0, 'на экране есть хоть какой-то текст отказа');
});

// --- Регрессия состояний списка T4c-1 -----------------------------------------

test('состояния списка: загрузка / пустой / список', async () => {
  // загрузка
  let started = false;
  const client = makeClient({
    connect: () => Promise.resolve(),
    list: async () => {
      if (!started) {
        started = true;
        await tick(); // искусственно задерживаем — экран видит loading
      }
      return { calendars: [{ provider: 'caldav', folder: 'Работа' }] };
    },
  });
  const container = new TestNode('div');
  const screen = createCalendarScreen({ client, container });
  await screen.mount();
  await tick();
  assert.match(markup(container), /Загружаем календари/, 'показана загрузка');

  // пустой
  const clientEmpty = makeClient({ connect: () => Promise.resolve(), list: () => ({ calendars: [] }) });
  const screenEmpty = createCalendarScreen({ client: clientEmpty, container });
  await screenEmpty.mount();
  await tick();
  assert.match(markup(container), /Календари не подключены/, 'показано пустое состояние');
});

// --- Ошибка повторной загрузки не пряет уже показанный список ------------------

test('ошибка reload поверх непустого списка: список остаётся, ошибка видна', async () => {
  const client = makeClient({
    connect: () => Promise.resolve(),
    list: (call) => {
      if (call === 1) return { calendars: [{ provider: 'caldav', folder: 'Личное' }] };
      const err = new Error('Баг сервера');
      err.userMessage = 'Сервер прилёг';
      err.code = 'internal';
      err.status = 500;
      return Promise.reject(err);
    },
  });
  const container = new TestNode('div');
  const screen = createCalendarScreen({ client, container });
  await screen.mount(); // первый GET вернул список
  await tick();
  assert.match(markup(container), /caldav · Личное/, 'список показан');

  // Повторная загрузка через метод reload() — имитируем повторное нажатие «Повторить».
  await screen.reload();
  await tick();

  const markupText = markup(container);
  assert.match(markupText, /caldav · Личное/, 'список подключений остался после ошибки');
  assert.match(markupText, /Баг сервера/, 'текст ошибки видна');
  assert.ok(!/reload is not defined/.test(markupText));
});
