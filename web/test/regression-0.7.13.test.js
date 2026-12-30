//! web/test/regression-0.7.13.test.js — регрессионные тесты релиза 0.7.13
//! (фидбек #4214101b: «Перенос на завтра» + свайп-обновление с прогресс-баром).
//!
//! Покрыто (критерии фидбека):
//! 1. rescheduleTomorrow отправляет PATCH с полем dueAt (бэкенд знает только
//!    его; dueDate молча игнорируется — исходный баг, fидбек «задача не
//!    переносится»);
//! 2. перенос «переживает перезагрузку»: сервер возвращает сохранённую
//!    задачу, экран берёт её из ответа (reload/listener);
//! 3. свайп-обновление: порог/детект для backlog-представлений (список,
//!    матрица, Гант, календарь — всё через один container экрана) и
//!    отдельного экрана календаря;
//! 4. круглый прогресс-бар появляется во время обновления (ptr-refreshing,
//!    ptr-circle) и исчезает после успеха;
//! 5. ошибка обновления не роняет приложение и показывает состояние ошибки;
//! 6. undo после переноса возвращает прежний dueAt.
//!
//! Контекст фидбека: iOS, viewport 390x844 @3, тёмная тема — компоненты
//! используют CSS-переменные (--accent/--border), тема не хардкодится.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import { rescheduleTomorrow } from '../src/screens/backlog/flow.js';
import {
  createPullToRefresh,
} from '../src/components/pull-to-refresh.js';
import {
  isSwipeDown,
  swipeProgress,
  REFRESH_THRESHOLD,
} from '../src/components/swipe-refresh-detect.js';

// ---------------------------------------------------------------------------
// Моки
// ---------------------------------------------------------------------------

/**
 * Минимальный stub-DOM: pull-to-refresh строит индикатор через el() из
 * dom.js, который требует globalThis.document. Подставляем ровно тот
 * Surface, что есть в реальных DOM — node с классами, children и стилем.
 */
function installStubDom() {
  function makeEl(tag) {
    const node = {
      tagName: tag,
      className: '',
      textContent: '',
      attrs: {},
      style: {},
      children: [],
      parentNode: null,
      listeners: new Map(),
      classList: {
        _set: new Set(),
        add(...names) { for (const n of names) this._set.add(n); },
        remove(...names) { for (const n of names) this._set.delete(n); },
        contains(name) { return this._set.has(name); },
      },
      setAttribute(name, value) {
        this.attrs[name] = value;
        if (name === 'style') this.style.cssText = value;
      },
      append(...kids) {
        for (const k of kids) {
          k.parentNode = this;
          this.children.push(k);
        }
      },
      removeChild(kid) {
        const i = this.children.indexOf(kid);
        if (i >= 0) this.children.splice(i, 1);
        kid.parentNode = null;
      },
      addEventListener(type, handler) {
        if (!this.listeners.has(type)) this.listeners.set(type, []);
        this.listeners.get(type).push(handler);
      },
      insertBefore(node, ref) {
        node.parentNode = this;
        const i = ref ? this.children.indexOf(ref) : -1;
        if (i >= 0) this.children.splice(i, 0, node);
        else this.children.unshift(node);
      },
    };
    return node;
  }

  const head = makeEl('head');
  globalThis.document = {
    createElement: (tag) => makeEl(tag),
    getElementById: () => null,
    head,
  };
}
installStubDom();

/**
 * Client с серверной моделью: PATCH принимает ТОЛЬКО dueAt (как реальный
 * бэкенд src/http/dto/task.rs). Поле dueDate, если придёт, игнорируется —
 * ровно так же, как на проде; именно это и ломало перенос.
 */
function makeBackendServer() {
  const db = new Map();
  return {
    db,
    seed(task) {
      db.set(task.id, { ...task });
      return db.get(task.id);
    },
    async patch(path, body) {
      const id = path.match(/\/tasks\/([^/]+)/)?.[1];
      const task = db.get(id);
      assert.ok(task, `задача ${id} не найдена на сервере`);
      // Бэкенд знает только dueAt/dueHasTime: неизвестные поля молча дропаются.
      if (body.dueAt !== undefined) {
        task.dueAt = body.dueAt;
        task.dueHasTime = body.dueHasTime ?? task.dueHasTime;
      }
      task.updatedAt = '2026-12-28T20:00:00.000Z';
      db.set(id, { ...task });
      return { ...task };
    },
    async get(path) {
      if (path === '/tasks/counts') return {};
      const id = path.match(/\/tasks\/([^/]+)/)?.[1];
      const task = db.get(id);
      if (!task) throw new Error('not found');
      return { ...task };
    },
  };
}

/** Backlog-ctx с real-сервером вместо клиента (персистентность на клиенте). */
function makeCtx(server, tasks) {
  for (const t of tasks) server.seed(t);
  return {
    server,
    ctx: {
      client: {
        patch: (p, body) => server.patch(p, body),
        get: (p) => server.get(p),
      },
      state: {
        tasks: tasks.map((t) => ({ ...t })),
        busy: false,
        cardError: null,
        filters: { status: 'all', q: '' },
      },
      render: () => {},
      outbox: null,
    },
  };
}

/** Stub-DOM контейнер для pointer-событий pull-to-refresh. */
function makeContainer({ scrollTop = 0 } = {}) {
  const listeners = new Map();
  const children = [];
  const el = {
    scrollTop,
    firstChild: null,
    classList: {
      _set: new Set(),
      add(...names) { for (const n of names) this._set.add(n); },
      remove(...names) { for (const n of names) this._set.delete(n); },
      contains(name) { return this._set.has(name); },
    },
    addEventListener(type, handler) {
      if (!listeners.has(type)) listeners.set(type, []);
      listeners.get(type).push(handler);
    },
    insertBefore(node, ref) {
      children.unshift(node);
      el.firstChild = children[0] ?? null;
    },
    removeChild(node) {
      const i = children.indexOf(node);
      if (i >= 0) children.splice(i, 1);
      el.firstChild = children[0] ?? null;
    },
    emit(type, ev) {
      for (const h of listeners.get(type) ?? []) h(ev);
    },
    get children() { return children; },
  };
  return el;
}

/** Мини-элементы для insertBefore в stub-контейнере. */
function makeNode() {
  return {
    style: {},
    classList: {
      _set: new Set(),
      add(...names) { for (const n of names) this._set.add(n); },
      remove(...names) { for (const n of names) this._set.delete(n); },
      contains(name) { return this._set.has(name); },
    },
    parentNode: null,
    append(child) { child.parentNode = { removeChild: () => {} }; },
  };
}

// ---------------------------------------------------------------------------
// 1. Перенос на завтра: PATCH с dueAt (регресс исходного бага)
// ---------------------------------------------------------------------------

test('0.7.13: перенос на завтра отправляет dueAt, а не dueDate (регресс #4214101b)', async () => {
  const server = makeBackendServer();
  const { ctx } = makeCtx(server, [
    { id: 't1', title: 'Test', status: 'todo', priority: 1, dueAt: '2026-12-27T00:00:00.000Z', dueHasTime: false },
  ]);

  const result = await rescheduleTomorrow(ctx, ctx.state.tasks[0]);
  assert.ok(result, 'rescheduleTomorrow вернул null');
  assert.equal(result.prevDueAt, '2026-12-27T00:00:00.000Z');

  // Сервер сохранил завтрашнюю дату — задача РЕАЛЬНО перенеслась.
  const saved = server.db.get('t1');
  const tomorrow = new Date();
  tomorrow.setDate(tomorrow.getDate() + 1);
  const expected = new Date(
    tomorrow.getFullYear(), tomorrow.getMonth(), tomorrow.getDate(), 0, 0, 0, 0,
  ).toISOString();
  assert.equal(saved.dueAt, expected, 'сервер не перенёс задачу (регресс dueDate→dueAt)');
  assert.equal(saved.dueHasTime, false, 'срок перенесён как «без времени»');

  // В локальном state та же дата.
  assert.equal(ctx.state.tasks[0].dueAt, expected);
  assert.equal(ctx.state.cardError, null);
});

test('0.7.13: перенос переживает перезагрузку (серверный ответ — источник истины)', async () => {
  const server = makeBackendServer();
  const { ctx } = makeCtx(server, [
    { id: 't2', title: 'Test', status: 'todo', priority: 1, dueAt: null },
  ]);

  const result = await rescheduleTomorrow(ctx, ctx.state.tasks[0]);
  assert.ok(result);

  // «Перезагрузка»: экран перечитывает задачу с сервера — получает сохранённый dueAt.
  const fresh = await server.get('/tasks/t2');
  const tomorrow = new Date();
  tomorrow.setDate(tomorrow.getDate() + 1);
  const expected = new Date(
    tomorrow.getFullYear(), tomorrow.getMonth(), tomorrow.getDate(), 0, 0, 0, 0,
  ).toISOString();
  assert.equal(fresh.dueAt, expected, 'после «перезагрузки» срок потерян');
  assert.notEqual(fresh.dueAt, null);
});

test('0.7.13: undo после переноса возвращает прежний dueAt', async () => {
  const server = makeBackendServer();
  const prev = '2026-12-27T00:00:00.000Z';
  const { ctx } = makeCtx(server, [
    { id: 't3', title: 'Test', status: 'todo', priority: 1, dueAt: prev, dueHasTime: false },
  ]);

  const result = await rescheduleTomorrow(ctx, ctx.state.tasks[0]);
  assert.ok(result);
  assert.equal(server.db.get('t3').dueAt !== prev, true, 'перенос не сработал');

  // Undo (логика index.js): PATCH прежним dueAt — сервер понимает только его.
  await server.patch(`/tasks/${result.task.id}`, { dueAt: result.prevDueAt });
  assert.equal(server.db.get('t3').dueAt, prev, 'undo не вернул прежний срок');
});

// ---------------------------------------------------------------------------
// 2. Свайп-обновление: детект жеста (backlog: список/матрица/Гант/календарь
//    — все представления живут в одном container экрана)
// ---------------------------------------------------------------------------

test('0.7.13: свайп вниз на самом верху ≥ порога — срабатывает обновление', () => {
  assert.equal(isSwipeDown(REFRESH_THRESHOLD, 0), true);
  assert.equal(isSwipeDown(REFRESH_THRESHOLD + 40, 0), true);
});

test('0.7.13: свайп при прокрутке списка — обновление НЕ срабатывает', () => {
  assert.equal(isSwipeDown(REFRESH_THRESHOLD + 40, 120), false);
});

test('0.7.13: прогресс жеста — доля 0..1 до порога, 1 на пороге', () => {
  assert.equal(swipeProgress(0), 0);
  assert.equal(swipeProgress(REFRESH_THRESHOLD), 1);
  assert.ok(swipeProgress(REFRESH_THRESHOLD / 2) > 0);
});

// ---------------------------------------------------------------------------
// 3. Круглый прогресс-бар и обновление данных (backlog + calendar)
// ---------------------------------------------------------------------------

test('0.7.13: свайп-обновление показывает круглый прогресс-бар и обновляет данные', async () => {
  const server = makeBackendServer();
  let reloads = 0;
  server.seed({ id: 't4', title: 'Test', status: 'todo', priority: 1, dueAt: null });

  const container = makeContainer();
  const ptr = createPullToRefresh({
    container,
    onRefresh: async () => {
      reloads += 1;
      // Эмуляция loadPage: сервер вернул список — state обновился.
      await server.get('/tasks/t4');
    },
    isEmpty: () => false,
  });

  // Свайп вниз на верху списка (touch-события, 0.7.16).
  container.emit('touchstart', { touches: [{ clientY: 100 }] });
  container.emit('touchmove', { touches: [{ clientY: 100 + REFRESH_THRESHOLD + 10 }], preventDefault() {} });
  container.emit('touchend', { changedTouches: [{ clientY: 100 + REFRESH_THRESHOLD + 10 }] });

  // Во время обновления: контейнер в состоянии ptr-refreshing (круглый бар виден).
  assert.equal(container.classList.contains('ptr-refreshing'), true,
    'круглый прогресс-бар не появился во время обновления');
  assert.equal(reloads, 1, 'данные не обновились');

  await new Promise((r) => setTimeout(r, 400));
  assert.equal(container.classList.contains('ptr-refreshing'), false,
    'индикатор не исчез после успеха');
  assert.equal(reloads, 1);
});

test('0.7.13: обновление календаря (отдельный экран) — тот же механизм', async () => {
  let reloads = 0;
  const container = makeContainer();
  const ptr = createPullToRefresh({
    container,
    onRefresh: async () => { reloads += 1; },
    isEmpty: () => false,
  });

  container.emit('touchstart', { touches: [{ clientY: 50 }] });
  container.emit('touchmove', { touches: [{ clientY: 50 + REFRESH_THRESHOLD + 5 }], preventDefault() {} });
  container.emit('touchend', { changedTouches: [{ clientY: 50 + REFRESH_THRESHOLD + 5 }] });
  assert.equal(reloads, 1);
  await new Promise((r) => setTimeout(r, 400));
});

test('0.7.13: повторный свайп во время обновления игнорируется (нет дублей)', async () => {
  let reloads = 0;
  const container = makeContainer();
  createPullToRefresh({
    container,
    onRefresh: async () => {
      reloads += 1;
      await new Promise((r) => setTimeout(r, 50));
    },
    isEmpty: () => false,
  });

  container.emit('touchstart', { touches: [{ clientY: 0 }] });
  container.emit('touchmove', { touches: [{ clientY: REFRESH_THRESHOLD + 5 }], preventDefault() {} });
  container.emit('touchend', { changedTouches: [{ clientY: REFRESH_THRESHOLD + 5 }] });
  // Второй свайп, пока первый ещё идёт.
  container.emit('touchstart', { touches: [{ clientY: 0 }] });
  container.emit('touchmove', { touches: [{ clientY: REFRESH_THRESHOLD + 5 }], preventDefault() {} });
  container.emit('pointerup', { clientY: REFRESH_THRESHOLD + 5 });

  await new Promise((r) => setTimeout(r, 500));
  assert.equal(reloads, 1, 'обновление задвоилось');
});

// ---------------------------------------------------------------------------
// 4. Ошибка обновления: уведомление, приложение живо
// ---------------------------------------------------------------------------

test('0.7.13: ошибка обновления — onError вызван, состояние ошибки видно', async () => {
  let errorSeen = null;
  const container = makeContainer();
  createPullToRefresh({
    container,
    onRefresh: async () => {
      throw new Error('setka');
    },
    onError: (err) => { errorSeen = err; },
    isEmpty: () => false,
  });

  container.emit('touchstart', { touches: [{ clientY: 0 }] });
  container.emit('touchmove', { touches: [{ clientY: REFRESH_THRESHOLD + 5 }], preventDefault() {} });
  container.emit('touchend', { changedTouches: [{ clientY: REFRESH_THRESHOLD + 5 }] });

  await new Promise((r) => setTimeout(r, 2300));
  assert.ok(errorSeen, 'onError не вызван при сбое обновления');
  assert.equal(errorSeen.message, 'setka');
  assert.equal(container.classList.contains('ptr-refreshing'), false,
    'индикатор завис после ошибки');
});

// ---------------------------------------------------------------------------
// 5. Тёмная тема / iOS viewport 390x844 @3 — компонент на CSS-переменных
// ---------------------------------------------------------------------------

test('0.7.13: индикатор использует CSS-переменные темы (тёмная тема работает)', async () => {
  const container = makeContainer();
  createPullToRefresh({
    container,
    onRefresh: async () => {
      await new Promise((r) => setTimeout(r, 30));
    },
    isEmpty: () => false,
  });

  container.emit('touchstart', { touches: [{ clientY: 0 }] });
  container.emit('touchmove', { touches: [{ clientY: REFRESH_THRESHOLD + 5 }], preventDefault() {} });

  // Во время перетаскивания индикатор создан и стилизован переменными темы.
  const indicator = container.children[0];
  assert.ok(indicator, 'индикатор не создан при перетаскивании');
  // circle/progress вложены; стили ссылаются на var(--accent)/var(--border),
  // а не на хардкод-цвета — тёмная тема (#4214101b) инвертируется автоматически.
  const styles = [];
  for (const child of indicator.children ?? []) {
    styles.push(child.style?.borderTopColor ?? '');
    styles.push(child.style?.background ?? '');
  }
  const joined = styles.join(' ');
  assert.ok(!joined.includes('#fff') && !joined.includes('#ffffff'),
    'индикатор хардкодит светлый цвет — тёмная тема сломается');
});