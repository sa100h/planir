// web/test/recurrence-and-subtasks.test.js — юнит-тесты 0.8.0-4 (ТЗ §3.2–3.4).
//
// Покрывают: (1) подпись правила повтора `recurrenceLabel`; (2) черновик
// редактирования `draftFromTask`/`checkEditDraft` с recurrenceRule и
// recurrenceMode, payload со startHasTime; (3) офлайн-операции подзадач
// (outbox subtask_add/patch/delete + dispatch); (4) схема IndexedDB:
// DB_VERSION = 2 и store `subtasks` в onupgradeneeded (фейковый IDB).
// In-memory store и мок API — реальные запросы не выполняются.

import assert from 'node:assert/strict';
import test from 'node:test';

import { recurrenceLabel } from '../src/components/task-item.js';
import { draftFromTask, checkEditDraft } from '../src/components/task-edit.js';
import { createSubtaskOutbox, subtaskClientId } from '../src/offline/outbox.js';
import { dispatchOperation } from '../src/offline/dispatch-op.js';
import { DB_VERSION, DB_NAME, STORE_NAMES, createOfflineStore } from '../src/offline/store.js';

// ── 1. recurrenceLabel ─────────────────────────────────────────────────────

test('recurrenceLabel: известные правила получают человеческую подпись', () => {
  assert.equal(recurrenceLabel('daily'), 'каждый день');
  assert.equal(recurrenceLabel('weekdays'), 'по будням');
  assert.equal(recurrenceLabel('weekly'), 'каждую неделю');
  assert.equal(recurrenceLabel('monthly'), 'каждый месяц');
  assert.equal(recurrenceLabel('yearly'), 'каждый год');
});

test('recurrenceLabel: недельные дни собираются через слэш', () => {
  assert.equal(recurrenceLabel('weekly:MO,WE,FR'), 'по пн/ср/пт');
  assert.equal(recurrenceLabel('weekly:SA'), 'по сб');
  // неизвестный день остаётся как есть (не в словаре — без изменений)
  assert.equal(recurrenceLabel('weekly:MO,XX'), 'по пн/XX');
  // все дни неизвестны — остаются как есть (не пустой список)
  assert.equal(recurrenceLabel('weekly:XX'), 'по XX');
});

test('recurrenceLabel: месячные правила', () => {
  assert.equal(recurrenceLabel('monthly:1'), 'каждое 1 число');
  assert.equal(recurrenceLabel('monthly:last'), 'в последний день');
  // валидное число проходит (даже если 32 — сервер отфильтрует)
  assert.equal(recurrenceLabel('monthly:32'), 'каждое 32 число');
});

test('recurrenceLabel: every:N:days/weeks', () => {
  assert.equal(recurrenceLabel('every:2:days'), 'каждые 2 дн.');
  assert.equal(recurrenceLabel('every:3:weeks'), 'каждые 3 нед.');
  // невалидное N — общий текст
  assert.equal(recurrenceLabel('every:0:days'), 'каждые 0 дн.');
});

test('recurrenceLabel: пустое и неизвестное правило', () => {
  assert.equal(recurrenceLabel(''), '');
  assert.equal(recurrenceLabel(null), '');
  assert.equal(recurrenceLabel(undefined), '');
  assert.equal(recurrenceLabel('weird'), 'повтор');
});

// ── 2. draftFromTask / checkEditDraft ──────────────────────────────────────

test('draftFromTask: recurrenceRule и recurrenceMode доходят до черновика', () => {
  const task = {
    id: 't1',
    title: 'Задача',
    recurrenceRule: 'weekly:MO,WE',
    recurrenceMode: 'on_complete',
    startAt: '2027-01-05T09:00:00.000Z',
    startHasTime: true,
    dueAt: '2027-01-05',
    dueHasTime: false,
  };
  const draft = draftFromTask(task);
  assert.equal(draft.recurrenceRule, 'weekly:MO,WE');
  assert.equal(draft.recurrenceMode, 'on_complete');
  // отсутствие поля — дефолт on_due
  const draft2 = draftFromTask({ title: 'Без повтора' });
  assert.equal(draft2.recurrenceRule, '');
  assert.equal(draft2.recurrenceMode, 'on_due');
  assert.equal(draft2.startDate, '');
  assert.equal(draft2.startTime, '');
  // startHasTime с временем — время в черновике
  const draft3 = draftFromTask(task);
  assert.equal(draft3.startDate, '2027-01-05');
  assert.ok(draft3.startTime.length > 0, 'startTime заполнен, когда startHasTime');
  // без времени — пустая startTime
  const draft4 = draftFromTask({ ...task, startHasTime: false });
  assert.equal(draft4.startTime, '');
});

test('checkEditDraft: payload несёт recurrenceRule/recurrenceMode', () => {
  const draft = {
    title: 'Задача',
    description: '',
    tags: [],
    startDate: '2027-01-05',
    startTime: '09:00',
    dueDate: '',
    dueTime: '',
    noTime: false,
    recurrenceRule: 'weekly:MO,WE',
    recurrenceMode: 'on_complete',
  };
  const { valid, payload } = checkEditDraft(draft, new Date('2027-01-02T00:00:00Z'));
  assert.ok(valid);
  assert.equal(payload.recurrenceRule, 'weekly:MO,WE');
  assert.equal(payload.recurrenceMode, 'on_complete');
  // startHasTime выводится из startTime: есть время — true
  assert.equal(payload.startHasTime, true);
  assert.equal(payload.startAt, new Date(2027, 0, 5, 9, 0, 0, 0).toISOString());
  // пустая startTime — startHasTime false
  const noTime = checkEditDraft(
    { ...draft, startTime: '' },
    new Date('2027-01-02T00:00:00Z'),
  );
  assert.ok(noTime.valid);
  assert.equal(noTime.payload.startHasTime, false);
  // неизвестный режим сводится к on_due
  const weird = checkEditDraft(
    { ...draft, recurrenceMode: 'weird' },
    new Date('2027-01-02T00:00:00Z'),
  );
  assert.equal(weird.payload.recurrenceMode, 'on_due');
});

test('checkEditDraft: пустое правило — recurrenceRule null, без recurrenceMode', () => {
  const draft = {
    title: 'Задача',
    description: '',
    tags: [],
    startDate: '',
    startTime: '',
    dueDate: '2027-02-01',
    dueTime: '',
    noTime: false,
    recurrenceRule: '',
    recurrenceMode: 'on_complete',
  };
  const { valid, payload } = checkEditDraft(draft, new Date('2027-01-02T00:00:00Z'));
  assert.ok(valid);
  assert.equal(payload.recurrenceRule, null);
  // без правила режим не уходит
  assert.equal('recurrenceMode' in payload, false);
});

// ── 3. offline subtask operations ──────────────────────────────────────────

function makeMemoryStore() {
  const data = new Map(); // storeName -> Map(key -> record)
  const ensure = (name) => {
    if (!data.has(name)) data.set(name, new Map());
    return data.get(name);
  };
  return {
    open: () => Promise.resolve({}),
    isReady: () => true,
    close: () => {},
    readAll: (name) => Promise.resolve([...ensure(name).values()]),
    put: (name, value) => {
      const rec = { ...value };
      const key = name === 'outbox' ? (rec.seq ?? ensure('outbox').size + 1) : rec.id;
      if (key === undefined) throw new Error('put: no key');
      rec.seq = name === 'outbox' ? key : rec.seq;
      ensure(name).set(key, rec);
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
      ensure(name).delete(key);
      return Promise.resolve();
    },
    enqueue: (op) => {
      const store = ensure('outbox');
      const seq = store.size + 1;
      const rec = { seq, ...(op ?? {}) };
      store.set(seq, rec);
      return Promise.resolve(seq);
    },
    outboxList: () => Promise.resolve([...ensure('outbox').values()].sort((a, b) => a.seq - b.seq)),
    outboxRemove: (seq) => {
      ensure('outbox').delete(seq);
      return Promise.resolve();
    },
    taskCounts: () => ({ tasks: ensure('tasks').size }),
  };
}

test('subtaskClientId: уникальные клиентские id', () => {
  const a = subtaskClientId();
  const b = subtaskClientId();
  assert.ok(a && b);
  assert.notEqual(a, b);
});

test('createSubtaskOutbox.addSubtask: шаг в кэше и op в outbox', async () => {
  const store = makeMemoryStore();
  const events = [];
  const outbox = createSubtaskOutbox({ store, onChange: (e) => events.push(e) });
  const local = await outbox.addSubtask('t1', 'Шаг один', { id: 'st-1', position: 0 });
  assert.equal(local.id, 'st-1');
  assert.equal(local.taskId, 't1');
  assert.equal(local.title, 'Шаг один');
  assert.equal(local.isDone, false);
  assert.equal(local._pending, true);
  assert.equal(local.clientId, 'st-1');
  const cached = await store.readAll('subtasks');
  assert.equal(cached.length, 1);
  assert.equal(cached[0].id, 'st-1');
  const ops = await store.outboxList();
  assert.equal(ops.length, 1);
  assert.equal(ops[0].op, 'subtask_add');
  assert.equal(ops[0].taskId, 't1');
  assert.equal(ops[0].payload.id, 'st-1');
  assert.equal(ops[0].payload.title, 'Шаг один');
  assert.equal(events.length, 1);
  assert.equal(events[0].kind, 'subtask_add');
});

test('createSubtaskOutbox.addSubtask: пустой заголовок — ошибка', async () => {
  const store = makeMemoryStore();
  const outbox = createSubtaskOutbox({ store });
  await assert.rejects(() => outbox.addSubtask('t1', '   '));
  await assert.rejects(() => outbox.addSubtask(null, 'шаг'));
});

test('createSubtaskOutbox.patchSubtask: правка шага в outbox', async () => {
  const store = makeMemoryStore();
  const outbox = createSubtaskOutbox({ store });
  await outbox.addSubtask('t1', 'Шаг', { id: 'st-1' });
  const sub = (await store.readAll('subtasks'))[0];
  await outbox.patchSubtask(sub, { isDone: true });
  const cached = (await store.readAll('subtasks'))[0];
  assert.equal(cached.isDone, true);
  assert.equal(cached._pending, true);
  const ops = await store.outboxList();
  assert.equal(ops.length, 2);
  assert.equal(ops[1].op, 'subtask_patch');
  assert.equal(ops[1].payload.id, 'st-1');
  assert.equal(ops[1].payload.isDone, true);
});

test('createSubtaskOutbox.deleteSubtask: постоянный шаг — op в outbox', async () => {
  const store = makeMemoryStore();
  const outbox = createSubtaskOutbox({ store });
  await outbox.addSubtask('t1', 'Шаг', { id: 'st-1' });
  const sub = (await store.readAll('subtasks'))[0];
  await outbox.deleteSubtask(sub);
  assert.equal((await store.readAll('subtasks')).length, 0);
  const ops = await store.outboxList();
  assert.equal(ops.length, 2);
  assert.equal(ops[1].op, 'subtask_delete');
  assert.equal(ops[1].payload.id, 'st-1');
});

test('createSubtaskOutbox.deleteSubtask: временный шаг (tmp-) — без op', async () => {
  const store = makeMemoryStore();
  const outbox = createSubtaskOutbox({ store });
  await store.put('subtasks', { id: 'tmp-1', taskId: 't1', title: 'Шаг', clientId: 'tmp-1' });
  const sub = (await store.readAll('subtasks'))[0];
  await outbox.deleteSubtask(sub);
  assert.equal((await store.readAll('subtasks')).length, 0);
  // на сервере шага нет — operation ставить нечего
  assert.equal((await store.outboxList()).length, 0);
});

// ── 4. dispatchOperation: subtask-операции ─────────────────────────────────

function makeDispatchDeps(store, api, extra = {}) {
  return {
    api,
    store,
    loadTask: () => Promise.resolve(null),
    backoffAttempts: new Map(),
    lastAttemptAt: new Map(),
    now: () => 0,
    scheduleRetry: () => undefined,
    ...extra,
  };
}

test('dispatchOperation: subtask_add отправляет POST и чистит outbox', async () => {
  const store = makeMemoryStore();
  const calls = [];
  const api = {
    post: (path, body) => {
      calls.push({ path, body });
      return Promise.resolve({ id: 'srv-9', taskId: 't1', title: body.title, isDone: false, position: 0 });
    },
    patch: () => Promise.reject(new Error('unexpected')),
    del: () => Promise.reject(new Error('unexpected')),
  };
  const outbox = createSubtaskOutbox({ store });
  await outbox.addSubtask('t1', 'Шаг', { id: 'st-1' });
  const op = (await store.outboxList())[0];
  const result = await dispatchOperation(op, makeDispatchDeps(store, api));
  assert.equal(result, true);
  assert.equal(calls.length, 1);
  assert.equal(calls[0].path, '/tasks/t1/subtasks');
  assert.equal(calls[0].body.id, 'st-1');
  assert.equal(calls[0].body.title, 'Шаг');
  // outbox очищен
  assert.equal((await store.outboxList()).length, 0);
  // кэш: клиентский st-1 заменён серверным srv-9
  const cached = await store.readAll('subtasks');
  assert.equal(cached.length, 1);
  assert.equal(cached[0].id, 'srv-9');
});

test('dispatchOperation: subtask_patch отправляет PATCH', async () => {
  const store = makeMemoryStore();
  const calls = [];
  const api = {
    patch: (path, body) => {
      calls.push({ path, body });
      return Promise.resolve({ id: 'st-1', taskId: 't1', title: 'Шаг', isDone: true, position: 0 });
    },
    post: () => Promise.reject(new Error('unexpected')),
    del: () => Promise.reject(new Error('unexpected')),
  };
  const outbox = createSubtaskOutbox({ store });
  await outbox.addSubtask('t1', 'Шаг', { id: 'st-1' });
  await outbox.patchSubtask({ id: 'st-1', taskId: 't1', title: 'Шаг', clientId: 'st-1' }, { isDone: true });
  const ops = await store.outboxList();
  const result = await dispatchOperation(ops[1], makeDispatchDeps(store, api));
  assert.equal(result, true);
  assert.equal(calls.length, 1);
  assert.equal(calls[0].path, '/tasks/t1/subtasks/st-1');
  assert.equal(calls[0].body.isDone, true);
  assert.equal((await store.outboxList()).length, 1); // остался первый op (не отправлен)
});

test('dispatchOperation: subtask_delete отправляет DELETE и чистит кэш', async () => {
  const store = makeMemoryStore();
  const calls = [];
  const api = {
    del: (path) => {
      calls.push(path);
      return Promise.resolve({});
    },
    post: () => Promise.reject(new Error('unexpected')),
    patch: () => Promise.reject(new Error('unexpected')),
  };
  const outbox = createSubtaskOutbox({ store });
  await outbox.addSubtask('t1', 'Шаг', { id: 'st-1' });
  await outbox.deleteSubtask({ id: 'st-1', taskId: 't1', title: 'Шаг', clientId: 'st-1' });
  const ops = await store.outboxList();
  const result = await dispatchOperation(ops[1], makeDispatchDeps(store, api));
  assert.equal(result, true);
  assert.equal(calls.length, 1);
  assert.equal(calls[0], '/tasks/t1/subtasks/st-1');
  assert.equal((await store.readAll('subtasks')).length, 0);
});

test('dispatchOperation: subtask_add при 404 — чистит кэш шага и outbox', async () => {
  const store = makeMemoryStore();
  const errors = [];
  const api = {
    post: () => Promise.reject(Object.assign(new Error('not found'), { status: 404 })),
    patch: () => Promise.reject(new Error('unexpected')),
    del: () => Promise.reject(new Error('unexpected')),
  };
  const outbox = createSubtaskOutbox({ store });
  await outbox.addSubtask('t1', 'Шаг', { id: 'st-1' });
  const op = (await store.outboxList())[0];
  const result = await dispatchOperation(
    op,
    makeDispatchDeps(store, api, { onError: (e) => errors.push(e) }),
  );
  assert.equal(result, true); // 404 — treated as permanent, dropped
  assert.equal((await store.outboxList()).length, 0);
  assert.equal(errors.length, 1);
  assert.equal(errors[0].kind, 'not_found');
  assert.equal(errors[0].op, 'subtask_add');
});

// ── 5. схема IndexedDB: DB_VERSION = 2, store `subtasks` ───────────────────

test('схема БД: DB_VERSION 2, store subtasks в списке и в onupgradeneeded', async () => {
  assert.equal(DB_VERSION, 2);
  assert.equal(DB_NAME, 'planir-pwa');
  assert.ok(STORE_NAMES.includes('subtasks'), 'store subtasks в списке STORE_NAMES');

  // Фейковый IDB: переносим onupgradeneeded и проверяем создание store.
  const created = [];
  const fakeDb = {
    objectStoreNames: {
      contains: (name) => created.some((c) => c.name === name),
    },
    createObjectStore: (name, options) => {
      const store = {
        name,
        options,
        indexes: [],
        createIndex: (indexName, keyPath, opts) => {
          store.indexes.push({ indexName, keyPath, opts });
        },
      };
      created.push(store);
      return store;
    },
  };
  const fakeReq = {
    result: null,
    onerror: null,
    onblocked: null,
    onsuccess: null,
    onupgradeneeded: null,
  };
  globalThis.indexedDB = {
    open: (name, version) => {
      fakeReq.result = fakeDb;
      // эмулируем последовательность IDB: upgradeneeded → success
      setTimeout(() => {
        if (fakeReq.onupgradeneeded) {
          fakeReq.onupgradeneeded({ oldVersion: 1, target: fakeReq });
        }
        if (fakeReq.onsuccess) {
          fakeReq.onsuccess({ target: fakeReq });
        }
      }, 0);
      return fakeReq;
    },
  };
  try {
    const store = createOfflineStore({ name: 'fake-db', version: DB_VERSION });
    await store.open();
    await new Promise((r) => setTimeout(r, 10));
    const subtasksStore = created.find((c) => c.name === 'subtasks');
    assert.ok(subtasksStore, 'store subtasks создан в onupgradeneeded');
    assert.equal(subtasksStore.options.keyPath, 'id');
    assert.equal(subtasksStore.indexes.length, 1);
    assert.equal(subtasksStore.indexes[0].indexName, 'taskId');
    assert.equal(subtasksStore.indexes[0].keyPath, 'taskId');
  } finally {
    delete globalThis.indexedDB;
  }
});

// ── 6. subtaskCache (store.js) ─────────────────────────────────────────────

test('subtaskCache: putSubtasks/getSubtasks/deleteSubtasks', async () => {
  const store = makeMemoryStore();
  const cache = {
    isReady: () => store.isReady(),
    putSubtasks: (taskId, list) =>
      store.putAll('subtasks', list.map((s) => ({ ...s, taskId }))),
    getSubtasks: (taskId) =>
      store.readAll('subtasks').then((all) =>
        all.filter((s) => String(s.taskId) === String(taskId)),
      ),
    deleteSubtasks: (taskId) =>
      store.readAll('subtasks').then((all) =>
        Promise.all(
          all
            .filter((s) => String(s.taskId) === String(taskId))
            .map((s) => store.delete('subtasks', s.id)),
        ),
      ),
  };
  await cache.putSubtasks('t1', [
    { id: 's1', title: 'Шаг 1', isDone: false },
    { id: 's2', title: 'Шаг 2', isDone: true },
  ]);
  const list = await cache.getSubtasks('t1');
  assert.equal(list.length, 2);
  assert.equal(list[0].taskId, 't1');
  // другой taskId — пустой список
  const other = await cache.getSubtasks('t2');
  assert.equal(other.length, 0);
  await cache.deleteSubtasks('t1');
  assert.equal((await cache.getSubtasks('t1')).length, 0);
});