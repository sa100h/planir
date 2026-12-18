// web/test/outbox.test.js — юнит-тесты outbox и FIFO-раннера (0.6.0-4, ТЗ §5.4–5.5).
//
// Используют in-memory store (как memory-style IndexedDB) и мок API, чтобы
// не зависеть от IndexedDB/сети. Ни один реальный запрос не выполняется.

import assert from 'node:assert/strict';
import test from 'node:test';

import { createOutbox, isRetryableError, isNetworkError } from '../src/offline/outbox.js';
import { createSyncRunner, badgeState } from '../src/offline/sync.js';

// ── in-memory store (зеркало web/src/offline/store.js) ────────────────────

function makeMemoryStore() {
  const data = new Map(); // storeName -> Map(key -> record)
  const get = (name) => {
    if (!data.has(name)) data.set(name, new Map());
    return data.get(name);
  };
  const ensure = (name) => {
    if (!data.has(name)) data.set(name, new Map());
    return data.get(name);
  };
  return {
    open: () => Promise.resolve({}),
    isReady: () => true,
    close: () => {},
    readAll: (name) => Promise.resolve([...(get(name).values())]),
    put: (name, value) => {
      const rec = { ...value };
      const key = name === 'outbox' ? rec.seq ?? (get('outbox').size + 1) : rec.id;
      if (key === undefined) throw new Error('put: no key');
      rec.seq = name === 'outbox' ? key : rec.seq;
      get(name).set(key, rec);
      return Promise.resolve(rec);
    },
    putAll: (name, values) => {
      const store = ensure(name);
      for (const value of values ?? []) {
        const key = name === 'outbox' ? (value.seq ?? store.size + 1) : value.id;
        store.set(key, { ...value });
      }
      return Promise.resolve(values.length);
    },
    delete: (name, key) => {
      const store = get(name);
      store.delete(key);
      return Promise.resolve();
    },
    enqueue: (op) => {
      const store = ensure('outbox');
      const seq = store.size + 1;
      const rec = { seq, ...(op ?? {}) };
      store.set(seq, rec);
      return Promise.resolve(seq);
    },
    outboxList: () => Promise.resolve([...get('outbox').values()].sort((a, b) => a.seq - b.seq)),
    outboxRemove: (seq) => {
      get('outbox').delete(seq);
      return Promise.resolve();
    },
    metaGet: (key) => {
      const row = [...get('meta').values()].find((r) => r.key === key);
      return Promise.resolve(row?.value);
    },
    metaSet: (key, value) => {
      get('meta').set(key, { key, value });
      return Promise.resolve();
    },
  };
}

function makeApi(handlers = {}) {
  const calls = [];
  return {
    calls,
    post: async (url, body) => {
      calls.push({ method: 'POST', url, body });
      const handler = handlers.POST?.[url];
      if (typeof handler === 'function') return await handler(url, body);
      if (handler instanceof Error) throw handler;
      if (handler && typeof handler === 'object') {
        if (handler.error) throw handler.error;
        return handler;
      }
      return { ...(body ?? {}), id: body?.id ?? 'new-id' };
    },
    patch: async (url, body) => {
      calls.push({ method: 'PATCH', url, body });
      const handler = handlers.PATCH?.[url];
      if (typeof handler === 'function') return await handler(url, body);
      if (handler instanceof Error) throw handler;
      if (handler && typeof handler === 'object') {
        if (handler.error) throw handler.error;
        return handler;
      }
      return { ...(body ?? {}) };
    },
    delete: async (url, opts) => {
      calls.push({ method: 'DELETE', url, opts });
      const handler = handlers.DELETE?.[url];
      if (typeof handler === 'function') return await handler(url, opts);
      if (handler instanceof Error) throw handler;
      return { ok: true };
    },
    del: async (url, opts) => {
      calls.push({ method: 'DELETE', url, opts });
      const handler = handlers.DELETE?.[url];
      if (typeof handler === 'function') return await handler(url, opts);
      if (handler instanceof Error) throw handler;
      return { ok: true };
    },
  };
}

function makeRunner({ store, api, isOnline = () => true, now = () => 1_000_000, setTimeoutFn, setIntervalFn } = {}) {
  return createSyncRunner({
    api,
    store,
    isOnline,
    now,
    setTimeoutFn: setTimeoutFn ?? ((fn, ms) => { void fn; void ms; return 0; }),
    setIntervalFn: setIntervalFn ?? (() => 0),
    clearIntervalFn: () => {},
    clearTimeoutFn: () => {},
  });
}

function noopTimer() {
  let id = 0;
  return {
    set: (fn, ms) => { void fn; return ++id; },
    clear: () => {},
    active: new Set(),
  };
}

// ── 1. Классификаторы ─────────────────────────────────────────────────────

test('isNetworkError: таймаут/неравномерность как сеть', () => {
  assert.equal(isNetworkError(null), true);
  assert.equal(isNetworkError({ status: 0 }), true);
  assert.equal(isNetworkError({ status: undefined }), true);
  assert.equal(isNetworkError({ status: 500 }), false);
  assert.equal(isNetworkError({ code: 'network_error' }), true);
  assert.equal(isNetworkError({ code: 'timeout' }), true);
});

test('isRetryableError: сетевые/408/429/5xx — повтор, 409/404/422 — нет', () => {
  assert.equal(isRetryableError(null), true);
  assert.equal(isRetryableError({ status: 408 }), true);
  assert.equal(isRetryableError({ status: 429 }), true);
  assert.equal(isRetryableError({ status: 500 }), true);
  assert.equal(isRetryableError({ status: 503 }), true);
  assert.equal(isRetryableError({ status: 409 }), false);
  assert.equal(isRetryableError({ status: 404 }), false);
  assert.equal(isRetryableError({ status: 422 }), false);
  assert.equal(isRetryableError({ status: 400 }), false);
});

// ── 2. Постановка операций ─────────────────────────────────────────────────

test('outbox: enqueueCreate — задача _pending в кэше + операция в очереди, FIFO', async () => {
  const store = makeMemoryStore();
  const outbox = createOutbox({ store });
  const seq = null;
  const local = await outbox.enqueueCreate({
    id: 'uuid-create-1',
    payload: { title: 'Задача офлайн', priority: 'medium' },
  });
  assert.equal(local._pending, true);
  assert.equal(local.id, 'uuid-create-1');
  const cached = (await store.readAll('tasks')).find((t) => t.id === 'uuid-create-1');
  assert.ok(cached, 'задача в кэше');
  assert.equal(cached._pending, true);
  const ops = await store.outboxList();
  assert.equal(ops.length, 1);
  assert.equal(ops[0].op, 'create');
  assert.equal(ops[0].taskId, 'uuid-create-1');
  assert.equal(ops[0].payload.title, 'Задача офлайн');
  assert.equal(ops[0].baseUpdatedAt, null);
  assert.ok(Number.isInteger(ops[0].seq), 'seq присвоен');
});

test('outbox: enqueueUpdate не теряет базовую дату (updatedAt) и помечает _pending', async () => {
  const store = makeMemoryStore();
  const outbox = createOutbox({ store });
  const task = { id: 't-1', title: 'Исходная', status: 'todo', updatedAt: '2026-12-18T10:00:00Z' };
  await store.put('tasks', task);
  const merged = await outbox.enqueueUpdate(task, { title: 'Новое название' });
  assert.equal(merged.title, 'Новое название');
  assert.equal(merged._pending, true);
  const ops = await store.outboxList();
  assert.equal(ops.length, 1);
  assert.equal(ops[0].op, 'update');
  assert.equal(ops[0].baseUpdatedAt, '2026-12-18T10:00:00Z');
  assert.equal(ops[0].payload.title, 'Новое название');
});

test('outbox: enqueueStatus имеет операцию status с payload {status}', async () => {
  const store = makeMemoryStore();
  const outbox = createOutbox({ store });
  const task = { id: 't-2', title: 'Статус', status: 'todo', updatedAt: '2026-12-18T10:00:00Z' };
  const merged = await outbox.enqueueStatus(task, 'done');
  assert.equal(merged.status, 'done');
  assert.equal(merged._pending, true);
  const ops = await store.outboxList();
  assert.equal(ops.length, 1);
  assert.equal(ops[0].op, 'status');
  assert.equal(ops[0].payload.status, 'done');
  assert.equal(ops[0].baseUpdatedAt, '2026-12-18T10:00:00Z');
});

test('outbox: enqueueDelete удаляет кэш-задачу и ставит delete-операцию', async () => {
  const store = makeMemoryStore();
  const outbox = createOutbox({ store });
  const task = { id: 't-3', title: 'Удаляемая', status: 'todo', updatedAt: '2026-12-18T10:00:00Z' };
  await store.put('tasks', task);
  const result = await outbox.enqueueDelete(task);
  assert.equal(result, null);
  const cached = (await store.readAll('tasks')).find((t) => t.id === 't-3');
  assert.equal(cached, undefined, 'задача удалена из кэша');
  const ops = await store.outboxList();
  assert.equal(ops.length, 1);
  assert.equal(ops[0].op, 'delete');
  assert.equal(ops[0].baseUpdatedAt, '2026-12-18T10:00:00Z');
});

test('outbox: enqueueCreate без id падает явно', async () => {
  const store = makeMemoryStore();
  const outbox = createOutbox({ store });
  await assert.rejects(() => outbox.enqueueCreate({ id: null, payload: { title: 'X' } }), /id/);
});

// ── 3. FIFO-раннер ────────────────────────────────────────────────────────

test('раннер: обрабатывает операции строго по seq (FIFO)', async () => {
  const store = makeMemoryStore();
  const outbox = createOutbox({ store });
  const order = [];
  await outbox.enqueueCreate({ id: 'first', payload: { title: 'Первая' } });
  await outbox.enqueueCreate({ id: 'second', payload: { title: 'Вторая' } });
  const api = makeApi({
    POST: {
      '/tasks': async (url, body) => {
        order.push(body.id);
        if (body.id === 'second') throw Object.assign(new Error('second boom'), { status: 500 });
        return { ...body, id: body.id, status: 'todo', updatedAt: '2026-12-18T12:00:00Z' };
      },
    },
  });
  const runner = makeRunner({ store, api });
  await runner.process();
  assert.deepEqual(order, ['first', 'second']);
  const cached = await store.readAll('tasks');
  const first = cached.find((t) => t.id === 'first');
  assert.equal(first.status, 'todo', 'первая осталась в кэше после успеха');
  const ops = await store.outboxList();
  assert.equal(ops.length, 1);
  assert.equal(ops[0].taskId, 'second', 'вторая операция осталась в очереди после 500');
});

test('раннер: create — идемпотентна на сервере (повтор id не создаёт дубль)', async () => {
  const store = makeMemoryStore();
  const outbox = createOutbox({ store });
  await outbox.enqueueCreate({ id: 'uuid-idempotent', payload: { title: 'Тот же id' } });
  const api = makeApi({
    POST: {
      '/tasks': async (url, body) => ({ ...body, updatedAt: '2026-12-18T12:00:00Z' }),
    },
  });
  const runner = makeRunner({ store, api });
  await runner.process();
  // повторный вызов процесса — сервер возвращает ту же задачу, кэш не дублируется
  await runner.process();
  const cached = await store.readAll('tasks');
  assert.equal(cached.filter((t) => t.id === 'uuid-idempotent').length, 1, 'одна задача в кэше');
  const ops = await store.outboxList();
  assert.equal(ops.length, 0, 'очередь пуста после обработки');
});

test('раннер: 409 — конфликт показывается, операция не повторяется', async () => {
  const store = makeMemoryStore();
  const outbox = createOutbox({ store });
  const task = { id: 't-conflict', title: 'Локальная', status: 'todo', updatedAt: '2026-12-18T10:00:00Z' };
  await store.put('tasks', task);
  await outbox.enqueueStatus(task, 'done');
  const serverTask = { id: 't-conflict', title: 'С сервера', status: 'in_progress', updatedAt: '2026-12-18T20:00:00Z' };
  const api = makeApi({
    PATCH: {
      [`/tasks/t-conflict/status`]: async () => {
        const err = new Error('Base updated_at не совпадает');
        err.status = 409;
        err.task = serverTask;
        throw err;
      },
    },
  });
  const conflicts = [];
  const runner = makeRunner({ store, api });
  // подключи onConflict через createSyncRunner (не через onError)
  const runner2 = createSyncRunner({
    api, store,
    isOnline: () => true,
    now: () => 1_000_000,
    setTimeoutFn: () => 0,
    setIntervalFn: () => 0,
    clearIntervalFn: () => {},
    clearTimeoutFn: () => {},
    onConflict: async (conflict) => {
      conflicts.push(conflict);
      return 'accept-server';
    },
  });
  await runner2.process();
  assert.equal(conflicts.length, 1, 'конфликт показан один раз');
  assert.equal(conflicts[0].op, 'status');
  assert.equal(conflicts[0].taskId, 't-conflict');
  assert.equal(conflicts[0].serverUpdatedAt, '2026-12-18T20:00:00Z');
  const cached = (await store.readAll('tasks')).find((t) => t.id === 't-conflict');
  assert.equal(cached.status, 'in_progress', 'кэш перезаписан ответом сервера (accept-server)');
  assert.equal(cached._pending, false);
  assert.deepEqual(await store.outboxList(), [], 'операция не повторяется');
  // конфликт записался в meta и был очищен решением пользователя
  assert.deepEqual(await store.metaGet('conflicts'), {}, 'конфликт очищен после accept-server');
  void runner; // unused
});

test('раннер: 409 — конфликт остаётся в meta при cancel', async () => {
  const store = makeMemoryStore();
  const outbox = createOutbox({ store });
  const task = { id: 't-cancel', title: 'Локальная', status: 'todo', updatedAt: '2026-12-18T10:00:00Z' };
  await store.put('tasks', task);
  await outbox.enqueueStatus(task, 'done');
  const serverTask = { id: 't-cancel', title: 'С сервера', status: 'in_progress', updatedAt: '2026-12-18T20:00:00Z' };
  const api = makeApi({
    PATCH: {
      [`/tasks/t-cancel/status`]: async () => {
        const err = new Error('Base updated_at не совпадает');
        err.status = 409;
        err.task = serverTask;
        throw err;
      },
    },
  });
  const runner = createSyncRunner({
    api, store,
    isOnline: () => true,
    now: () => 1_000_000,
    setTimeoutFn: () => 0,
    setIntervalFn: () => 0,
    clearIntervalFn: () => {},
    clearTimeoutFn: () => {},
    onConflict: async () => 'cancel',
  });
  await runner.process();
  const conflicts = await store.metaGet('conflicts');
  assert.ok(conflicts && Object.keys(conflicts).length === 1, 'конфликт записан в meta (TЗ §5.5)');
  const stored = Object.values(conflicts)[0];
  assert.equal(stored.taskId, 't-cancel');
  assert.equal(stored.serverTask.id, 't-cancel');
  assert.deepEqual(await store.outboxList(), [], 'операция не повторяется');
});

test('раннер: 409 keep-mine — операция ставится заново с новой базой', async () => {
  const store = makeMemoryStore();
  const outbox = createOutbox({ store });
  const task = { id: 't-keep', title: 'Локальная', status: 'todo', updatedAt: '2026-12-18T10:00:00Z' };
  await store.put('tasks', task);
  await outbox.enqueueStatus(task, 'done');
  const api = makeApi({
    PATCH: {
      [`/tasks/t-keep/status`]: async () => {
        const err = new Error('409 conflict');
        err.status = 409;
        err.task = { id: 't-keep', title: 'С сервера', status: 'in_progress', updatedAt: '2026-12-18T20:00:00Z' };
        throw err;
      },
    },
  });
  const runner = createSyncRunner({
    api, store,
    isOnline: () => true,
    now: () => 1_000_000,
    setTimeoutFn: () => 0,
    setIntervalFn: () => 0,
    clearIntervalFn: () => {},
    clearTimeoutFn: () => {},
    onConflict: async () => 'keep-mine',
  });
  await runner.process();
  const ops = await store.outboxList();
  assert.equal(ops.length, 1, 'операция перепоставлена');
  assert.equal(ops[0].op, 'status');
  assert.equal(ops[0].taskId, 't-keep');
  assert.equal(ops[0].baseUpdatedAt, '2026-12-18T20:00:00Z', 'базовая дата — серверная');
  const cached = (await store.readAll('tasks')).find((t) => t.id === 't-keep');
  assert.equal(cached._pending, true, 'локальная задача сохранена с _pending');
});

test('раннер: 404 — операция и задача сдаются', async () => {
  const store = makeMemoryStore();
  const outbox = createOutbox({ store });
  const task = { id: 't-404', title: 'Удаляемая', status: 'todo', updatedAt: '2026-12-18T10:00:00Z' };
  await store.put('tasks', task);
  await outbox.enqueueDelete(task);
  const api = makeApi({
    DELETE: {
      [`/tasks/t-404`]: async () => {
        const err = new Error('Task not found');
        err.status = 404;
        throw err;
      },
    },
  });
  const errors = [];
  const runner = createSyncRunner({
    api, store, isOnline: () => true, now: () => 1_000_000,
    setTimeoutFn: () => 0, setIntervalFn: () => 0, clearIntervalFn: () => {}, clearTimeoutFn: () => {},
    onError: (event) => errors.push(event),
  });
  await runner.process();
  assert.equal((await store.readAll('tasks')).find((t) => t.id === 't-404'), undefined, 'задача удалена');
  assert.deepEqual(await store.outboxList(), [], 'операция удалена');
  assert.equal(errors.length, 1);
  assert.equal(errors[0].kind, 'not_found');
});

test('раннер: 422 — операция удаляется, ошибка показывается, задача остаётся с _error', async () => {
  const store = makeMemoryStore();
  const outbox = createOutbox({ store });
  const task = { id: 't-422', title: 'Дефектная', status: 'todo', updatedAt: '2026-12-18T10:00:00Z' };
  await store.put('tasks', task);
  await outbox.enqueueUpdate(task, { title: 'Дубликат' });
  const api = makeApi({
    PATCH: {
      [`/tasks/t-422`]: async () => {
        const err = new Error('Недопустимые поля');
        err.status = 422;
        err.userMessage = 'Название уже существует.';
        throw err;
      },
    },
  });
  const errors = [];
  const runner = createSyncRunner({
    api, store, isOnline: () => true, now: () => 1_000_000,
    setTimeoutFn: () => 0, setIntervalFn: () => 0, clearIntervalFn: () => {}, clearTimeoutFn: () => {},
    onError: (event) => errors.push(event),
  });
  await runner.process();
  const ops = await store.outboxList();
  assert.equal(ops.length, 0, 'операция удалена');
  assert.equal(errors.length, 1);
  assert.equal(errors[0].kind, 'validation');
  assert.equal(errors[0].message, 'Название уже существует.');
  const cached = (await store.readAll('tasks')).find((t) => t.id === 't-422');
  assert.ok(cached, 'задача осталась в кэше');
  assert.equal(cached._error, 'Название уже существует.');
  assert.equal(cached._pending, false);
});

test('раннер: сетевая ошибка — операция остаётся в очереди и бейдж горит', async () => {
  const store = makeMemoryStore();
  const outbox = createOutbox({ store });
  await outbox.enqueueCreate({ id: 't-net', payload: { title: 'Нет сети' } });
  const api = makeApi({
    POST: {
      '/tasks': async () => {
        const err = new Error('Failed to fetch');
        err.status = 0;
        throw err;
      },
    },
  });
  const badges = [];
  const runner = createSyncRunner({
    api, store, isOnline: () => false, now: () => 1_000_000,
    setTimeoutFn: () => 0, setIntervalFn: () => 0, clearIntervalFn: () => {}, clearTimeoutFn: () => {},
    onBadge: (state) => badges.push(state),
  });
  await runner.process();
  const ops = await store.outboxList();
  assert.equal(ops.length, 1, 'операция осталась в очереди');
  const last = badges.at(-1);
  assert.ok(last, 'бейдж emitted');
  assert.equal(last.online, false);
  assert.equal(last.kind, 'offline');
  assert.equal(last.pendingCount, 1);
  assert.equal(last.text, 'Офлайн · 1');
});

test('badgeState: online + pending → syncing; online + empty → synced; offline → offline', () => {
  assert.deepEqual(badgeState({ online: true, pendingCount: 2 }), { kind: 'syncing', text: 'Синхронизация…' });
  assert.deepEqual(badgeState({ online: true, pendingCount: 0 }), { kind: 'synced', text: 'Всё сохранено' });
  assert.deepEqual(badgeState({ online: false, pendingCount: 3 }), { kind: 'offline', text: 'Офлайн · 3' });
  assert.deepEqual(badgeState({ online: false, pendingCount: 0 }), { kind: 'offline', text: 'Офлайн' });
});

test('раннер: 2xx — удаляет операцию и обновляет задачу ответом сервера', async () => {
  const store = makeMemoryStore();
  const outbox = createOutbox({ store });
  const task = { id: 't-2xx', title: 'Исходная', status: 'todo', updatedAt: '2026-12-18T10:00:00Z' };
  await store.put('tasks', task);
  await outbox.enqueueUpdate(task, { title: 'Новое' });
  const api = makeApi({
    PATCH: {
      [`/tasks/t-2xx`]: async (url, body) => ({ ...body, id: 't-2xx', status: 'todo', updatedAt: '2026-12-18T12:00:00Z' }),
    },
  });
  const synced = [];
  const runner = createSyncRunner({
    api, store, isOnline: () => true, now: () => 1_000_000,
    setTimeoutFn: () => 0, setIntervalFn: () => 0, clearIntervalFn: () => {}, clearTimeoutFn: () => {},
    onTaskSynced: (event) => synced.push(event),
  });
  await runner.process();
  const cached = (await store.readAll('tasks')).find((t) => t.id === 't-2xx');
  assert.equal(cached.title, 'Новое', 'задача обновлена ответом сервера');
  assert.equal(cached._pending, false);
  assert.equal(cached.updatedAt, '2026-12-18T12:00:00Z');
  assert.deepEqual(await store.outboxList(), []);
  assert.equal(synced.length, 1);
  assert.equal(synced[0].kind, 'synced');
});
