//! Испытания экрана «Календарь» — форма подключения CalDAV и состояние списка
//! (web/src/screens/calendar/index.js).
//!
//! Экран роняет `components/dom.js` и `components/states.js`, на Node нет DOM, поэтому
//! ниже — минимальная поддельная модель `document.createElement` + элементов: достаточно
//! `className`, `textContent` (текст + вложенные узлы), `setAttribute`, `addEventListener`,
//! `append`/`removeChild`/`firstChild`, чтобы `el`/`mount` отработали, а испытание читало
//! разметку через `textContent`. Поведение клиента (`listCalendars`/`connectCalendar`)
//! подменяется фикстурой: испытания не лезут в сеть, поэтому не помечены как требующие
//! стенда.
//!
//! Здесь испытывается весь экран целиком: тело запроса подключения, перезагрузка списка
//! после 201, вид текста отказа при 422/409/401 и пустом отказе, три состояния списка и
//! то, что ошибка повторной загрузки оставляет уже показанный список.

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

  /** Убрать узла из родительского списка. */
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

  /** Вызвать все обработчики данного события с пустым event-объектом. */
  dispatchEvent() {
    for (const handler of this.listeners.get('submit') ?? []) handler({ preventDefault() {} });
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

globalThis.document = new TestDocument();

// --- Малые вспомогательные функции -------------------------------------------

/** Найти в разметке первый input с данным data-role (любой вложенности). */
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

/** Малый боевой клиент: `list`/`connect`/`sync`/`delete` по индексу вызова решают исход ответа. */
function makeClient({ list, connect, sync = () => Promise.resolve(), delete: deleteFn = () => Promise.resolve(), patch = () => Promise.resolve() }) {
  const state = { listCount: 0, connectCalls: [], syncCalls: [], deleteCalls: [], patchCalls: [] };
  const client = {
    connectCalendar: async (payload) => {
      state.connectCalls.push(payload);
      return connect(state.connectCalls.length);
    },
    listCalendars: async () => {
      state.listCount += 1;
      return list(state.listCount);
    },
    syncCalendar: async (id) => {
      state.syncCalls.push(id);
      return sync(id);
    },
    deleteCalendar: async (id) => {
      state.deleteCalls.push(id);
      return deleteFn(id);
    },
    patchCalendar: async (id, patchData) => {
      state.patchCalls.push({ id, patchData });
      return patch(id, patchData);
    },
    state,
  };
  return client;
}

/** Развернуть текст всей разметки (для макросных утверждений). */
function markup(container) {
  return container.textContent;
}

/** Найти в разметке все узлы отказа (`role="alert"`), любой вложенности. */
function alertNodes(root) {
  const found = [];
  const walk = (node) => {
    if (node.attributes?.get?.('role') === 'alert') found.push(node);
    for (const child of node.childNodes) walk(child);
  };
  walk(root);
  return found;
}

/** Найти в разметке первый form (любой вложенности). */
function formByRole(root) {
  const walk = (node) => {
    if (node.tag === 'form') return node;
    for (const child of node.childNodes) {
      const found = walk(child);
      if (found) return found;
    }
    return null;
  };
  return walk(root);
}

// --- Тело запроса подключения (приёмка: ключи ровно {provider, baseUrl, username, secret}) ---

test('подключение шлёт тело ровно {provider, baseUrl, username, secret, accessMode}', async () => {
  const client = makeClient({
    connect: () => Promise.resolve(),
    list: () => ({ calendars: [] }),
  });
  const container = new TestNode('div');
  const screen = createCalendarScreen({ client, container });
  await screen.mount();
  await tick();

  fillField(inputByRole(container, 'address'), 'https://caldav.example.com');
  fillField(inputByRole(container, 'username'), 'me@example.com');
  fillField(inputByRole(container, 'secret'), 'app-pass-1234');

  formByRole(container).dispatchEvent('submit');
  await tick();

  assert.equal(client.state.connectCalls.length, 1);
  const payload = client.state.connectCalls[0];
  assert.deepEqual(Object.keys(payload), ['provider', 'baseUrl', 'username', 'secret', 'accessMode']);
  assert.equal(payload.provider, 'caldav');
  assert.equal(payload.baseUrl, 'https://caldav.example.com');
  assert.equal(payload.username, 'me@example.com');
  assert.equal(payload.secret, 'app-pass-1234');
  assert.equal(payload.accessMode, 'write');
  assert.ok(!('password' in payload), 'в теле нет поля password');
});

test('выбор прав доступа read меняет accessMode в теле подключения', async () => {
  const client = makeClient({
    connect: () => Promise.resolve(),
    list: () => ({ calendars: [] }),
  });
  const container = new TestNode('div');
  const screen = createCalendarScreen({ client, container });
  await screen.mount();
  await tick();

  const radio = inputByRole(container, 'access-read');
  radio.checked = true;
  for (const handler of radio.listeners.get('change') ?? []) handler({ target: radio });

  fillField(inputByRole(container, 'address'), 'https://caldav.example.com');
  fillField(inputByRole(container, 'username'), 'me@example.com');
  fillField(inputByRole(container, 'secret'), 'app-pass-1234');
  formByRole(container).dispatchEvent('submit');
  await tick();

  assert.equal(client.state.connectCalls.length, 1);
  assert.equal(client.state.connectCalls[0].accessMode, 'read');
});

// --- Успех: 201 -> список перезагружается, текст отказа не появляется --------

test('после 201 список перезагружается вторым GET и текст отказа нет', async () => {
  const client = makeClient({
    connect: () => Promise.resolve(),
    list: (call) => ({ calendars: call === 1 ? [] : [{ provider: 'caldav', folder: 'Личное' }] }),
  });
  const container = new TestNode('div');
  const screen = createCalendarScreen({ client, container });
  await screen.mount(); // первый GET: список пуст
  await tick();

  assert.match(markup(container), /Календари не подключены/);

  fillField(inputByRole(container, 'address'), 'https://caldav.icloud.com');
  fillField(inputByRole(container, 'username'), 'me@example.com');
  fillField(inputByRole(container, 'secret'), 'app-pass-1234');
  formByRole(container).dispatchEvent('submit');
  await tick();

  assert.equal(client.state.listCount, 2, 'второй GET /calendars прошёл после 201');
  assert.match(markup(container), /caldav · Личное/);
  assert.ok(!/reload is not defined/.test(markup(container)), 'нет текста внутренней ошибки JS');
});

// --- Отказ 422: текст отказа виден, введённое сохранено, список не тронут -----

test('отказ 422 показывает текст и сохраняет введённое, список не запросается повторно', async () => {
  const client = makeClient({
    connect: () => {
      const err = new Error('Отклонено');
      err.userMessage = 'Адрес отклонён: проверьте адрес';
      return Promise.reject(err);
    },
    list: () => ({ calendars: [] }),
  });
  const container = new TestNode('div');
  const screen = createCalendarScreen({ client, container });
  await screen.mount();
  await tick();

  fillField(inputByRole(container, 'address'), 'https://bad.example.com');
  fillField(inputByRole(container, 'username'), 'me@example.com');
  fillField(inputByRole(container, 'secret'), 'pass');

  formByRole(container).dispatchEvent('submit');
  await tick();

  const markupText = markup(container);
  assert.match(markupText, /Адрес отклонён:/);
  assert.equal(inputByRole(container, 'username').getAttribute('value'), 'me@example.com',
    'введённый логин не сброшен');
  assert.equal(client.state.listCount, 1, 'список после отказа не запрашивался');
});

// --- Отказ 401: видна общая подсказка «откройте Mini App заново» ---------------

test('отказ 401 показывает подсказку повторного входа', async () => {
  const client = makeClient({
    connect: () => {
      const err = new Error('unauthorized');
      err.needsReauth = true;
      err.userMessage = 'Вход устарел';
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

  formByRole(container).dispatchEvent('submit');
  await tick();

  const markupText = markup(container);
  assert.match(markupText, /Откройте Mini App заново/, 'подсказка повторного входа видна');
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

  formByRole(container).dispatchEvent('submit');
  await tick();

  // Находка 1 ревью t_846ef88a: прежнее утверждение `markupText.length > 0` было истинно
  // по построению — на экране всегда есть подсказка над формой, подписи полей и кнопка,
  // поэтому испытание оставалось зелёным и при возврате дефекта (измерено мутацией
  // ревьюера: `state.connectError = error` → 45/45). Утверждаем конкретику: узел отказа
  // (`role="alert"`) существует и несёт запасной текст.
  const alerts = alertNodes(container);
  assert.equal(alerts.length, 1, 'показан узел отказа (role="alert")');
  assert.match(alerts[0].textContent, /Неизвестная ошибка\./, 'несёт запасной текст отказа');
});

// --- Регрессия состояний списка T4c-1 -----------------------------------------

test('состояния списка: загрузка, пустой, список, ошибка', async () => {
  // загрузка: первый GET ждёт внешнего разрешения — экран видит loading
  let resolveList;
  const firstList = new Promise((resolve) => {
    resolveList = resolve;
  });
  const clientLoading = makeClient({
    connect: () => Promise.resolve(),
    list: async () => {
      await firstList;
      return { calendars: [{ provider: 'caldav', folder: 'Работа' }] };
    },
  });
  const loadingContainer = new TestNode('div');
  const loadingScreen = createCalendarScreen({ client: clientLoading, container: loadingContainer });
  const mountLoading = loadingScreen.mount();
  await tick();
  assert.match(markup(loadingContainer), /Загружаем календари/, 'показана загрузка');
  resolveList({ calendars: [] });
  await mountLoading;

  // пустой список
  const clientEmpty = makeClient({
    connect: () => Promise.resolve(),
    list: () => ({ calendars: [] }),
  });
  const emptyContainer = new TestNode('div');
  const emptyScreen = createCalendarScreen({ client: clientEmpty, container: emptyContainer });
  await emptyScreen.mount();
  await tick();
  assert.match(markup(emptyContainer), /Календари не подключены/, 'показано пустое состояние');

  // список подключений
  const clientList = makeClient({
    connect: () => Promise.resolve(),
    list: () => ({ calendars: [{ provider: 'caldav', folder: 'Работа' }] }),
  });
  const listContainer = new TestNode('div');
  const listScreen = createCalendarScreen({ client: clientList, container: listContainer });
  await listScreen.mount();
  await tick();
  assert.match(markup(listContainer), /caldav · Работа/, 'показаны подключения');

  // ошибка (пустой список + rejected load)
  const clientError = makeClient({
    connect: () => Promise.resolve(),
    list: () => {
      const err = new Error('Баг сервера');
      err.userMessage = 'Сервер прилёг';
      return Promise.reject(err);
    },
  });
  const errorContainer = new TestNode('div');
  const errorScreen = createCalendarScreen({ client: clientError, container: errorContainer });
  await errorScreen.mount();
  await tick();
  assert.match(markup(errorContainer), /Сервер прилёг/, 'показано состояние ошибки');
});

// --- Ошибка повторной загрузки оставляет уже показанный список --------------------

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

  // Повторная загрузка через метод reload() — повторное нажатие «Повторить».
  await screen.reload();
  await tick();

  const markupText = markup(container);
  assert.match(markupText, /caldav · Личное/, 'список подключений остался после ошибки');
  assert.match(markupText, /Сервер прилёг/, 'текст ошибки видна');
  assert.ok(!/reload is not defined/.test(markupText));
});

// --- Синхронизация/отключение (P7-T4c-3) -------------------------------------

/** Кнопки по `data-role` (приёмка: `data-role` есть на sync/delete-кнопках). */
function buttonByRole(root, role) {
  const walk = (node) => {
    if (node.tag === 'button' && node.attributes?.get?.('data-role') === role) return node;
    for (const child of node.childNodes) {
      const found = walk(child);
      if (found) return found;
    }
    return null;
  };
  return walk(root);
}

/** Найти select с данным `data-role` (для access-select). */
function selectByRole(root, role) {
  const walk = (node) => {
    if (node.tag === 'select' && node.attributes?.get?.('data-role') === role) return node;
    for (const child of node.childNodes) {
      const found = walk(child);
      if (found) return found;
    }
    return null;
  };
  return walk(root);
}

/** Все кнопки с данным `data-role` (для различения строк с одинаковыми ролями). */
function buttonsByRole(root, role) {
  const found = [];
  const walk = (node) => {
    if (node.tag === 'button' && node.attributes?.get?.('data-role') === role) found.push(node);
    for (const child of node.childNodes) walk(child);
  };
  walk(root);
  return found;
}

/** Текст строки `li.calendar-item`, содержащей кнопку (её ближайшая предок-строка). */
function buttonRowFolder(btn) {
  let node = btn;
  while (node) {
    if (node.tag === 'li' && (node.className || '').includes('calendar-item')) {
      return node.textContent;
    }
    node = node.parentNode;
  }
  return null;
}

/** Нажать кнопку (реально вызывает её handler 'click'). */
function click(node) {
  for (const handler of node.listeners.get('click') ?? []) handler({});
}

/** Снять все микрозадачи. */
async function settle() {
  await tick();
  await tick();
  await tick();
}

/**
 * Нажать кнопку и дождаться, пока confirmAction/async-функции проедут все awaits.
 * confirm.js рисует fallback-панель на document.body синхронно внутри executor Promise,
 * поэтому после первого click она уже лежит на document.body.
 */
async function press(node) {
  click(node);
  await settle();
}

test('синхронизация: sync/delete-кнопки есть, sync вызывает client.syncCalendar', async () => {
  const client = makeClient({
    connect: () => Promise.resolve(),
    list: () => ({ calendars: [{ id: 'abc-123', provider: 'caldav', folder: 'Личное' }] }),
  });
  const container = new TestNode('div');
  const screen = createCalendarScreen({ client, container });
  await screen.mount();
  await tick();

  assert.ok(buttonByRole(container, 'sync'), 'кнопка синхронизации present');
  assert.ok(buttonByRole(container, 'delete'), 'кнопка отключения present');

  await press(buttonByRole(container, 'sync'));

  assert.equal(client.state.syncCalls.length, 1, 'syncCalendar вызван');
});

/** Снять confirmAction: не удаляем подключение, если пользователь отказался. */
test('отключение: на «Отмена» DELETE не вызывается', async () => {
  const client = makeClient({
    connect: () => Promise.resolve(),
    list: () => ({ calendars: [{ id: 'abc-123', provider: 'caldav', folder: 'Личное' }] }),
  });
  const container = new TestNode('div');
  const screen = createCalendarScreen({ client, container });
  await screen.mount();
  await tick();

  await press(buttonByRole(container, 'delete'));
  // Панель confirmAction лежит на document.body — жмём «Отмена».
  click(buttonByRole(document.body, 'cancel'));
  await settle();

  assert.equal(client.state.deleteCalls.length, 0, 'на «Отмена» DELETE не вызывается');
});

/**
 * По «Отмена» строка не должна замерзать: кнопка снова активна, текст
 * вернулся к исходному, DELETE не вызывался (P7-T4c-3-fix-3 — ранний return
 * был вне try/finally, и render() на этом пути не срабатывал).
 */
test('отключение: на «Отмена» строка размораживается (кнопка снова активна)', async () => {
  const client = makeClient({
    connect: () => Promise.resolve(),
    list: () => ({ calendars: [{ id: 'abc-123', provider: 'caldav', folder: 'Личное' }] }),
  });
  const container = new TestNode('div');
  const screen = createCalendarScreen({ client, container });
  await screen.mount();
  await tick();

  await press(buttonByRole(container, 'delete'));
  // Панель confirmAction лежит на document.body — жмём «Отмена».
  click(buttonByRole(document.body, 'cancel'));
  await settle();

  // DELETE не вызван (путь «Отмена»).
  assert.equal(client.state.deleteCalls.length, 0, 'на «Отмена» DELETE не вызывается');

  // Кнопка снова активна: disabled отсутствует (el не ставит атрибут,
  // когда busy=false), текст вернулся к исходному.
  const delBtn = buttonByRole(container, 'delete');
  assert.equal(delBtn.getAttribute('disabled'), undefined, 'кнопка delete снова активна');
  assert.equal(delBtn.textContent, 'Отключить', 'текст кнопки вернулся к исходному');

  // Список не сброшен и не перезагружен — данные подключения на месте.
  assert.match(markup(container), /caldav · Личное/, 'список не сброшен после «Отмена»');
});

/** Удалить подключение: confirmAction — обязательный шаг перед DELETE. */
test('отключение: delete только после подтверждения confirmAction', async () => {
  const client = makeClient({
    connect: () => Promise.resolve(),
    list: () => ({ calendars: [{ id: 'abc-123', provider: 'caldav', folder: 'Личное' }] }),
  });
  const container = new TestNode('div');
  const screen = createCalendarScreen({ client, container });
  await screen.mount();
  await tick();

  await press(buttonByRole(container, 'delete'));
  assert.equal(client.state.deleteCalls.length, 0, 'до подтверждения DELETE не вызывается');

  click(buttonByRole(document.body, 'confirm'));
  await settle();
  assert.equal(client.state.deleteCalls.length, 1, 'DELETE вызван после подтверждения');
});

test('синхронизация показана: текст «Синхронизация запущена» после успеха', async () => {
  const client = makeClient({
    connect: () => Promise.resolve(),
    list: () => ({ calendars: [{ id: 'abc-123', provider: 'caldav', folder: 'Личное' }] }),
  });
  const container = new TestNode('div');
  const screen = createCalendarScreen({ client, container });
  await screen.mount();
  await tick();

  await press(buttonByRole(container, 'sync'));

  assert.equal(client.state.syncCalls.length, 1, 'syncCalendar вызван');
  assert.match(markup(container), /Синхронизация запущена/, 'текст запущенной синхронизации виден');
  assert.equal(client.state.listCount, 2, 'список перезагружен после sync');
});

// --- Находка ревью 1: отказ sync/delete показывает текст и размораживает строку --

test('отказ sync показывает текст отказа и возвращает кнопку в исходное состояние', async () => {
  const client = makeClient({
    connect: () => Promise.resolve(),
    sync: () => {
      const err = new Error('Отказ сервера');
      err.userMessage = 'Синхронизация невозможна: проверьте подключение';
      return Promise.reject(err);
    },
    list: () => ({ calendars: [{ id: 'abc-123', provider: 'caldav', folder: 'Личное' }] }),
  });
  const container = new TestNode('div');
  const screen = createCalendarScreen({ client, container });
  await screen.mount();
  await tick();

  await press(buttonByRole(container, 'sync'));
  await tick();

  // Текст отказа виден в блоке role="alert".
  const alerts = alertNodes(container);
  assert.equal(alerts.length, 1, 'показан ровно один узел отказа');
  assert.match(alerts[0].textContent, /Синхронизация невозможна/, 'текст userMessage показан');

  // Кнопка sync снова активна и текст вернулся к исходному. disabled отсутствует
  // (el не ставит атрибут, когда busy=false), поэтому active = атрибут absent.
  const syncBtn = buttonByRole(container, 'sync');
  assert.equal(syncBtn.getAttribute('disabled'), undefined, 'кнопка sync снова активна');
  assert.equal(syncBtn.textContent, 'Синхронизировать', 'текст кнопки вернулся к исходному');

  // Список не сбрасывался — данные подключения на месте.
  assert.match(markup(container), /caldav · Личное/, 'список не сброшен после отказа');
});

test('отказ delete показывает текст отказа и возвращает кнопку в исходное состояние', async () => {
  const client = makeClient({
    connect: () => Promise.resolve(),
    list: () => ({ calendars: [{ id: 'abc-123', provider: 'caldav', folder: 'Личное' }] }),
    delete: () => {
      const err = new Error('Отказ удаления');
      err.userMessage = 'Нельзя удалить: используются события';
      return Promise.reject(err);
    },
  });
  const container = new TestNode('div');
  const screen = createCalendarScreen({ client, container });
  await screen.mount();
  await tick();

  await press(buttonByRole(container, 'delete'));
  click(buttonByRole(document.body, 'confirm'));
  await settle();

  const alerts = alertNodes(container);
  assert.equal(alerts.length, 1, 'показан ровно один узел отказа');
  assert.match(alerts[0].textContent, /Нельзя удалить/, 'текст userMessage показан');

  const delBtn = buttonByRole(container, 'delete');
  assert.equal(delBtn.getAttribute('disabled'), undefined, 'кнопка delete снова активна');
  assert.equal(delBtn.textContent, 'Отключить', 'текст кнопки вернулся к исходному');

  // DELETE-запрос не добавился в список вызовов (отказ прошёл по catch, не через finally-заметку).
  assert.equal(client.state.deleteCalls.length, 1, 'DELETE всё равно один раз отправился');
});

// --- Находка ревью 2: флаг занятости держится по множеству id ------------------

test('флаг занятости держится при перекрытых запросах по разным подключениям', async () => {
  let resolveFirst;
  const firstSync = new Promise((resolve) => {
    resolveFirst = resolve;
  });
  const client = makeClient({
    connect: () => Promise.resolve(),
    list: () => ({
      calendars: [
        { id: 'id-1', provider: 'caldav', folder: 'Личное' },
        { id: 'id-2', provider: 'caldav', folder: 'Работа' },
      ],
    }),
    sync: (id) => {
      if (id === 'id-1') {
        return firstSync.then(() => ({ ok: true }));
      }
      return Promise.resolve({ ok: true });
    },
  });
  const container = new TestNode('div');
  const screen = createCalendarScreen({ client, container });
  await screen.mount();
  await tick();

  // Запуск sync по id-1 — запрос «повисает» на firstSync.
  await press(buttonByRole(container, 'sync'));
  // Микрозадачи отработали, но первый sync ещё не завершён (ждёт resolve).
  await tick();

  // Вторая строка: кнопка синхронизации активна — флаг id-1 её не блокирует.
  // Кнопки sync идентичны, поэтому привязываем их к строке: ищем кнопку внутри
  // li.calendar-item, текст которой содержит нужный folder.
  const syncButtons = buttonsByRole(container, 'sync');
  assert.equal(syncButtons.length, 2, 'обе кнопки sync отрисованы');
  const id1Btn = syncButtons.find((b) => buttonRowFolder(b)?.includes('Личное'));
  const id2Btn = syncButtons.find((b) => buttonRowFolder(b)?.includes('Работа'));
  assert.equal(id1Btn.getAttribute('disabled'), 'disabled', 'sync id-1 заблокирован запросом в полёте');
  assert.equal(id2Btn.getAttribute('disabled'), undefined, 'sync id-2 активен — занятость не перекрылась');

  // Жмём sync по id-2: он должен дойти до client.syncCalendar, потому что
  // занятость id-1 хранится в Set и не перекрывает другой id.
  press(id2Btn);

  // Своя разметка после старта id-2 обязана держать id-1 заблокированным.
  const afterSecond = buttonsByRole(container, 'sync');
  const id1After = afterSecond.find((b) => buttonRowFolder(b)?.includes('Личное'));
  assert.equal(id1After.getAttribute('disabled'), 'disabled', 'id-1 всё ещё заблокирован после старта id-2');
  // Программный повтор по id-1 (мимо disabled) не должен дойти до клиента.
  click(id1After);
  assert.equal(client.state.syncCalls.filter((id) => id === 'id-1').length, 1, 'повтор по id-1 не прошёл');
  assert.equal(client.state.syncCalls.filter((id) => id === 'id-2').length, 1, 'syncCalendar id-2 вызван один раз');

  // Разрешаем первый sync — оба окна закрываются.
  resolveFirst();
  await settle();
  assert.equal(client.state.syncCalls.length, 2, 'всего два sync-вызова, ни одного дубликата');
});

// --- Блокер 2 ревью t_60c3425c: write → read требует confirmAction ----------------

/** Очистить document.body от остатков confirm-панелей предыдущих тестов. */
function cleanBody() {
  while (document.body.childNodes.length > 0) {
    document.body.removeChild(document.body.childNodes[0]);
  }
}

/**
 * write → read: понижение прав должно требовать confirmAction.
 * Без подтверждения PATCH не вызывается.
 */
test('права: write → read требует подтверждения confirmAction', async () => {
  cleanBody();
  const client = makeClient({
    connect: () => Promise.resolve(),
    list: () => ({ calendars: [{ id: 'cal-1', provider: 'caldav', folder: 'Личное', accessMode: 'write' }] }),
  });
  const container = new TestNode('div');
  const screen = createCalendarScreen({ client, container });
  await screen.mount();
  await tick();

  // Находим select прав доступа и меняем на read.
  const select = selectByRole(container, 'access-select');
  assert.ok(select, 'select [data-role="access-select"] не найден');
  select.value = 'read';
  for (const handler of select.listeners.get('change') ?? []) handler({ target: select });
  await settle();

  // confirmAction должен быть показан — панель на document.body.
  // Проверяем, что кнопка confirm появилась (значит confirmAction отрисован).
  const confirmBtn = buttonByRole(document.body, 'confirm');
  assert.ok(confirmBtn, 'confirmAction не показан при write → read');
  assert.match(document.body.textContent, /События на сервере не удалятся/, 'в confirmAction нет текста «События на сервере не удалятся»');

  // Отменяем — PATCH не вызывается.
  click(buttonByRole(document.body, 'cancel'));
  await settle();
  assert.equal(client.state.patchCalls.length, 0, 'на «Отмена» PATCH не вызывается');
});

/**
 * write → read с подтверждением: PATCH вызывается с правильным телом.
 */
test('права: write → read после подтверждения вызывает patchCalendar', async () => {
  cleanBody();
  const client = makeClient({
    connect: () => Promise.resolve(),
    list: () => ({ calendars: [{ id: 'cal-1', provider: 'caldav', folder: 'Личное', accessMode: 'write' }] }),
  });
  const container = new TestNode('div');
  const screen = createCalendarScreen({ client, container });
  await screen.mount();
  await tick();

  const select = selectByRole(container, 'access-select');
  select.value = 'read';
  for (const handler of select.listeners.get('change') ?? []) handler({ target: select });
  await settle();

  // Подтверждаем.
  click(buttonByRole(document.body, 'confirm'));
  await settle();

  assert.equal(client.state.patchCalls.length, 1, 'после подтверждения PATCH вызван один раз');
  assert.equal(client.state.patchCalls[0].id, 'cal-1', 'PATCH отправлен для cal-1');
  assert.equal(client.state.patchCalls[0].patchData.accessMode, 'read', 'тело PATCH содержит accessMode: read');
});

/**
 * read_write → read: понижение требует подтверждения.
 */
test('права: read_write → read требует подтверждения', async () => {
  cleanBody();
  const client = makeClient({
    connect: () => Promise.resolve(),
    list: () => ({ calendars: [{ id: 'cal-1', provider: 'caldav', folder: 'Личное', accessMode: 'read_write' }] }),
  });
  const container = new TestNode('div');
  const screen = createCalendarScreen({ client, container });
  await screen.mount();
  await tick();

  const select = selectByRole(container, 'access-select');
  select.value = 'read';
  for (const handler of select.listeners.get('change') ?? []) handler({ target: select });
  await settle();

  const confirmBtn = buttonByRole(document.body, 'confirm');
  assert.ok(confirmBtn, 'confirmAction не показан при read_write → read');
  assert.match(document.body.textContent, /События на сервере не удалятся/, 'в confirmAction нет текста «События на сервере не удалятся»');

  click(buttonByRole(document.body, 'cancel'));
  await settle();
  assert.equal(client.state.patchCalls.length, 0, 'на «Отмена» PATCH не вызывается');
});

/**
 * write → write (без смены): confirmAction не показывается, PATCH не вызывается.
 */
test('права: смена на тот же режим не вызывает confirmAction и PATCH', async () => {
  cleanBody();
  const client = makeClient({
    connect: () => Promise.resolve(),
    list: () => ({ calendars: [{ id: 'cal-1', provider: 'caldav', folder: 'Личное', accessMode: 'write' }] }),
  });
  const container = new TestNode('div');
  const screen = createCalendarScreen({ client, container });
  await screen.mount();
  await tick();

  const select = selectByRole(container, 'access-select');
  select.value = 'write'; // тот же режим
  for (const handler of select.listeners.get('change') ?? []) handler({ target: select });
  await settle();

  assert.equal(buttonByRole(document.body, 'confirm'), null, 'confirmAction не показан при смене на тот же режим');
  assert.equal(client.state.patchCalls.length, 0, 'PATCH не вызван при смене на тот же режим');
});
