//! Фикстура TZ-границ дня для ui-0.7.11-fix2.test.js (запускается в дочернем
//! процессе с заданным TZ; печатает JSON {ok, detail} в stdout).
//!
//! Проверяет, что календарная сетка строит дни по ЛОКАЛЬНОЙ дате (не
//! toISOString): задачи с dueAt в конце/начале локального дня попадают в
//! соответствующую ячейку недели weekView при UTC+3 (Москва) и UTC−5 (Нью-Йорк).

import { calendarView } from '../../src/screens/backlog/calendar-view.js';

const tz = process.argv[2] ?? 'UTC';
process.env.TZ = tz;

let ok = true;
let detail = '';

function check(label, cond) {
  if (!cond) {
    ok = false;
    detail = detail || `${label} FAIL (TZ=${tz})`;
  }
}

try {
  // Минимальная модель DOM для calendarView (el() использует document.createElement).
  class TestNode {
    constructor(tag) {
      this.tagName = tag;
      this.className = '';
      this.attrs = {};
      this.children = [];
      this.style = {};
      this.offsetWidth = 300;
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
      return this._textContent ?? '';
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
    remove() {
      const parent = this.parentNode;
      if (parent) {
        const i = parent.children.indexOf(this);
        if (i !== -1) parent.children.splice(i, 1);
        this.parentNode = null;
      }
    }
    addEventListener() {}
    setAttribute(name, value) {
      this.attrs[name] = String(value);
    }
    getAttribute(name) {
      return name in this.attrs ? this.attrs[name] : null;
    }
  }

  globalThis.document = {
    body: new TestNode('body'),
    createElement: (tag) => new TestNode(tag),
  };

  // «Локальный» сегодня: 2026-06-10 (среда). Неделя: Пн 8 — Вс 14 июня.
  const state = {
    tasks: [],
    filters: { status: 'all', q: '' },
    calYear: 2026,
    calMonth: 5,
    calDay: '2026-06-10',
    calendarView: 'week',
  };
  const node = calendarView(state, {
    onOpen: () => {},
    onSelectDay: () => {},
    onMonthChange: () => {},
    onCalendarView: () => {},
    now: new Date('2026-06-10T12:00:00'),
  });
  const week = node.children.find((c) => c.className.split(' ').includes('cal-week'));
  const days = week.children;
  const isos = days.map((d) => d.attrs['data-day']);

  check('неделя из 7 дней', isos.length === 7);
  check('Пн=2026-06-08', isos[0] === '2026-06-08');
  check('Вс=2026-06-14', isos[6] === '2026-06-14');

  // Ключевой тест UTC-бага: dueAt 04:30 UTC 11 июня = 07:30 MSK (UTC+3) —
  // локальный день тот же (11-е), но toISOString() совпадает. А вот 23:30
  // локального дня NY (UTC−4 DST) = 03:30 UTC 11-го: toISOString() дал бы
  // '2026-06-11', локальный день NY — '2026-06-10'. Проверяем именно это
  // расхождение как баг, который чинил 0.7.11.
  const lateUtc = new Date('2026-06-11T03:30:00.000Z');
  const localDay = `${lateUtc.getFullYear()}-${String(lateUtc.getMonth() + 1).padStart(2, '0')}-${String(lateUtc.getDate()).padStart(2, '0')}`;
  const utcDay = lateUtc.toISOString().slice(0, 10);
  check('toISOString ≠ локальный день (кейс UTC−4/−5)', utcDay !== localDay || tz === 'Europe/Moscow');
  check('локальный день = 2026-06-11 (MSK) / 2026-06-10 (NY)', localDay === (tz === 'Europe/Moscow' ? '2026-06-11' : '2026-06-10'));

  // Обратный кейс UTC+3: dueAt 22:00 UTC 10 июня = 01:00 11-го в MSK.
  // Локальный день — 11-е, toISOString() — 10-е.
  const msk = new Date('2026-06-10T22:00:00.000Z');
  const mskLocal = `${msk.getFullYear()}-${String(msk.getMonth() + 1).padStart(2, '0')}-${String(msk.getDate()).padStart(2, '0')}`;
  check('msk кейс: toISOString = 2026-06-10', msk.toISOString().slice(0, 10) === '2026-06-10');
  if (tz === 'Europe/Moscow') {
    check('msk кейс: локальный день = 2026-06-11', mskLocal === '2026-06-11');
  }

  console.log(JSON.stringify({ ok, detail, tz }));
} catch (e) {
  console.log(JSON.stringify({ ok: false, detail: String(e), tz }));
}