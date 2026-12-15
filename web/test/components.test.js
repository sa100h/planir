//! Испытания малых компонентов на DOM (web/src/components/).
//!
//! Экран «Календарь» (calendar.test.js) уже показал, что достаточно минимальной
//! поддельной модели `document.createElement` + элементов, чтобы `el()`/`mount()`
//! отработали на Node. Здесь та же модель, но испытываются четыре малых компонента,
//! которые не имеют состояния и клиента:
//!
//!  * `states.js` — блоки загрузки/пустоты/ошибки (чистое построение разметки);
//!  * `task-item.js` — строка задачи (дата, статус, приоритет, теги, события);
//!  * `nav.js` — нижняя навигация (активный раздел, переходы);
//!  * `confirm.js` — подтверждение удаления (диалог и fallback-панель).
//!
//! Все функции чистые или работают с DOM синхронно, поэтому испытания не помечены
//! как требующие стенда.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import { loadingBlock, emptyBlock, errorBlock } from '../src/components/states.js';
import { createTaskItem } from '../src/components/task-item.js';
import { createDock, VIEWS } from '../src/components/nav.js';
import { createMenuSheet, THEMES } from '../src/components/menu-sheet.js';
import { confirmAction } from '../src/components/confirm.js';

// --- Минимальная модель DOM, как в calendar.test.js --------------------------

class TestNode {
  constructor(tag) {
    this.tag = tag;
    this.className = '';
    this.attributes = new Map();
    this.listeners = new Map();
    this.childNodes = [];
    this._text = null;
    this.style = {};
    // `dialog.showModal` есть в современных движках — confirm.js выбирает путь.
    this.showModal = () => {};
    this.returnValue = '';
    this.parentNode = null;
  }

  get firstChild() {
    return this.childNodes[0] ?? null;
  }

  get classList() {
    const self = this;
    return {
      add: (cls) => self.addClass(cls),
      remove: (cls) => self.removeClass(cls),
      contains: (cls) => self.className.split(' ').includes(cls),
    };
  }

  addClass(cls) {
    if (!this.className.split(' ').includes(cls)) {
      this.className = (this.className + ' ' + cls).trim();
    }
  }

  removeClass(cls) {
    this.className = this.className
      .split(' ')
      .filter((c) => c !== cls)
      .join(' ');
  }

  close(value) {
    this.returnValue = value;
    for (const handler of this.listeners.get('close') ?? []) handler({});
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

globalThis.document = new TestDocument();

// --- Вспомогательные функции --------------------------------------------------

/** Развернуть текст всей разметки (для макросных утверждений). */
function markup(node) {
  return node.textContent;
}

/** Найти в разметке первый узл с данным className-субстрокой (любой вложенности). */
function byClass(root, cls) {
  const walk = (node) => {
    if ((node.className || '').includes(cls)) return node;
    for (const child of node.childNodes) {
      const found = walk(child);
      if (found) return found;
    }
    return null;
  };
  return walk(root);
}

/** Найти все узлы с данным className-субстроками (все должны совпадать). */
function byClassAll(root, ...cls) {
  const out = [];
  const walk = (node) => {
    if (cls.every((c) => (node.className || '').includes(c))) out.push(node);
    for (const child of node.childNodes) walk(child);
  };
  walk(root);
  return out;
}

/** Найти все узлы с данным атрибутом (любой вложенности). `value` по умолчанию — любой. */
function byAttrAll(root, name, value) {
  const out = [];
  const walk = (node) => {
    if (node.attributes?.get?.(name) !== undefined && (value === undefined || node.attributes.get(name) === value)) {
      out.push(node);
    }
    for (const child of node.childNodes) walk(child);
  };
  walk(root);
  return out;
}

/** Найти первый узл с данным тегом (любой вложенности). */
function byTag(root, tag) {
  const walk = (node) => {
    if (node.tag === tag) return node;
    for (const child of node.childNodes) {
      const found = walk(child);
      if (found) return found;
    }
    return null;
  };
  return walk(root);
}

/** Нажать кнопку (реально вызывает её handler 'click'). */
function click(node) {
  for (const handler of node.listeners.get('click') ?? []) handler({});
}

/** Синтетический keydown: вызывает handler 'keydown' с данным event.key. */
function keydown(node, key) {
  for (const handler of node.listeners.get('keydown') ?? []) handler({ key, preventDefault() {} });
}

/** Дать микрозадачам отработать. */
function tick() {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

// --- states.js: блоки загрузки/пустоты/ошибки ---------------------------------

test('loadingBlock: текст и роль status', () => {
  const block = loadingBlock('Идёт загрузка…');
  assert.equal(block.className, 'state state-loading');
  assert.equal(block.textContent, 'Идёт загрузка…');
  assert.equal(block.getAttribute('role'), 'status');
});

test('loadingBlock: текст по умолчанию', () => {
  assert.equal(loadingBlock().textContent, 'Загрузка…');
});

test('emptyBlock: заголовок, подсказка и кнопка действия', () => {
  const action = el_stub('button', 'Добавить');
  const block = emptyBlock({ title: 'Задач пока нет', hint: 'Создайте первую', action });
  assert.equal(block.className, 'state state-empty');
  assert.equal(byClass(block, 'state-title').textContent, 'Задач пока нет');
  assert.equal(byClass(block, 'state-hint').textContent, 'Создайте первую');
  assert.equal(byTag(block, 'button').textContent, 'Добавить');
});

test('emptyBlock: без подсказки — только заголовок и действие', () => {
  const block = emptyBlock({ title: 'Пусто' });
  assert.equal(byClass(block, 'state-hint'), null, 'подсказки нет');
  assert.equal(byClass(block, 'state-title').textContent, 'Пусто');
});

test('errorBlock: текст userMessage и код в узле role=alert', () => {
  const error = new Error('Баг');
  error.userMessage = 'Что-то пошло не так';
  error.code = 'internal';
  error.status = 500;
  const block = errorBlock(error, { onRetry: () => {} });
  assert.equal(block.className, 'state state-error');
  assert.equal(block.getAttribute('role'), 'alert');
  assert.equal(byClass(block, 'state-hint').textContent, 'Что-то пошло не так');
  assert.equal(byClass(block, 'state-code').textContent, 'internal (HTTP 500)');
});

test('errorBlock: кнопка повтора привязана к onRetry', () => {
  let retried = false;
  const block = errorBlock(
    { userMessage: 'Ошибка', code: 'x', status: 500 },
    { onRetry: () => { retried = true; } },
  );
  const retryBtn = byClass(block, 'button');
  assert.ok(retryBtn, 'кнопка повтора present');
  click(retryBtn);
  assert.equal(retried, true);
});

test('errorBlock: 403 показывает ссылку на политику', () => {
  const error = { userMessage: 'Нужно согласие', code: 'consent', status: 403, consentUrl: '/privacy' };
  const block = errorBlock(error);
  const link = byClassAll(block, 'state-hint').length > 1
    ? byClassAll(block, 'state-hint')[1]
    : null;
  // Текст политики в отдельном `<p>` с `<a>` — ищем по href.
  const a = findAttr(block, 'href', '/privacy');
  assert.ok(a, 'ссылка на политику present');
  assert.equal(a.getAttribute('target'), '_blank');
});

test('errorBlock: needsReauth показывает подсказку повторного входа', () => {
  const error = { userMessage: 'Вход устарел', code: 'unauth', status: 401, needsReauth: true };
  const block = errorBlock(error);
  assert.match(markup(block), /Откройте Mini App заново/, 'подсказка повторного входа видна');
});

test('errorBlock: пустой объект ошибки — запасной текст', () => {
  const block = errorBlock({});
  assert.equal(byClass(block, 'state-hint').textContent, 'Неизвестная ошибка.');
});

// --- task-item.js: строка задачи ----------------------------------------------

test('createTaskItem: текст, статус, приоритет, теги', () => {
  const task = {
    id: 'task_1',
    title: 'Купить молоко',
    dueAt: '2026-10-17T14:30:00Z',
    status: 'todo',
    priority: 0,
    tags: ['дом', 'магазин'],
  };
  const item = createTaskItem(task, { onOpen: () => {}, now: new Date(2026, 9, 17, 10, 0) });
  assert.equal(item.tag, 'li');
  assert.equal(item.getAttribute('data-task-id'), 'task_1');
  const text = markup(item);
  assert.match(text, /Купить молоко/);
  assert.match(text, /#дом/);
  assert.match(text, /#магазин/);
  assert.match(item.className, /task-item\b/);
  assert.match(byClass(item, 'chip-status').className, /chip-status chip-todo/);
  assert.match(byClass(item, 'chip-priority').className, /chip-priority chip-priority-0/);
});

test('createTaskItem: без срока — «без срока» и пустой класс даты', () => {
  const item = createTaskItem({ id: 'x', title: 'Без срока', status: 'todo', priority: 1 }, { onOpen: () => {} });
  const text = markup(item);
  assert.match(text, /без срока/);
});

test('createTaskItem: просроченная задача помечается классом overdue', () => {
  const item = createTaskItem(
    { id: 'x', title: 'Срочно', dueAt: '2000-01-01T00:00:00Z', status: 'todo', priority: 1 },
    { onOpen: () => {}, now: new Date(2026, 9, 17) },
  );
  assert.ok((item.className || '').includes('task-item-overdue'));
});

test('createTaskItem: Enter и Space открывают карточку', () => {
  let opened = null;
  const item = createTaskItem({ id: 'x', title: 'Открыть', status: 'todo', priority: 1 }, {
    onOpen: (t) => { opened = t; },
  });
  keydown(item, 'Enter');
  assert.equal(opened?.id, 'x');
  opened = null;
  keydown(item, ' ');
  assert.equal(opened?.id, 'x');
});

test('createTaskItem: нажатие на строку открывает карточку', () => {
  let opened = null;
  const item = createTaskItem({ id: 'x', title: 'Тап', status: 'todo', priority: 1 }, {
    onOpen: (t) => { opened = t; },
  });
  click(item);
  assert.equal(opened?.id, 'x');
});

test('createTaskItem: unknown status/priority показывают исходное значение', () => {
  const item = createTaskItem({ id: 'x', title: 'Странно', status: 'ghost', priority: 9 }, { onOpen: () => {} });
  const text = markup(item);
  assert.match(text, /ghost/);
  assert.match(text, /приоритет 9/);
});

// --- nav.js: навигация --------------------------------------------------------

test('VIEWS: состав, порядок и подписи закреплены литералами', () => {
  // Находка 5 ревью t_af17e8b3: состав не должен дрейфовать на молчаливой правке.
  assert.deepEqual(VIEWS, [
    { id: 'list', label: 'Список', icon: 'list' },
    { id: 'matrix', label: 'Матрица', icon: 'matrix' },
    { id: 'gantt', label: 'Гант', icon: 'gantt' },
    { id: 'cal', label: 'Календ.', icon: 'calendar' },
  ]);
});

test('createDock: root — nav, в нём 4 кнопки представлений + две квадратные', () => {
  const { root } = createDock({ view: 'list', onMenu: () => {}, onSelectView: () => {}, onAdd: () => {} });
  assert.equal(root.tag, 'nav');
  const viewBtns = byAttrAll(root, 'data-view');
  assert.equal(viewBtns.length, 4);
  const add = byAttrAll(root, 'data-role').find((b) => b.getAttribute('data-role') === 'add');
  assert.ok(add, 'квадратная кнопка + present');
  const menu = byAttrAll(root, 'data-role').find((b) => b.getAttribute('data-role') === 'menu');
  assert.ok(menu, 'квадратная кнопка ☰ present');
});

test('createDock: кнопка меню — SVG 24×24 без текста', () => {
  const { root } = createDock({ view: 'list', onMenu: () => {}, onSelectView: () => {}, onAdd: () => {} });
  const menu = byAttrAll(root, 'data-role').find((b) => b.getAttribute('data-role') === 'menu');
  assert.equal(menu.textContent.trim(), '');
  const svg = (menu.childNodes ?? []).find((n) => n && n.tag === 'svg');
  assert.ok(svg, 'кнопка меню должна содержать SVG');
  assert.equal(svg.getAttribute('viewBox'), '0 0 24 24');
  assert.equal(svg.getAttribute('data-icon'), 'menu');
});

test('createDock: активный вид отмечен классом и aria-selected', () => {
  const { root } = createDock({ view: 'gantt', onMenu: () => {}, onSelectView: () => {}, onAdd: () => {} });
  const active = byAttrAll(root, 'data-view').find((b) => b.getAttribute('aria-selected') === 'true');
  assert.equal(active.getAttribute('data-view'), 'gantt');
  assert.match(active.className, /active/);
});

test('createDock: onSelectView вызывается с id вида по клику', () => {
  let selected = null;
  const { root } = createDock({ view: 'list', onMenu: () => {}, onSelectView: (id) => { selected = id; }, onAdd: () => {} });
  const calBtn = byAttrAll(root, 'data-view').find((b) => b.getAttribute('data-view') === 'cal');
  click(calBtn);
  assert.equal(selected, 'cal');
});

test('createDock: onMenu и onAdd вызываются по кликам ☰ и +', () => {
  let menus = 0;
  let adds = 0;
  const { root } = createDock({
    view: 'list',
    onMenu: () => { menus += 1; },
    onSelectView: () => {},
    onAdd: () => { adds += 1; },
  });
  const menuBtn = byAttrAll(root, 'data-role').find((b) => b.getAttribute('data-role') === 'menu');
  const addBtn = byAttrAll(root, 'data-role').find((b) => b.getAttribute('data-role') === 'add');
  click(menuBtn);
  click(addBtn);
  assert.equal(menus, 1);
  assert.equal(adds, 1);
});

test('createDock: refresh переключает активную кнопку без пересборки', () => {
  const { root, refresh } = createDock({ view: 'list', onMenu: () => {}, onSelectView: () => {}, onAdd: () => {} });
  refresh('matrix');
  const active = byAttrAll(root, 'data-view').find((b) => b.getAttribute('aria-selected') === 'true');
  assert.equal(active.getAttribute('data-view'), 'matrix');
});

test('createDock: setRecording(true) прячет переключатель и показывает «Отмена»', () => {
  const { root, setRecording, cancelBtn } = createDock({ view: 'list', onMenu: () => {}, onSelectView: () => {}, onAdd: () => {} });
  assert.equal(cancelBtn.style.display, 'none');
  const seg = byClass(root, 'view-seg');
  setRecording(true);
  assert.equal(cancelBtn.style.display, '');
  assert.equal(seg.style.display, 'none');
  assert.equal(byClass(cancelBtn, 'cancel-label').textContent, 'Отмена');
});

test('createDock: setRecording(false) возвращает док переключателю', () => {
  const { root, setRecording, cancelBtn } = createDock({ view: 'list', onMenu: () => {}, onSelectView: () => {}, onAdd: () => {} });
  const seg = byClass(root, 'view-seg');
  setRecording(true);
  setRecording(false);
  assert.equal(cancelBtn.style.display, 'none');
  assert.equal(seg.style.display, '');
});

test('createDock: клик по «Отмена» вызывает onCancel', () => {
  const cancels = [];
  const { root, setRecording, cancelBtn } = createDock({ view: 'list', onMenu: () => {}, onSelectView: () => {}, onAdd: () => {}, onCancel: () => cancels.push('cancel') });
  setRecording(true);
  click(cancelBtn);
  assert.deepEqual(cancels, ['cancel']);
});

test('createDock: «Отмена» в режиме записи не трогает жесты кнопки «+»', () => {
  // Кнопка «+» остаётся на месте (ее жесты управляют переключением);
  // «Отмена» — только отдельная кнопка, она не создаёт задачу и не
  // открывает экран создания.
  const { root, setRecording, cancelBtn } = createDock({ view: 'list', onMenu: () => {}, onSelectView: () => {}, onAdd: () => {}, onCancel: () => {} });
  const addBtn = byAttrAll(root, 'data-role').find((b) => b.getAttribute('data-role') === 'add');
  setRecording(true);
  assert.notEqual(addBtn.style.display, 'none');
  assert.equal(addBtn.getAttribute('aria-expanded') ?? null, null);
});

// --- menu-sheet.js: нижний лист меню (R2) ──────────────────────────────────

test('THEMES: состав, порядок и подписи закреплены литералами', () => {
  assert.deepEqual(THEMES, [
    { id: 'dark', label: 'Тёмная' },
    { id: 'light', label: 'Светлая' },
    { id: 'compact', label: 'Компакт.' },
  ]);
});

test('createMenuSheet: root — скрытая маска, заголовок и 3 подписи темы', () => {
  const { root } = createMenuSheet({ theme: 'dark', onTheme: () => {}, onProfile: () => {}, onEmail: () => {}, onClose: () => {} });
  assert.equal(byClass(root, 'sheet-mask') !== null, true);
  const title = byClass(root, 'sheet-title');
  assert.equal(title.textContent, 'Меню');
  const themeBtns = byAttrAll(root, 'data-theme');
  assert.equal(themeBtns.length, 3);
});

test('createMenuSheet: активная тема отмечена классом on', () => {
  const { root } = createMenuSheet({ theme: 'light', onTheme: () => {}, onProfile: () => {}, onEmail: () => {}, onClose: () => {} });
  const active = byAttrAll(root, 'data-theme').find((b) => b.getAttribute('data-theme') === 'light');
  assert.match(active.className, /on/);
  const dark = byAttrAll(root, 'data-theme').find((b) => b.getAttribute('data-theme') === 'dark');
  assert.doesNotMatch(dark.className, /on/);
});

test('createMenuSheet: клик по теме вызывает onTheme с id и обновляет активный класс', () => {
  const calls = [];
  const { root } = createMenuSheet({ theme: 'dark', onTheme: (id) => calls.push(id), onProfile: () => {}, onEmail: () => {}, onClose: () => {} });
  const lightBtn = byAttrAll(root, 'data-theme').find((b) => b.getAttribute('data-theme') === 'light');
  click(lightBtn);
  assert.deepEqual(calls, ['light']);
  assert.match(lightBtn.className, /on/);
});

test('createMenuSheet: кнопки профиля и почты вызывают onProfile и onEmail', () => {
  let profiles = 0;
  let emails = 0;
  const { root } = createMenuSheet({
    theme: 'dark',
    onTheme: () => {},
    onProfile: () => { profiles += 1; },
    onEmail: () => { emails += 1; },
    onClose: () => {},
  });
  const profileBtn = byAttrAll(root, 'data-role').find((b) => b.getAttribute('data-role') === 'profile');
  const emailBtn = byAttrAll(root, 'data-role').find((b) => b.getAttribute('data-role') === 'email');
  click(profileBtn);
  click(emailBtn);
  assert.equal(profiles, 1);
  assert.equal(emails, 1);
});

test('createMenuSheet: клик по маске (не по панели) вызывает onClose', () => {
  let closed = 0;
  const { root } = createMenuSheet({ theme: 'dark', onTheme: () => {}, onProfile: () => {}, onEmail: () => {}, onClose: () => { closed += 1; } });
  for (const handler of root.listeners.get('click') ?? []) handler({ target: root });
  assert.equal(closed, 1);
});

test('createMenuSheet: close() убирает лист из DOM', () => {
  const { root, close } = createMenuSheet({ theme: 'dark', onTheme: () => {}, onProfile: () => {}, onEmail: () => {}, onClose: () => {} });
  const parent = document.createElement('div');
  parent.append(root);
  document.body.append(parent);
  close();
  assert.equal(parent.childNodes.length, 0);
});

// --- confirm.js: подтверждение -----------------------------------------------

test('confirmAction: диалог подтверждает по кнопке confirm', async () => {
  const promise = confirmAction({ title: 'Удалить?', confirmLabel: 'Удалить' });
  await tick();
  const dialog = byClass(document.body, 'confirm');
  assert.ok(dialog, 'диалог present');
  const confirmBtn = byClass(dialog, 'button-danger');
  click(confirmBtn);
  assert.equal(await promise, true);
});

test('confirmAction: отказ по кнопке cancel', async () => {
  const promise = confirmAction({ title: 'Удалить?' });
  await tick();
  const dialog = byClass(document.body, 'confirm');
  const cancelBtn = byClass(dialog, 'button-ghost');
  click(cancelBtn);
  assert.equal(await promise, false);
});

test('confirmAction: fallback-панель, когда showModal недоступен', async () => {
  // Сымитировать старый движок: showModal не функция.
  const origCreate = globalThis.document.createElement;
  globalThis.document.createElement = (tag) => {
    const node = origCreate.call(globalThis.document, tag);
    if (tag === 'dialog') {
      node.showModal = undefined;
    }
    return node;
  };
  const promise = confirmAction({ title: 'Удалить?' });
  await tick();
  const panel = byClass(document.body, 'confirm-fallback');
  assert.ok(panel, 'fallback-панель present, когда showModal недоступен');
  const confirmBtn = findAttr(panel, 'data-role', 'confirm');
  click(confirmBtn);
  assert.equal(await promise, true);
  globalThis.document.createElement = origCreate;
});

// --- Вспомогательные хелперы для тестов --------------------------------------

/** Малый stub-элемент для вставки в DOM (как el(), но без импорта). */
function el_stub(tag, text) {
  const node = new TestNode(tag);
  node.textContent = text;
  return node;
}

/** Найти в разметке первый узл с данным атрибутом (любой вложенности). */
function findAttr(root, name, value) {
  const walk = (node) => {
    if (node.attributes?.get?.(name) === value) return node;
    for (const child of node.childNodes) {
      const found = walk(child);
      if (found) return found;
    }
    return null;
  };
  return walk(root);
}
