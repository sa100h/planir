//! Юнит-тесты UI 0.7.11-fix2: шторка месяца/года, undo-тост, матрица с undo,
//! календарь «Месяц/Неделя», rescheduleTomorrow и свайпы с undo.
//!
//! Стек испытаний — тот же, что в matrix-view.test.js / calendar.test.js:
//! минимальная модель DOM (`document.createElement` + узлы со слушателями),
//! без браузера. TZ-зависимые проверки запускаются в дочернем процессе с
//! заданным TZ, чтобы не зависеть от таймзоны раннера.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const TEST_DIR = path.dirname(fileURLToPath(import.meta.url));
const FIXTURE = path.join(TEST_DIR, 'fixtures', 'tz-boundary.mjs');
const TZ_TODAY = new Date('2026-12-15T12:00:00');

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
}

function findByClass(node, cls, tag = null) {
  if (!node || node.tagName === 'TEXT_NODE') return null;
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

// --- 1. Шторка выбора месяца/года (month-picker-sheet.js) ---------------------

function click(node) {
  node.dispatch('click', { currentTarget: node });
}

test('шторка месяца/года: «Сегодня» выбирает текущий месяц и год', async () => {
  const { createMonthPickerSheet } = await import('../src/components/month-picker-sheet.js');
  const now = new Date();
  let confirmed = null;
  const sheet = createMonthPickerSheet({
    year: 2020,
    month: 0,
    onConfirm: (y, m) => { confirmed = { year: y, month: m }; },
    onClose: () => {},
  });

  const todayBtn = findByClass(sheet.root, 'month-picker-today');
  assert.ok(todayBtn, 'кнопка «Сегодня» не найдена');
  click(todayBtn);

  assert.ok(confirmed, 'onConfirm не вызван');
  assert.equal(confirmed.year, now.getFullYear());
  assert.equal(confirmed.month, now.getMonth());
});

test('шторка месяца/года: выбор месяца сохраняет выбранную дату (год + месяц)', async () => {
  const { createMonthPickerSheet } = await import('../src/components/month-picker-sheet.js');
  let confirmed = null;
  const sheet = createMonthPickerSheet({
    year: 2026,
    month: 5,
    onConfirm: (y, m) => { confirmed = { year: y, month: m }; },
    onClose: () => {},
  });

  const monthBtns = findAllByClass(sheet.root, 'month-picker-btn').filter(
    (b) => b.getAttribute('data-month') !== null,
  );
  assert.equal(monthBtns.length, 12);
  // Апрель (idx 3).
  click(monthBtns[3]);

  assert.ok(confirmed, 'onConfirm не вызван');
  assert.equal(confirmed.year, 2026);
  assert.equal(confirmed.month, 3);
});

test('шторка месяца/года: выбор года сохраняет текущий месяц', async () => {
  const { createMonthPickerSheet } = await import('../src/components/month-picker-sheet.js');
  let confirmed = null;
  const sheet = createMonthPickerSheet({
    year: 2026,
    month: 10,
    onConfirm: (y, m) => { confirmed = { year: y, month: m }; },
    onClose: () => {},
  });

  const yearBtns = findAllByClass(sheet.root, 'month-picker-btn').filter(
    (b) => b.getAttribute('data-year') !== null,
  );
  assert.equal(yearBtns.length, 10);
  // Диапазон: year-5 .. year+4 → ищем 2024.
  const btn2024 = yearBtns.find((b) => b.getAttribute('data-year') === '2024');
  assert.ok(btn2024, 'кнопка года 2024 не найдена');
  click(btn2024);

  assert.ok(confirmed, 'onConfirm не вызван');
  assert.equal(confirmed.year, 2024);
  assert.equal(confirmed.month, 10);
});

test('шторка месяца/года: клик по фону закрывает и вызывает onClose', async () => {
  const { createMonthPickerSheet } = await import('../src/components/month-picker-sheet.js');
  let closed = 0;
  const sheet = createMonthPickerSheet({
    year: 2026,
    month: 5,
    onConfirm: () => {},
    onClose: () => { closed += 1; },
  });
  assert.ok(findByClass(sheet.root, 'sheet-mask'), 'маска шторки не найдена');
  sheet.root.dispatch('click', { target: sheet.root });
  assert.equal(closed, 1);
  // Повторный close идемпотентен.
  sheet.close();
  assert.equal(closed, 1);
});

// --- 2. Undo-тост (undo-toast.js) ----------------------------------------------

test('undo-тост: «Вернуть» вызывает onUndo и убирает тост', async () => {
  globalThis.document = makeDocument();
  const { showUndoToast } = await import('../src/components/undo-toast.js');
  let undone = 0;
  const toast = showUndoToast({ text: 'Задача выполнена', onUndo: () => { undone += 1; }, ms: 0 });

  const btn = findByClass(toast.root, 'undo-toast-btn');
  assert.ok(btn, 'кнопка «Вернуть» не найдена');
  assert.equal(btn.getAttribute('aria-label'), 'Вернуть');
  click(btn);

  assert.equal(undone, 1);
  assert.ok(document.body.children.every((c) => c !== toast.root), 'тост остался в DOM');
});

test('undo-тост: при busy undo откладывается и срабатывает после flushPendingUndo', async () => {
  globalThis.document = makeDocument();
  const { showUndoToast, flushPendingUndo } = await import('../src/components/undo-toast.js');
  let undone = 0;
  let busy = true;
  showUndoToast({ text: 'Приоритет изменён', onUndo: () => { undone += 1; }, isBusy: () => busy, ms: 0 });

  const btn = findByClass(document.body, 'undo-toast-btn');
  assert.ok(btn, 'тост не найден в document.body');
  click(btn);
  assert.equal(undone, 0, 'undo не должен вызываться при busy');

  busy = false;
  flushPendingUndo();
  assert.equal(undone, 1, 'undo не сработал после flushPendingUndo');
  // Повторный flush не дублирует вызов.
  flushPendingUndo();
  assert.equal(undone, 1);
});

test('undo-тост: повторный show вытесняет предыдущий', async () => {
  globalThis.document = makeDocument();
  const { showUndoToast } = await import('../src/components/undo-toast.js');
  const first = showUndoToast({ text: 'Первый', onUndo: () => {}, ms: 0 });
  const second = showUndoToast({ text: 'Второй', onUndo: () => {}, ms: 0 });
  const toasts = findAllByClass(document.body, 'undo-toast');
  assert.equal(toasts.length, 1);
  assert.ok(toasts[0] === second.root);
  assert.ok(first.root.parentNode === null || !document.body.children.includes(first.root));
});

// --- 3. Свайпы: undo статуса, отмена при < порога ------------------------------

test('свайп-порог: сдвиг ниже порога не завершает жест (thresholdMet=false)', async () => {
  const { swipeState, swipeCommitThreshold } = await import('../src/components/task-swipe.js');
  const threshold = swipeCommitThreshold(300); // ceil(300*0.33)=99
  const state = swipeState(threshold - 1, 300);
  assert.equal(state.thresholdMet, false);
  assert.ok(state.progress < 1);
  const met = swipeState(threshold, 300);
  assert.equal(met.thresholdMet, true);
});

test('свайп: вертикальный скролл доминирует → действия нет (отмена)', async () => {
  const { swipeAction } = await import('../src/components/task-swipe.js');
  assert.equal(swipeAction(40, 120), 'none');
  assert.equal(swipeAction(-60, 90), 'none');
});

// --- 4. rescheduleTomorrow: локальная дата «завтра» и undo ---------------------

function makeFlowCtx(tasks) {
  const patched = [];
  return {
    patched,
    ctx: {
      client: {
        patch: async (p, body) => {
          patched.push({ p, body });
          return { ...tasks[0], ...body };
        },
      },
      state: { busy: false, tasks, cardError: null },
      render: () => {},
      outbox: null,
    },
  };
}

// rescheduleTomorrow берёт `new Date()` внутри модуля. Модуль резолвится один
// раз на прогон, поэтому фиксируем «сегодня» на уровне модуля: подменяем
// глобальный Date до первого импорта flow.js и восстанавливаем после каждого
// использования — так оба теста rescheduleTomorrow видят одну и ту же дату.
class FakeDate extends Date {
  constructor(...args) {
    if (args.length === 0) {
      super(TZ_TODAY.getTime());
    } else {
      super(...args);
    }
  }
  static now() {
    return TZ_TODAY.getTime();
  }
}

const OrigDate = globalThis.Date;

// Зафиксировать «сегодня» ДО импорта flow.js (flow.js читает Date только
// внутри rescheduleTomorrow, но импорт Happens до подмены в первом тесте —
// поэтому подменяем до импорта ниже).
globalThis.Date = FakeDate;

// rescheduleTomorrow возвращает исходную ссылку `task` (обновлённую в
// state.tasks) — результат берём из state.tasks.
// Бэкенд знает только dueAt (ISO): PATCH уходит с dueAt + dueHasTime=false.
test('rescheduleTomorrow: ставит завтрашнюю локальную дату и возвращает prevDueAt', async () => {
  const { rescheduleTomorrow } = await import('../src/screens/backlog/flow.js');
  const prevDueAt = '2026-12-14T00:00:00.000Z';
  const task = { id: 't1', title: 'Test', status: 'todo', priority: 1, dueAt: prevDueAt, dueHasTime: false };
  const { ctx, patched } = makeFlowCtx([task]);

  const result = await rescheduleTomorrow(ctx, task);
  assert.ok(result, 'rescheduleTomorrow вернул null');
  assert.equal(result.prevDueAt, prevDueAt);
  const saved = ctx.state.tasks.find((t) => t.id === 't1');
  // Дата «завтра» — локальная: сравниваем с локальным завтрашним днём.
  const tomorrow = new OrigDate(TZ_TODAY.getTime());
  tomorrow.setDate(tomorrow.getDate() + 1);
  const expected = new OrigDate(
    tomorrow.getFullYear(),
    tomorrow.getMonth(),
    tomorrow.getDate(),
    0, 0, 0, 0,
  ).toISOString();
  assert.equal(saved.dueAt, expected);
  assert.equal(saved.dueHasTime, false);
  assert.equal(patched.length, 1);
  assert.equal(patched[0].p, '/tasks/t1');
  // Сервер знает только dueAt — поле dueDate не должно уходить.
  assert.equal(patched[0].body.dueAt, expected);
  assert.equal(patched[0].body.dueDate, undefined);
  assert.equal(patched[0].body.dueHasTime, false);
});

test('rescheduleTomorrow: undo возвращает прежний dueAt (через PATCH)', async () => {
  const { rescheduleTomorrow } = await import('../src/screens/backlog/flow.js');
  const prevDueAt = '2026-12-15T00:00:00.000Z';
  const task = { id: 't1', title: 'Test', status: 'todo', priority: 1, dueAt: prevDueAt, dueHasTime: false };
  const { ctx, patched } = makeFlowCtx([task]);

  const result = await rescheduleTomorrow(ctx, task);
  assert.ok(result);
  // Undo (как в index.js): PATCH прежним dueAt.
  assert.equal(result.prevDueAt, prevDueAt);
  await ctx.client.patch(`/tasks/${result.task.id}`, { dueAt: result.prevDueAt });
  assert.equal(patched.length, 2);
  assert.equal(patched[1].body.dueAt, prevDueAt);
});

// --- 5. Матрица: перенос с undo при непустых task.priorities -------------------

function makeTask(id, priority, overrides = {}) {
  return {
    id,
    title: `Задача ${id}`,
    status: 'todo',
    priority,
    dueAt: null,
    dueHasTime: true,
    tags: [],
    ...overrides,
  };
}

test('матрица: перенос задачи с непустыми priorities двигает карточку и счётчики', async () => {
  const { matrixView } = await import('../src/screens/backlog/matrix-view.js');
  const { groupMatrix, visibleTasks } = await import('../src/screens/backlog/logic.js');
  const { DEFAULT_PRIORITIES } = await import('../src/lib/user-priorities.js');

  // Квадранты матрицы: 0 = A+B, 1 = ¬A+B, 2 = A+¬B, 3 = ¬A+¬B.
  // A = axis 0 («срочно»), B = axis 1 («важно»).
  // priorities [{0:true},{1:false}] → A=true, B=false → квадрант 2.
  const task = makeTask('t-ax', 1, {
    priorities: [
      { position: 0, isSet: true },
      { position: 1, isSet: false },
    ],
  });

  const state = { tasks: [task], filters: { filter: 'all', q: '' } };
  const groups = groupMatrix(visibleTasks(state), DEFAULT_PRIORITIES);
  assert.equal(groups['2'].length, 1, `квадрант 2: ${JSON.stringify(groups)}`);
  assert.equal(groups['0'].length, 0);

  const node = matrixView(state, {
    onOpen: () => {},
    now: new Date('2026-12-11T12:00:00'),
    priorities: DEFAULT_PRIORITIES,
  });

  const quads = findAllByClass(node, 'quad');
  const quad = quads.find((q) => q.attrs['data-quad'] === '2');
  assert.ok(quad, `квадрант 2 не найден; есть: ${quads.map((q) => q.attrs['data-quad']).join(', ')}`);
  const cnt = findByClass(quad, 'quad-cnt');
  assert.equal(cnt.textContent, '1');
  const items = findAllByClass(quad, 'q-item');
  assert.equal(items.length, 1);
  assert.equal(items[0].attrs['data-task-id'], 't-ax');
});

test('матрица: undo приоритета возвращает задачу в прежний квадрант', async () => {
  const { setTaskPriority, undoTaskPriority } = await import('../src/screens/backlog/flow.js');
  const { groupMatrix } = await import('../src/screens/backlog/logic.js');
  const { DEFAULT_PRIORITIES } = await import('../src/lib/user-priorities.js');
  // Квадранты: 0 = A+B (P0), 2 = A+¬B (P2). A = axis 0, B = axis 1.
  const task = makeTask('t-p', 0, { priority: 0 });
  // После PATCH задача хранит явные оси: priority=2 → A=true, B=false ( квадрант '2').
  // undoTaskPriority ставит legacy priority, поэтому оси надо сбрасывать в
  // явные для прежнего квадранта (как это делает бот/оптимистичное обновление).
  const patched = [];
  const state = { busy: false, tasks: [task], cardError: null };
  const ctx = {
    client: {
      patch: async (p, body) => {
        patched.push({ p, body });
        const t = state.tasks.find((x) => x.id === task.id);
        Object.assign(t, body);
        // Явные оси по legacy-приоритету (0→A+B, 2→A+¬B) — как на сервере.
        if (body.priority === 0) {
          t.priorities = [
            { position: 0, isSet: true },
            { position: 1, isSet: true },
          ];
        } else if (body.priority === 2) {
          t.priorities = [
            { position: 0, isSet: true },
            { position: 1, isSet: false },
          ];
        }
        return t;
      },
    },
    state,
    render: () => {},
    outbox: null,
  };

  // Квадрант P0 (A+B) = '0'.
  assert.equal(groupMatrix([task], DEFAULT_PRIORITIES)['0'].length, 1);

  // Перенос P0 → P2 (квадрант A+¬B = '2').
  const result = await setTaskPriority(ctx, task, 2);
  assert.ok(result, 'setTaskPriority вернул null');
  assert.equal(result.prevPriority, 0);
  assert.equal(state.tasks[0].priority, 2);
  assert.equal(groupMatrix([state.tasks[0]], DEFAULT_PRIORITIES)['2'].length, 1);
  assert.equal(groupMatrix([state.tasks[0]], DEFAULT_PRIORITIES)['0'].length, 0);

  // Undo → прежний приоритет. Задача в state уже обновлена (priority=2,
  // явные оси A+¬B). Берём снимок result.task (как index.js), но у него
  // нет осей, поэтому для undo берём актуальный объект из state.
  const current = state.tasks.find((t) => t.id === 't-p');
  await undoTaskPriority(ctx, current, result.prevPriority);
  assert.equal(state.tasks[0].priority, 0);
  assert.equal(groupMatrix([state.tasks[0]], DEFAULT_PRIORITIES)['0'].length, 1);
  assert.equal(patched.length, 2);
  assert.equal(patched[0].body.priority, 2);
  assert.equal(patched[1].body.priority, 0);
});

test('матрица: undo статуса свайпа возвращает прежний статус', async () => {
  const { doneTask, undoTaskStatus } = await import('../src/screens/backlog/flow.js');
  const task = makeTask('t-s', 1, { status: 'todo' });
  const patched = [];
  const state = { busy: false, tasks: [task], cardError: null };
  const ctx = {
    client: {
      patch: async (p, body) => {
        patched.push({ p, body });
        const t = state.tasks.find((x) => x.id === task.id);
        Object.assign(t, body);
        return t;
      },
    },
    state,
    render: () => {},
    outbox: null,
  };

  const result = await doneTask(ctx, task);
  assert.ok(result, 'doneTask вернул null');
  assert.equal(result.prevStatus, 'todo');
  assert.equal(state.tasks[0].status, 'done');

  await undoTaskStatus(ctx, result.task, result.prevStatus);
  assert.equal(state.tasks[0].status, 'todo');
  assert.equal(patched.length, 2);
  assert.equal(patched[1].body.status, 'todo');
});

// --- 6. Календарь: «Месяц/Неделя», граница дня weekView ------------------------

test('календарь: weekView строит неделю Пн–Вс вокруг выбранного дня (локальные даты)', async () => {
  const { calendarView } = await import('../src/screens/backlog/calendar-view.js');
  // Среда 10 июня 2026 (day=3 в JS: 0=Вс..3=Ср). Неделя: Пн 8 — Вс 14 июня.
  const state = {
    tasks: [],
    filters: { filter: 'all', q: '' },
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

  const week = findByClass(node, 'cal-week');
  assert.ok(week, 'cal-week не найден');
  const days = week.children;
  assert.equal(days.length, 7);
  const isos = days.map((d) => d.attrs['data-day']);
  assert.deepEqual(isos, [
    '2026-06-08', '2026-06-09', '2026-06-10', '2026-06-11',
    '2026-06-12', '2026-06-13', '2026-06-14',
  ]);
  // Выбранный день помечен.
  const sel = days[2];
  assert.ok(sel.classList.contains('cal-day-selected'));
});

test('календарь: weekView для воскресенья — неделя начинается с предыдущего Пн', async () => {
  const { calendarView } = await import('../src/screens/backlog/calendar-view.js');
  // Воскресенье 14 июня 2026.
  const state = {
    tasks: [],
    filters: { filter: 'all', q: '' },
    calYear: 2026,
    calMonth: 5,
    calDay: '2026-06-14',
    calendarView: 'week',
  };
  const node = calendarView(state, {
    onOpen: () => {},
    onSelectDay: () => {},
    onMonthChange: () => {},
    onCalendarView: () => {},
    now: new Date('2026-06-14T12:00:00'),
  });
  const days = findByClass(node, 'cal-week').children;
  assert.equal(days[0].attrs['data-day'], '2026-06-08');
  assert.equal(days[6].attrs['data-day'], '2026-06-14');
});

test('календарь: сегменты «Месяц/Неделя» вызывают onCalendarView', async () => {
  const { calendarView } = await import('../src/screens/backlog/calendar-view.js');
  const state = {
    tasks: [],
    filters: { filter: 'all', q: '' },
    calYear: 2026,
    calMonth: 5,
    calDay: '2026-06-10',
    calendarView: 'month',
  };
  let switched = null;
  const node = calendarView(state, {
    onOpen: () => {},
    onSelectDay: () => {},
    onMonthChange: () => {},
    onCalendarView: (v) => { switched = v; },
    now: new Date('2026-06-10T12:00:00'),
  });
  const segBtns = findAllByClass(node, 'cal-seg-btn');
  assert.equal(segBtns.length, 2);
  click(segBtns[1]); // «Неделя»
  assert.equal(switched, 'week');
});

test('календарь: заголовок месяца открывает шторку месяца/года (onMonthPicker)', async () => {
  const { calendarView } = await import('../src/screens/backlog/calendar-view.js');
  const state = {
    tasks: [],
    filters: { filter: 'all', q: '' },
    calYear: 2026,
    calMonth: 5,
    calDay: '2026-06-10',
    calendarView: 'month',
  };
  let pickerArgs = null;
  const node = calendarView(state, {
    onOpen: () => {},
    onSelectDay: () => {},
    onMonthChange: () => {},
    onCalendarView: () => {},
    onMonthPicker: (y, m) => { pickerArgs = { y, m }; },
    now: new Date('2026-06-10T12:00:00'),
  });
  const title = findByClass(node, 'cal-title-btn');
  assert.ok(title, 'кнопка-заголовок месяца не найдена');
  click(title);
  assert.deepEqual(pickerArgs, { y: 2026, m: 5 });
});

// --- 7. Граница дня weekView в UTC+3 и UTC−5 (дочерний процесс с TZ) -----------

for (const tz of ['Europe/Moscow', 'America/New_York']) {
  test(`календарь: граница дня weekView при TZ=${tz} (локальный день, не toISOString)`, () => {
    const out = execFileSync(process.execPath, [FIXTURE, tz], { encoding: 'utf8' });
    const report = JSON.parse(out);
    assert.ok(report.ok, `TZ=${tz}: ${report.detail}`);
  });
}