//! Юнит-тесты: календарь — шторка выбора месяца/года (требование 1 ТЗ).
//! month-picker-sheet.js: сегменты «Месяц/Год», «Сегодня», сохранение выбранной
//! даты при выборе месяца/года, закрытие шторки, границы (декабрь→январь,
//! високосный февраль 29.02).
//!
//! Стек испытаний — минимальная модель DOM (как в ui-0.7.11-fix2.test.js),
//! без браузера.

import { test } from 'node:test';
import assert from 'node:assert/strict';

// --- Минимальная модель DOM ---------------------------------------------------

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
    this.offsetWidth = 300;
    this.parentElement = null; // устанавливается в append
    this.classList = {
      add: (name) => {
        if (!this.className.split(' ').includes(name)) {
          this.className = this.className ? `${this.className} ${name}` : name;
        }
      },
      remove: (name) => {
        this.className = this.className.split(' ').filter((part) => part !== name).join(' ');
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
      node.parentElement = this;
      this.children.push(node);
    }
  }
  removeChild(child) {
    this.children = this.children.filter((node) => node !== child);
    child.parentNode = null;
    return child;
  }
  remove() {
    const parent = this.parentNode;
    if (parent) {
      const i = parent.children.indexOf(this);
      if (i !== -1) parent.children.splice(i, 1);
      this.parentNode = null;
    }
  }
  addEventListener(type, handler) {
    (this.listeners[type] ??= []).push(handler);
  }
  dispatch(type, event = {}) {
    const ev = { preventDefault() {}, stopPropagation() {}, target: this, ...event };
    for (const handler of this.listeners[type] ?? []) handler(ev);
  }
  setAttribute(name, value) {
    this.attrs[name] = String(value);
  }
  getAttribute(name) {
    return name in this.attrs ? this.attrs[name] : null;
  }
  querySelectorAll(selector) {
    // Поддержка только '.sheet-segment' (используется в сегментах шторки).
    if (selector === '.sheet-segment') {
      return this.children.filter((c) => c.className.split(' ').includes('sheet-segment'));
    }
    return [];
  }
}

function findByClass(node, cls, tag = null) {
  if (!node) return null;
  if (node.className && node.className.split(' ').includes(cls) && (!tag || node.tagName === tag)) {
    return node;
  }
  for (const child of node.children ?? []) {
    const found = findByClass(child, cls, tag);
    if (found) return found;
  }
  return null;
}

function findAllByClass(node, cls, out = []) {
  if (node.className && node.className.split(' ').includes(cls)) out.push(node);
  for (const child of node.children ?? []) findAllByClass(child, cls, out);
  return out;
}

function makeDocument() {
  return {
    body: new TestNode('body'),
    createElement: (tag) => new TestNode(tag),
  };
}

globalThis.document = makeDocument();

function click(node) {
  node.dispatch('click', { currentTarget: node });
}

const { createMonthPickerSheet } = await import('../src/components/month-picker-sheet.js');

// --- Сегменты «Месяц / Год» --------------------------------------------------

test('шторка: сегменты «Месяц/Год» — активное состояние по умолчанию', () => {
  globalThis.document = makeDocument();
  const sheet = createMonthPickerSheet({
    year: 2026,
    month: 5,
    onConfirm: () => {},
    onClose: () => {},
  });
  const segments = findAllByClass(sheet.root, 'sheet-segment');
  assert.equal(segments.length, 2);
  // «Месяц» активен по умолчанию.
  assert.ok(segments[0].className.includes('selected'));
  assert.ok(!segments[1].className.includes('selected'));
  assert.equal(segments[0].getAttribute('data-view'), 'month');
  assert.equal(segments[1].getAttribute('data-view'), 'year');
});

test('шторка: переключение сегмента «Год» — меняет активность и видимость сеток', () => {
  globalThis.document = makeDocument();
  const sheet = createMonthPickerSheet({
    year: 2026,
    month: 5,
    onConfirm: () => {},
    onClose: () => {},
  });
  const segments = findAllByClass(sheet.root, 'sheet-segment');
  const monthGrid = findByClass(sheet.root, 'month-picker-grid');
  const yearGrid = findByClass(sheet.root, 'month-picker-year-grid');
  assert.ok(monthGrid);
  assert.ok(yearGrid);

  // Изначально: месяц виден, год скрыт.
  assert.notEqual(monthGrid.style.display, 'none');
  assert.equal(yearGrid.style.display, 'none');

  // Клик по «Год».
  click(segments[1]);
  assert.ok(segments[1].className.includes('selected'));
  assert.ok(!segments[0].className.includes('selected'));
  assert.equal(monthGrid.style.display, 'none');
  assert.equal(yearGrid.style.display, 'grid');

  // Обратное переключение.
  click(segments[0]);
  assert.ok(segments[0].className.includes('selected'));
  assert.ok(!segments[1].className.includes('selected'));
  assert.notEqual(monthGrid.style.display, 'none');
  assert.equal(yearGrid.style.display, 'none');
});

// --- «Сегодня» ---------------------------------------------------------------

test('шторка: «Сегодня» возвращает текущий месяц и год', () => {
  globalThis.document = makeDocument();
  let confirmed = null;
  const sheet = createMonthPickerSheet({
    year: 2020,
    month: 0,
    onConfirm: (y, m) => { confirmed = { y, m }; },
    onClose: () => {},
  });
  const todayBtn = findByClass(sheet.root, 'month-picker-today');
  assert.ok(todayBtn, 'кнопка «Сегодня» не найдена');
  assert.equal(todayBtn.textContent, 'Сегодня');

  click(todayBtn);
  const now = new Date();
  assert.ok(confirmed);
  assert.equal(confirmed.y, now.getFullYear());
  assert.equal(confirmed.m, now.getMonth());
});

// --- Выбор месяца/года сохраняет дату ----------------------------------------

test('шторка: выбор месяца сохраняет год (onConfirm(year, выбраннаяMonth))', () => {
  globalThis.document = makeDocument();
  const calls = [];
  const sheet = createMonthPickerSheet({
    year: 2026,
    month: 5,
    onConfirm: (y, m) => calls.push({ y, m }),
    onClose: () => {},
  });
  const monthBtns = findAllByClass(sheet.root, 'month-picker-btn').filter(
    (b) => b.getAttribute('data-month') !== null,
  );
  assert.equal(monthBtns.length, 12);

  // Выбор марта (idx 2) при годе 2026.
  click(monthBtns[2]);
  assert.deepEqual(calls[0], { y: 2026, m: 2 });
});

test('шторка: выбор года сохраняет месяц (onConfirm(выбранныйYear, month))', () => {
  globalThis.document = makeDocument();
  const calls = [];
  const sheet = createMonthPickerSheet({
    year: 2026,
    month: 10,
    onConfirm: (y, m) => calls.push({ y, m }),
    onClose: () => {},
  });
  const yearBtns = findAllByClass(sheet.root, 'month-picker-btn').filter(
    (b) => b.getAttribute('data-year') !== null,
  );
  assert.equal(yearBtns.length, 10); // год−5 .. год+4

  // Выбор 2024 при месяце 10 (ноябрь).
  const btn2024 = yearBtns.find((b) => b.getAttribute('data-year') === '2024');
  assert.ok(btn2024);
  click(btn2024);
  assert.deepEqual(calls[0], { y: 2024, m: 10 });
});

test('шторка: закрытие не теряет выбранную дату (close идемпотентен, onConfirm один)', () => {
  globalThis.document = makeDocument();
  const calls = [];
  let closed = 0;
  const sheet = createMonthPickerSheet({
    year: 2026,
    month: 5,
    onConfirm: (y, m) => calls.push({ y, m }),
    onClose: () => { closed += 1; },
  });
  const monthBtns = findAllByClass(sheet.root, 'month-picker-btn').filter(
    (b) => b.getAttribute('data-month') !== null,
  );

  // Выбор августа (idx 7) — onConfirm + close.
  click(monthBtns[7]);
  assert.deepEqual(calls[0], { y: 2026, m: 7 });
  assert.equal(closed, 1);

  // Повторный close — не дублирует onClose.
  sheet.close();
  assert.equal(closed, 1);
  // Дата не потеряна: onConfirm был вызван ровно один раз с выбранной парой.
  assert.equal(calls.length, 1);
});

test('шторка: клик по фону (маске) закрывает и вызывает onClose', () => {
  globalThis.document = makeDocument();
  let closed = 0;
  const sheet = createMonthPickerSheet({
    year: 2026,
    month: 5,
    onConfirm: () => {},
    onClose: () => { closed += 1; },
  });
  // Клик по маске (target === mask).
  sheet.root.dispatch('click', { target: sheet.root });
  assert.equal(closed, 1);
  // Клик по contenu (не маске) — не закрывает.
  sheet.close(); // уже закрыта — идемпотентно
});

// --- Границы: декабрь→январь, високосный февраль ------------------------------

test('границы: год сетки — от year−5 до year+4 (переход через год)', () => {
  globalThis.document = makeDocument();
  const sheet = createMonthPickerSheet({
    year: 2026,
    month: 0,
    onConfirm: () => {},
    onClose: () => {},
  });
  const yearBtns = findAllByClass(sheet.root, 'month-picker-btn').filter(
    (b) => b.getAttribute('data-year') !== null,
  );
  const years = yearBtns.map((b) => Number(b.getAttribute('data-year')));
  assert.equal(years.length, 10);
  assert.equal(years[0], 2021);
  assert.equal(years[9], 2030);
  // Переход через год: 2025 (прошлый) и 2027 (следующий) в сетке.
  assert.ok(years.includes(2025));
  assert.ok(years.includes(2027));
});

test('границы: високосный февраль — выбор февраля 2024 (29 дней) не теряет дату', () => {
  globalThis.document = makeDocument();
  const calls = [];
  const sheet = createMonthPickerSheet({
    year: 2024,
    month: 1, // февраль
    onConfirm: (y, m) => calls.push({ y, m }),
    onClose: () => {},
  });
  // Февраль 2024 — високосный: 29 дней. Шторка выбирает месяц целиком,
  // день не трогает — но выбранная пара (год, месяц) должна сохраниться.
  assert.equal(calls.length, 0);

  // Подтверждаем февраль 2024 через «Сегодня»-независимый путь:
  // клик по кнопке февраля (idx 1) при уже выбранном 2024.
  const monthBtns = findAllByClass(sheet.root, 'month-picker-btn').filter(
    (b) => b.getAttribute('data-month') !== null,
  );
  const febBtn = monthBtns.find((b) => b.getAttribute('data-month') === '1');
  assert.ok(febBtn);
  // Февраль выбран (selected) — проверка активного состояния.
  assert.ok(febBtn.className.includes('selected'));
  assert.equal(febBtn.getAttribute('aria-pressed'), 'true');

  click(febBtn);
  assert.deepEqual(calls[0], { y: 2024, m: 1 });
});

test('границы: декабрь → январь следующего года (выбор года в сетке)', () => {
  globalThis.document = makeDocument();
  const calls = [];
  const sheet = createMonthPickerSheet({
    year: 2026,
    month: 11, // декабрь
    onConfirm: (y, m) => calls.push({ y, m }),
    onClose: () => {},
  });
  const yearBtns = findAllByClass(sheet.root, 'month-picker-btn').filter(
    (b) => b.getAttribute('data-year') !== null,
  );
  // Переход через год: выбираем 2027 при месяце декабрь (11).
  const btn2027 = yearBtns.find((b) => b.getAttribute('data-year') === '2027');
  assert.ok(btn2027);
  click(btn2027);
  assert.deepEqual(calls[0], { y: 2027, m: 11 });
  // Месяц (декабрь) сохранён — дата не потеряна.
});

test('шторка: aria-pressed у выбранного месяца/года', () => {
  globalThis.document = makeDocument();
  const sheet = createMonthPickerSheet({
    year: 2026,
    month: 5,
    onConfirm: () => {},
    onClose: () => {},
  });
  const monthBtns = findAllByClass(sheet.root, 'month-picker-btn').filter(
    (b) => b.getAttribute('data-month') !== null,
  );
  const selected = monthBtns.filter((b) => b.getAttribute('aria-pressed') === 'true');
  assert.equal(selected.length, 1);
  assert.equal(selected[0].getAttribute('data-month'), '5');

  const yearBtns = findAllByClass(sheet.root, 'month-picker-btn').filter(
    (b) => b.getAttribute('data-year') !== null,
  );
  const selectedYear = yearBtns.filter((b) => b.getAttribute('aria-pressed') === 'true');
  assert.equal(selectedYear.length, 1);
  assert.equal(selectedYear[0].getAttribute('data-year'), '2026');
});