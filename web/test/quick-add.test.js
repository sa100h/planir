//! Быстрое создание (web/src/components/quick-add.js, 0.7.10 → доводка 0.7.12).
//!
//! Pure-функции `quickAddPayload`/`dateForChip` и поведение листа: возврат
//! фокуса на кнопку «+» (ревью 0.7.10, п.1) и недоступность «Подробнее…»
//! во время отправки (п.5). DOM-заглушки — как в task-menu-sheet.test.js:
//! испытания идут в `npm test` без браузера.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  createQuickAddSheet,
  dateForChip,
  quickAddPayload,
} from '../src/components/quick-add.js';

// Фиксированное «сейчас»: 10 января 2027, 15:30 локально.
const NOW = new Date(2027, 0, 10, 15, 30, 0);

// ── dateForChip ────────────────────────────────────────────────────────────

test('dateForChip: today — локальная дата сегодня', () => {
  assert.equal(dateForChip('today', NOW), '2027-01-10');
});

test('dateForChip: tomorrow — локальная дата завтра', () => {
  assert.equal(dateForChip('tomorrow', NOW), '2027-01-11');
});

test('dateForChip: none и пустой чип — без даты', () => {
  assert.equal(dateForChip('none', NOW), '');
  assert.equal(dateForChip('', NOW), '');
  assert.equal(dateForChip(undefined, NOW), '');
});

test('dateForChip: 31 декабря → 1 января следующего года', () => {
  const newYearEve = new Date(2027, 11, 31, 23, 59, 0);
  assert.equal(dateForChip('tomorrow', newYearEve), '2028-01-01');
});

// ── quickAddPayload ────────────────────────────────────────────────────────

test('quickAddPayload: короткий заголовок (<3) — ошибка и payload:null', () => {
  const r = quickAddPayload({ title: 'ab', due: 'none' }, NOW);
  assert.equal(r.valid, false);
  assert.equal(r.payload, null);
  assert.ok(r.error);
});

test('quickAddPayload: пустой заголовок — ошибка', () => {
  const r = quickAddPayload({ title: '', due: 'none' }, NOW);
  assert.equal(r.valid, false);
  assert.equal(r.payload, null);
});

test('quickAddPayload: длинный заголовок (>512) — ошибка и payload:null', () => {
  const r = quickAddPayload({ title: 'я'.repeat(513), due: 'none' }, NOW);
  assert.equal(r.valid, false);
  assert.equal(r.payload, null);
  assert.ok(r.error);
});

test('quickAddPayload: чип today — dueAt это локальная полночь, dueHasTime:false', () => {
  const r = quickAddPayload({ title: 'Задача', due: 'today' }, NOW);
  assert.equal(r.valid, true);
  assert.equal(r.payload.title, 'Задача');
  assert.equal(r.payload.dueHasTime, false);
  const due = new Date(r.payload.dueAt);
  // ISO содержит UTC-представление локальной полночи: сверяем по локальным полям.
  assert.equal(due.getFullYear(), 2027);
  assert.equal(due.getMonth(), 0);
  assert.equal(due.getDate(), 10);
  assert.equal(due.getHours(), 0);
  assert.equal(due.getMinutes(), 0);
  assert.equal(due.getSeconds(), 0);
  assert.equal(due.getMilliseconds(), 0);
});

test('quickAddPayload: чип tomorrow — dueAt это локальная полночь завтра', () => {
  const r = quickAddPayload({ title: 'Задача', due: 'tomorrow' }, NOW);
  assert.equal(r.valid, true);
  assert.equal(r.payload.dueHasTime, false);
  const due = new Date(r.payload.dueAt);
  assert.equal(due.getDate(), 11);
  assert.equal(due.getHours(), 0);
  assert.equal(due.getMinutes(), 0);
});

test('quickAddPayload: без даты — только title, без dueAt/dueHasTime', () => {
  const r = quickAddPayload({ title: 'Задача', due: 'none' }, NOW);
  assert.equal(r.valid, true);
  assert.deepEqual(Object.keys(r.payload).sort(), ['title']);
  assert.equal(r.payload.title, 'Задача');
  assert.equal(r.dueDate, '');
});

test('quickAddPayload: пробелы по краям обрезаются', () => {
  const r = quickAddPayload({ title: '  Задача  ', due: 'none' }, NOW);
  assert.equal(r.valid, true);
  assert.equal(r.payload.title, 'Задача');
});

test('quickAddPayload: заголовок из 3 символов — валиден, 512 — валиден', () => {
  assert.equal(quickAddPayload({ title: 'abc', due: 'none' }, NOW).valid, true);
  const exact = quickAddPayload({ title: 'я'.repeat(512), due: 'none' }, NOW);
  assert.equal(exact.valid, true);
  assert.equal(exact.payload.title.length, 512);
});

// ── DOM-заглушки (как в task-menu-sheet.test.js) ──────────────────────────

class TestNode {
  constructor(tag) {
    this.tag = tag;
    this.className = '';
    this.attributes = new Map();
    this.listeners = new Map();
    this.childNodes = [];
    this.parentNode = null;
    this.value = '';
    this.disabled = false;
    this.focusCount = 0;
    this._text = null;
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
    this.className = this.className.split(' ').filter((c) => c !== cls).join(' ');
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

  contains(node) {
    if (node === this) return true;
    return this.childNodes.some((child) => child.contains?.(node) ?? false);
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

  focus() {
    this.focusCount += 1;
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
    this.activeElement = null;
  }
  createElement(tag) {
    return new TestNode(tag);
  }
  contains(node) {
    return this.body.contains(node);
  }
}

const stubDocument = new TestDocument();
globalThis.document = stubDocument;

function dispatch(node, event, ev = {}) {
  for (const handler of node.listeners.get(event) ?? []) {
    handler({ preventDefault() {}, target: node, ...ev });
  }
}

function click(node) {
  dispatch(node, 'click');
}

/** Найти узел по data-* атрибуту во всём поддереве. */
function findByData(node, attr, value) {
  if (node.getAttribute?.(attr) === value) return node;
  for (const child of node.childNodes) {
    const found = findByData(child, attr, value);
    if (found) return found;
  }
  return null;
}

/** Найти input по className. */
function findByClass(node, className) {
  if (node.className.split(' ').includes(className)) return node;
  for (const child of node.childNodes) {
    const found = findByClass(child, className);
    if (found) return found;
  }
  return null;
}

/** Собрать лист и смонтировать маску в document.body. */
function mountSheet(options) {
  const sheet = createQuickAddSheet(options);
  // root — маска; sheet — внутри неё.
  stubDocument.body.append(sheet.root);
  return sheet;
}

// ── Поведение листа: возврат фокуса (п.1) ──────────────────────────────────

test('лист: закрытие по × возвращает фокус на opener', () => {
  const opener = new TestNode('button');
  stubDocument.body.append(opener);
  const sheet = mountSheet({ onCreate: async () => {}, onClose: () => {}, returnFocus: opener });
  const closeBtn = findByData(sheet.root, 'data-role', 'quick-close');
  assert.ok(closeBtn, 'нет кнопки ×');
  click(closeBtn);
  assert.equal(opener.focusCount, 1);
  assert.equal(stubDocument.body.contains(sheet.root), false);
});

test('лист: закрытие по Escape возвращает фокус на opener', () => {
  const opener = new TestNode('button');
  stubDocument.body.append(opener);
  const sheet = mountSheet({ onCreate: async () => {}, onClose: () => {}, returnFocus: opener });
  dispatch(sheet.root, 'keydown', { key: 'Escape' });
  assert.equal(opener.focusCount, 1);
});

test('лист: тап по маске возвращает фокус на opener', () => {
  const opener = new TestNode('button');
  stubDocument.body.append(opener);
  const sheet = mountSheet({ onCreate: async () => {}, onClose: () => {}, returnFocus: opener });
  dispatch(sheet.root, 'click', { target: sheet.root });
  assert.equal(opener.focusCount, 1);
});

test('лист: успешное создание возвращает фокус на opener', async () => {
  const opener = new TestNode('button');
  stubDocument.body.append(opener);
  const sheet = mountSheet({
    onCreate: async () => {},
    onClose: () => {},
    returnFocus: opener,
    now: () => NOW,
  });
  const input = findByClass(sheet.root, 'quick-title');
  input.value = 'Задача для фокуса';
  const submit = findByData(sheet.root, 'data-role', 'quick-submit');
  click(submit);
  // submit асинхронный: дождаться микротасков.
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.equal(opener.focusCount, 1);
});

test('лист: повторное close() не возвращает фокус дважды', async () => {
  const opener = new TestNode('button');
  stubDocument.body.append(opener);
  const sheet = mountSheet({ onCreate: async () => {}, onClose: () => {}, returnFocus: opener });
  sheet.close();
  sheet.close();
  assert.equal(opener.focusCount, 1);
});

test('лист: opener вне документа — фокус не возвращаем (перерисовка)', () => {
  const opener = new TestNode('button'); // не добавлен в body
  const sheet = mountSheet({ onCreate: async () => {}, onClose: () => {}, returnFocus: opener });
  sheet.close();
  assert.equal(opener.focusCount, 0);
});

// ── Поведение листа: «Подробнее…» во время отправки (п.5) ─────────────────

test('лист: во время busy «Подробнее…» disabled и не уводит в форму', async () => {
  let release;
  const gate = new Promise((resolve) => {
    release = resolve;
  });
  const moreCalls = [];
  const sheet = mountSheet({
    onCreate: async () => {
      await gate; // POST всё ещё идёт.
    },
    onMore: (draft) => moreCalls.push(draft),
    onClose: () => {},
    now: () => NOW,
  });
  const input = findByClass(sheet.root, 'quick-title');
  input.value = 'Задача с долгой отправкой';
  const submit = findByData(sheet.root, 'data-role', 'quick-submit');
  const more = findByData(sheet.root, 'data-role', 'quick-more');
  assert.ok(more, 'нет кнопки «Подробнее…»');
  click(submit);
  // Синхронно: обе кнопки задизейблены.
  assert.equal(submit.disabled, true);
  assert.equal(more.disabled, true);
  // Двойной тап по «Подробнее…» во время busy — не уводит в форму.
  click(more);
  assert.deepEqual(moreCalls, []);
  // Повторный Enter — без дубля (busy-страж).
  dispatch(input, 'keydown', { key: 'Enter' });
  release();
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.deepEqual(moreCalls, []);
});

test('лист: после ошибки обе кнопки возвращаются в рабочее состояние, ввод не потерян', async () => {
  const sheet = mountSheet({
    onCreate: async () => {
      throw new Error('Сеть упала');
    },
    onClose: () => {},
    now: () => NOW,
  });
  const input = findByClass(sheet.root, 'quick-title');
  input.value = 'Задача после ошибки';
  const submit = findByData(sheet.root, 'data-role', 'quick-submit');
  const more = findByData(sheet.root, 'data-role', 'quick-more');
  click(submit);
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.equal(submit.disabled, false);
  assert.equal(more.disabled, false);
  assert.equal(input.value, 'Задача после ошибки');
  // Ошибка видна в листе (role=alert).
  assert.ok(sheet.root.textContent.includes('Сеть упала'));
});

test('лист: короткий заголовок — ошибка в листе, кнопки не блокируются', async () => {
  const sheet = mountSheet({ onCreate: async () => {}, onClose: () => {}, now: () => NOW });
  const input = findByClass(sheet.root, 'quick-title');
  input.value = 'ab';
  const submit = findByData(sheet.root, 'data-role', 'quick-submit');
  click(submit);
  await new Promise((resolve) => setTimeout(resolve, 0));
  assert.equal(submit.disabled, false);
  assert.ok(sheet.root.textContent.includes('короче 3'));
});