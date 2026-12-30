// web/test/offline.test.js — офлайн-хранилище + read-through слой данных (0.6.0-3).
//
// Проверяем: merge кэша (с _pending), read-through при offline, и
// деградацию без IndexedDB. DOM не нужен.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import { createOfflineStore, mergeTasks, DB_NAME, DB_VERSION, STORE_NAMES } from '../src/offline/store.js';
import { createDataLayer } from '../src/offline/data.js';

/** In-memory заменитель хранилища IndexedDB для тестов слоя данных. */
function makeMemoryStore(seed = {}) {
  const data = new Map();
  for (const name of STORE_NAMES) {
    data.set(name, Array.isArray(seed[name]) ? [...seed[name]] : []);
  }
  const index = (name) => data.get(name);
  const putAll = (name, values) => {
    const byId = new Map(index(name).map((x) => [x?.id ?? null, x]));
    for (const v of values ?? []) {
      if (v) byId.set(v.id ?? null, v);
    }
    data.set(name, [...byId.values()]);
    return values?.length ?? 0;
  };
  return {
    isReady: () => true,
    readAll: async (name) => (Array.isArray(index(name)) ? [...index(name)] : []),
    put: async (name, value) => {
      const byId = new Map(index(name).map((x) => [x?.id ?? null, x]));
      byId.set(value?.id ?? 'me', value);
      data.set(name, [...byId.values()]);
      return value;
    },
    putAll: async (name, values) => putAll(name, values),
    delete: async (name, key) => {
      data.set(name, index(name).filter((x) => x?.id !== key));
    },
    enqueue: async (op) => {
      const seq = (index('outbox') ?? []).length + 1;
      data.set('outbox', [...(index('outbox') ?? []), { seq, ...(op ?? {}) }]);
      return seq;
    },
    outboxList: async () => [...(index('outbox') ?? [])],
    outboxRemove: async (seq) => {
      data.set('outbox', (index('outbox') ?? []).filter((x) => x.seq !== seq));
    },
    metaGet: async (key) => (index('meta') ?? []).find((x) => x.key === key)?.value,
    metaSet: async (key, value) => {
      const rows = index('meta').filter((x) => x.key !== key);
      data.set('meta', [...rows, { key, value }]);
    },
    close: () => {},
  };
}

test('mergeTasks: сеть выигрывает за не-pending задачи, _pending локальные не затираются', () => {
  const local = { id: 'a', title: 'локальная', _pending: true, status: 'todo' };
  const fresh = [
    { id: 'a', title: 'с сервера', status: 'done' },
    { id: 'b', title: 'новая', status: 'todo' },
  ];
  const merged = mergeTasks([local], fresh);
  assert.equal(merged.length, 2);
  const a = merged.find((t) => t.id === 'a');
  const b = merged.find((t) => t.id === 'b');
  assert.equal(a.title, 'локальная', 'локальная _pending задача не затирается сетью');
  assert.equal(a._pending, true);
  assert.equal(b.title, 'новая');
  assert.equal(b._pending, false, 'свежая задача из сети — без _pending');
});

test('mergeTasks: пустой ввод и мусор не роняют', () => {
  assert.deepEqual(mergeTasks(null, undefined), []);
  assert.deepEqual(mergeTasks([null, { noId: true }, { id: 'x', title: 'ok' }], []), [{ id: 'x', title: 'ok' }]);
});

test('mergeTasks: дубликаты между кэшем и сетью схлопываются по id', () => {
  const local = [
    { id: 'a', title: 'старое', status: 'todo' },
    { id: 'b', title: 'старый b', status: 'todo' },
  ];
  const fresh = [{ id: 'a', title: 'новое', status: 'done' }];
  const merged = mergeTasks(local, fresh);
  assert.deepEqual(merged.map((t) => t.id).sort(), ['a', 'b']);
  assert.equal(merged.find((t) => t.id === 'a').title, 'новое');
  assert.equal(merged.find((t) => t.id === 'b').title, 'старый b');
});

test('createOfflineStore: без IndexedDB деградирует без падения', async () => {
  const original = globalThis.indexedDB;
  delete globalThis.indexedDB;
  try {
    const store = createOfflineStore();
    assert.equal(store.isReady(), false);
    assert.deepEqual(await store.readAll('tasks'), []);
    assert.equal(await store.enqueue({ op: 'x' }), -1);
    assert.deepEqual(await store.outboxList(), []);
    assert.equal(await store.metaGet('k'), undefined);
    assert.equal(await store.put('tasks', { id: 'x' }), null, 'put резолвится без падения');
    assert.equal(await store.putAll('tasks', [{ id: 'a' }]), 0);
    await store.close();
  } finally {
    if (original !== undefined) globalThis.indexedDB = original;
  }
});

test('createDataLayer: успешная загрузка задач — кэш обновляется, offline:false', async () => {
  const store = makeMemoryStore();
  const api = {
    get: async (path, { query } = {}) => {
      assert.equal(path, '/tasks');
      assert.ok(query && typeof query === 'object');
      return { tasks: [{ id: 't1', title: 'задача' }], hasMore: false, cursor: null };
    },
  };
  const layer = createDataLayer({ api, store });
  const result = await layer.loadTasks({ query: { filter: 'all', limit: 50 }, reset: true });
  assert.equal(result.offline, false);
  assert.deepEqual(result.tasks.map((t) => t.id), ['t1']);
  const cached = await store.readAll('tasks');
  assert.deepEqual(cached.map((t) => t.id), ['t1']);
});

test('createDataLayer: кэш отдаётся синхронно до сети (onCache) — только при пустом списке', async () => {
  // 0.7.17: onCache подставляется ТОЛЬКО когда показывать ещё нечего
  // (холодный старт / пустой список). При непустом state.tasks кэш не
  // подменяет показанный список до ответа сети — иначе «призрачные»
  // задачи мелькают и пропадают.
  const store = makeMemoryStore({ tasks: [{ id: 'c1', title: 'кэш', status: 'todo' }] });
  const signals = [];
  const api = {
    get: async () => {
      await new Promise((r) => setTimeout(r, 5));
      return { tasks: [{ id: 't1', title: 'сеть' }], hasMore: false, cursor: null };
    },
  };
  const layer = createDataLayer({ api, store });

  // Случай 1: state.tasks пуст → кэш подставляется (холодный старт).
  let state = { tasks: [] };
  const result1 = await layer.loadTasks({
    query: { filter: 'all', limit: 50 },
    reset: true,
    onCache: (snap) => {
      if (state.tasks.length === 0) {
        state.tasks = snap.tasks;
        signals.push(snap.tasks.map((t) => t.id));
      }
    },
  });
  assert.deepEqual(signals, [['c1']], 'при пустом списке кэш отдан до ответа сети');

  // Случай 2: state.tasks непустой → кэш НЕ подменяет список.
  signals.length = 0;
  state = { tasks: [{ id: 'existing', title: 'уже показана' }] };
  const result2 = await layer.loadTasks({
    query: { filter: 'all', limit: 50 },
    reset: true,
    onCache: (snap) => {
      if (state.tasks.length === 0) {
        state.tasks = snap.tasks;
        signals.push(snap.tasks.map((t) => t.id));
      }
    },
  });
  assert.deepEqual(signals, [], 'при непустом списке кэш НЕ подменяет список');
  assert.deepEqual(result2.tasks.map((t) => t.id), ['t1'], 'сеть вернулась как обычно');
});

test('createDataLayer: read-through при offline — кэш + offline:true, _pending сохранён', async () => {
  const local = { id: 'local', title: 'локальная', _pending: true };
  const store = makeMemoryStore({ tasks: [local] });
  const api = {
    get: async () => { throw new Error('offline'); },
  };
  const layer = createDataLayer({ api, store });
  const result = await layer.loadTasks({ query: { filter: 'all', limit: 50 }, reset: true });
  assert.equal(result.offline, true);
  assert.deepEqual(result.tasks.map((t) => t.id), ['local']);
  assert.equal(result.tasks[0]._pending, true);
});

test('createDataLayer: при offline и пустом кэше — бросок (экран покажет ошибку)', async () => {
  const api = { get: async () => { throw new Error('offline'); } };
  const layer = createDataLayer({ api, store: makeMemoryStore() });
  await assert.rejects(layer.loadTasks({ query: { filter: 'all', limit: 50 }, reset: true }), /offline/);
});

test('createDataLayer: пагинация не возвращает снапшот кэша', async () => {
  const store = makeMemoryStore({ tasks: [{ id: 'c1', title: 'кэш' }] });
  const api = {
    get: async () => ({ tasks: [{ id: 'p2', title: 'стр.2' }], hasMore: false, cursor: null }),
  };
  const layer = createDataLayer({ api, store });
  const result = await layer.loadTasks({
    query: { filter: 'all', limit: 50, cursor: 'c1' },
    reset: false,
    onCache: () => { throw new Error('не должно быть вызвано'); },
  });
  assert.deepEqual(result.tasks.map((t) => t.id), ['p2']);
  assert.equal(result.offline, false);
});

test('createDataLayer: merge кэша после пагинации не сносит _pending и старые записи', async () => {
  const local = { id: 'local', title: 'локальная', _pending: true };
  const store = makeMemoryStore({ tasks: [local, { id: 'old', title: 'старая' }] });
  const api = {
    get: async () => ({ tasks: [{ id: 'fresh', title: 'свежая' }], hasMore: true, cursor: 'fresh' }),
  };
  const layer = createDataLayer({ api, store });
  const result = await layer.loadTasks({
    query: { filter: 'all', limit: 50, cursor: 'old' },
    reset: false,
  });
  assert.equal(result.offline, false);
  const cached = await store.readAll('tasks');
  const ids = cached.map((t) => t.id).sort();
  assert.deepEqual(ids, ['fresh', 'local', 'old']);
  assert.equal(cached.find((t) => t.id === 'local')._pending, true);
  assert.notEqual(cached.find((t) => t.id === 'local').title, 'fresh');
});

test('createDataLayer: кэш категорий возвращается при offline', async () => {
  const store = makeMemoryStore({ categories: [{ id: 'cat1', name: 'Дом' }] });
  const api = { get: async () => { throw new Error('offline'); } };
  const layer = createDataLayer({ api, store });
  const result = await layer.loadCategories();
  assert.equal(result.offline, true);
  assert.deepEqual(result.categories.map((c) => c.id), ['cat1']);
});

test('createDataLayer: успешная загрузка категорий обновляет кэш', async () => {
  const store = makeMemoryStore({ categories: [{ id: 'cat0', name: 'Старт' }] });
  const api = { get: async () => ({ categories: [{ id: 'cat1', name: 'Новая' }] }) };
  const layer = createDataLayer({ api, store });
  const result = await layer.loadCategories();
  assert.equal(result.offline, false);
  assert.deepEqual(result.categories.map((c) => c.id), ['cat1']);
  const cached = await store.readAll('categories');
  assert.deepEqual(cached.map((c) => c.id).sort(), ['cat0', 'cat1']);
});

test('createDataLayer: профиль кэшируется и отдаётся при offline', async () => {
  const store = makeMemoryStore({
    profile: [{ id: 'me', reminderOffsetMin: 0, notifyEnabled: true }],
  });
  const api = { getMe: async () => { throw new Error('offline'); } };
  const layer = createDataLayer({ api, store });
  const result = await layer.loadProfile();
  assert.equal(result.offline, true);
  assert.equal(result.profile.reminderOffsetMin, 0);
});

test('createDataLayer: профиль обновляется после успешной сети', async () => {
  const store = makeMemoryStore();
  const api = { getMe: async () => ({ id: 'me', reminderOffsetMin: 42, notifyEnabled: false }) };
  const layer = createDataLayer({ api, store });
  const result = await layer.loadProfile();
  assert.equal(result.offline, false);
  const rows = await store.readAll('profile');
  const me = rows.find((r) => r.id === 'me');
  assert.equal(me.reminderOffsetMin, 42);
  assert.equal(me.notifyEnabled, false);
});

test('createDataLayer: календари прокидываются через слой (без кэша — сетевые сущности)', async () => {
  const store = makeMemoryStore();
  const api = { listCalendars: async () => ({ calendars: [{ id: 'cal1', provider: 'caldav' }] }) };
  const layer = createDataLayer({ api, store });
  const result = await layer.loadCalendars();
  assert.deepEqual(result.calendars.map((c) => c.id), ['cal1']);
  assert.deepEqual(await store.readAll('tasks'), [], 'календари не пишутся в кэш');
});

test('createDataLayer: onWarning не роняет загрузку и не требует коллбэка', async () => {
  const store = makeMemoryStore({ tasks: [{ id: 't1' }] });
  const api = { get: async () => { throw new Error('boom'); } };
  const layer = createDataLayer({ api, store, onWarning: () => { throw new Error('bad hook'); } });
  const result = await layer.loadCategories();
  assert.equal(result.offline, true);
  assert.deepEqual(result.categories, []);
  assert.ok(result.error instanceof Error);
});

test('createDataLayer: metaGet/metaSet не роняют слой', async () => {
  const store = makeMemoryStore();
  const api = { get: async () => ({ tasks: [], hasMore: false, cursor: null }) };
  const layer = createDataLayer({ api, store });
  await store.metaSet('schema_version', String(DB_VERSION));
  assert.equal(await store.metaGet('schema_version'), String(DB_VERSION));
  await store.metaSet('last_sync_at', '2026-12-18T00:00:00.000Z');
  await layer.loadTasks({ query: {}, reset: true });
  assert.equal(await store.metaGet('last_sync_at'), '2026-12-18T00:00:00.000Z');
});

test('mergeTasks: нулевой/пустой и дубликаты в кэше сливаются (last wins)', () => {
  const merged = mergeTasks(
    [{ id: 'a', title: 'первое' }, { id: 'a', title: 'второе' }],
    [],
  );
  assert.deepEqual(merged.map((t) => t.id), ['a']);
  assert.equal(merged[0].title, 'второе');
});

// --- 0.7.17: replaceTasks, putTask, deleteTask ---

test('createDataLayer: replaceTasks заменяет кэш (reset-ответ сети)', async () => {
  const store = makeMemoryStore({
    tasks: [
      { id: 'ghost', title: 'призрак', status: 'todo' },
      { id: 'old', title: 'старая', status: 'todo' },
    ],
  });
  const api = {
    get: async () => ({
      tasks: [{ id: 'fresh1', title: 'свежая1' }, { id: 'fresh2', title: 'свежая2' }],
      hasMore: false,
      cursor: null,
    }),
  };
  const layer = createDataLayer({ api, store });
  // reset:true → replaceTasks (не merge).
  const result = await layer.loadTasks({ query: { filter: 'all', limit: 50 }, reset: true });
  assert.equal(result.offline, false);
  const cached = await store.readAll('tasks');
  assert.deepEqual(cached.map((t) => t.id).sort(), ['fresh1', 'fresh2']);
  // «Призрак» и «старая» удалены из кэша (их нет в ответе сети).
  assert.equal(cached.find((t) => t.id === 'ghost'), undefined);
  assert.equal(cached.find((t) => t.id === 'old'), undefined);
});

test('createDataLayer: reset:false (пагинация) — merge, не replace', async () => {
  const store = makeMemoryStore({ tasks: [{ id: 'keep', title: 'оставить' }] });
  const api = {
    get: async () => ({
      tasks: [{ id: 'new', title: 'новая' }],
      hasMore: true,
      cursor: 'new',
    }),
  };
  const layer = createDataLayer({ api, store });
  const result = await layer.loadTasks({ query: { filter: 'all', limit: 50, cursor: 'old' }, reset: false });
  assert.equal(result.offline, false);
  const cached = await store.readAll('tasks');
  // И «keep» осталась (merge), и «new» добавлена.
  assert.deepEqual(cached.map((t) => t.id).sort(), ['keep', 'new']);
});

test('createDataLayer: putTask записывает одну задачу в кэш', async () => {
  const store = makeMemoryStore();
  const api = { get: async () => ({ tasks: [], hasMore: false, cursor: null }) };
  const layer = createDataLayer({ api, store });
  await layer.putTask({ id: 't-new', title: 'создана', status: 'todo' });
  const cached = await store.readAll('tasks');
  assert.equal(cached.length, 1);
  assert.equal(cached[0].id, 't-new');
});

test('createDataLayer: deleteTask удаляет задачу из кэша', async () => {
  const store = makeMemoryStore({ tasks: [{ id: 't-del', title: 'удалить' }, { id: 't-keep', title: 'оставить' }] });
  const api = { get: async () => ({ tasks: [], hasMore: false, cursor: null }) };
  const layer = createDataLayer({ api, store });
  await layer.deleteTask('t-del');
  const cached = await store.readAll('tasks');
  assert.deepEqual(cached.map((t) => t.id), ['t-keep']);
});

test('createDataLayer: мутации (putTask/deleteTask) не бросают при отсутствии store', async () => {
  const api = { get: async () => ({ tasks: [], hasMore: false, cursor: null }) };
  const layer = createDataLayer({ api, store: null });
  // Все три метода должны работать без падения.
  await layer.putTask({ id: 'x' });
  await layer.deleteTask('x');
  await layer.replaceTasks([{ id: 'y' }]);
  // Проверить, что loadTasks тоже не падает (store:null → saveTasks no-op).
  const result = await layer.loadTasks({ query: {}, reset: true });
  assert.equal(result.offline, false);
});
