// web/src/offline/store.js — офлайн-хранилище IndexedDB (0.6.0-3, ТЗ §5.1).
//
// БД `planir-pwa` (версия 2):
//   - `tasks`     — keyPath `id`, задачи (включая локальные `_pending`);
//   - `subtasks`  — keyPath `id`, индекс `taskId` — подзадачи открытых карточек (0.8.0);
//   - `categories` — keyPath `id`, справочник категорий;
//   - `profile`   — keyPath `id`, один профиль `{ id: 'me', ... }`;
//   - `outbox`    — autoIncrement, keyPath `seq`, очередь неотправленных операций;
//   - `meta`      — keyPath `key`, метаданные (`schema_version`, `last_sync_at`).
//
// Деградация: IndexedDB может отсутствовать (private mode) или открываться с
// ошибкой — тогда все вызовы резолвятся "пустыми" значениями и `isReady()`
// возвращает false. Падений здесь быть не должно: кэш — best effort, не
// критичный путь.

export const DB_NAME = 'planir-pwa';
export const DB_VERSION = 2;
export const STORE_NAMES = ['tasks', 'subtasks', 'categories', 'profile', 'outbox', 'meta'];

/**
 * Создать офлайн-хранилище. Синхронный конструктор: открытие БД ленивое.
 *
 * @param {{ name?: string, version?: number, warn?: (msg: string) => void }} [options]
 */
export function createOfflineStore({ name = DB_NAME, version = DB_VERSION, warn = null } = {}) {
  let dbPromise = null;
  let resolvedDb = null;
  const disabled = {
    open: () => Promise.resolve(null),
    readAll: () => Promise.resolve([]),
    put: () => Promise.resolve(null),
    putAll: () => Promise.resolve(0),
    delete: () => Promise.resolve(),
    enqueue: () => Promise.resolve(-1),
    outboxList: () => Promise.resolve([]),
    outboxRemove: () => Promise.resolve(),
    metaGet: () => Promise.resolve(undefined),
    metaSet: () => Promise.resolve(),
    isReady: () => false,
    clear: () => Promise.resolve(),
    close: () => {},
  };

  function warnOnce(message) {
    if (typeof warn === 'function') {
      try {
        warn(message);
      } catch {
        /* клиентский хук не должен ронять хранилище */
      }
    }
  }

  function open() {
    if (typeof globalThis === 'undefined' || typeof globalThis.indexedDB === 'undefined' || !globalThis.indexedDB) {
      warnOnce('IndexedDB недоступен — офлайн-кэш выключен.');
      return Promise.resolve(null);
    }
    if (!dbPromise) {
      dbPromise = new Promise((resolve) => {
        let request;
        try {
          request = globalThis.indexedDB.open(name, version);
        } catch (error) {
          warnOnce(`IndexedDB открыть не удалось: ${error?.message ?? error}`);
          resolve(null);
          return;
        }
        request.onupgradeneeded = () => {
          const db = request.result;
          for (const storeName of STORE_NAMES) {
            if (db.objectStoreNames.contains(storeName)) {
              continue;
            }
            if (storeName === 'outbox') {
              db.createObjectStore(storeName, { keyPath: 'seq', autoIncrement: true });
            } else if (storeName === 'meta') {
              db.createObjectStore(storeName, { keyPath: 'key' });
            } else if (storeName === 'subtasks') {
              const store = db.createObjectStore(storeName, { keyPath: 'id' });
              store.createIndex('taskId', 'taskId', { unique: false });
            } else {
              db.createObjectStore(storeName, { keyPath: 'id' });
            }
          }
        };
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => {
          warnOnce(`IndexedDB открыть не удалось: ${request?.error?.message ?? request?.error ?? 'ошибка'}`);
          resolve(null);
        };
        request.onblocked = () => resolve(null);
      }).then((db) => {
        resolvedDb = db;
        return db;
      });
    }
    return dbPromise;
  }

  function tx(db, storeName, mode, work) {
    return new Promise((resolve, reject) => {
      let transaction;
      try {
        transaction = db.transaction(storeName, mode);
      } catch (error) {
        reject(error);
        return;
      }
      const store = transaction.objectStore(storeName);
      let request;
      try {
        request = work(store);
      } catch (error) {
        reject(error);
        return;
      }
      if (!request) {
        transaction.oncomplete = () => resolve(undefined);
        transaction.onerror = () => reject(transaction.error);
        return;
      }
      const done = () => resolve(request.result);
      request.onsuccess = done;
      request.onerror = () => reject(request.error);
    });
  }

  async function safe(fn, fallback, label) {
    const db = await open();
    if (!db) {
      return fallback;
    }
    try {
      return await fn(db);
    } catch (error) {
      warnOnce(`офлайн-хранилище: ${label} — ${error?.message ?? error}`);
      return fallback;
    }
  }

  const real = {
    open,
    isReady: () => Boolean(resolvedDb),
    close: () => {
      if (dbPromise) {
        dbPromise.then((db) => db?.close?.()).catch(() => {});
        dbPromise = null;
        resolvedDb = null;
      }
    },
    readAll: (storeName) =>
      safe(async (db) => {
        const result = await tx(db, storeName, 'readonly', (store) => store.getAll());
        return Array.isArray(result) ? result : [];
      }, [], `readAll(${storeName})`),
    put: (storeName, value) =>
      safe(async (db) => {
        const result = await tx(db, storeName, 'readwrite', (store) => store.put(value));
        return result ?? value;
      }, null, `put(${storeName})`),
    putAll: (storeName, values) =>
      safe(async (db) => {
        if (!Array.isArray(values) || values.length === 0) {
          return 0;
        }
        const done = await new Promise((resolve, reject) => {
          let transaction;
          try {
            transaction = db.transaction(storeName, 'readwrite');
          } catch (error) {
            reject(error);
            return;
          }
          const store = transaction.objectStore(storeName);
          for (const value of values) {
            store.put(value);
          }
          transaction.oncomplete = () => resolve(values.length);
          transaction.onerror = () => reject(transaction.error);
          transaction.onabort = () => reject(transaction.error);
        });
        return done;
      }, 0, `putAll(${storeName})`),
    delete: (storeName, key) =>
      safe(async (db) => {
        await tx(db, storeName, 'readwrite', (store) => store.delete(key));
        return undefined;
      }, undefined, `delete(${storeName})`),
    enqueue: (op) =>
      safe(async (db) => {
        const payload = {
          ...(op ?? {}),
          createdAt: op?.createdAt ?? new Date().toISOString(),
        };
        const result = await tx(db, 'outbox', 'readwrite', (store) => store.add(payload));
        return typeof result === 'number' ? result : -1;
      }, -1, 'enqueue'),
    outboxList: () =>
      safe(async (db) => {
        const result = await tx(db, 'outbox', 'readonly', (store) => store.getAll());
        return Array.isArray(result) ? result : [];
      }, [], 'outboxList'),
    outboxRemove: (seq) =>
      safe(async (db) => {
        await tx(db, 'outbox', 'readwrite', (store) => store.delete(seq));
        return undefined;
      }, undefined, 'outboxRemove'),
    metaGet: (key) =>
      safe(async (db) => {
        const result = await tx(db, 'meta', 'readonly', (store) => store.get(key));
        return result?.value;
      }, undefined, `metaGet(${key})`),
    metaSet: (key, value) =>
      safe(async (db) => {
        await tx(db, 'meta', 'readwrite', (store) => store.put({ key, value }));
        return undefined;
      }, undefined, `metaSet(${key})`),
    clear: async () => {
      const db = await open();
      if (!db) {
        return;
      }
      try {
        await new Promise((resolve, reject) => {
          let transaction;
          try {
            transaction = db.transaction(STORE_NAMES, 'readwrite');
          } catch (error) {
            reject(error);
            return;
          }
          for (const storeName of STORE_NAMES) {
            transaction.objectStore(storeName).clear();
          }
          transaction.oncomplete = () => resolve();
          transaction.onerror = () => reject(transaction.error);
          transaction.onabort = () => reject(transaction.error);
        });
      } catch (error) {
        warnOnce(`clear — ${error?.message ?? error}`);
      } finally {
        close();
      }
    },
  };

  return Object.assign(disabled, real);
}

/**
 * Кэш подзадач задачи (0.8.0): сохранить/прочитать список подзадач,
 * удалить подзадачи задачи. Подзадачи имеют ключ `id` и поле `taskId`,
 * поэтому лежат в store `subtasks` с индексом `taskId`.
 */
export function subtaskCache(store) {
  const base = store ?? createOfflineStore();
  return {
    isReady: () => Boolean(base.isReady?.()),
    /**
     * Сохранить список подзадач задачи. `taskId` проставляется каждому шагу.
     * @param {string|number} taskId id задачи.
     * @param {Array} list подзадачи (JSON с сервера или локальные мутации).
     */
    putSubtasks: (taskId, list) => {
      if (!Array.isArray(list) || list.length === 0) {
        return Promise.resolve(0);
      }
      const rows = list.map((subtask) => ({ ...subtask, taskId }));
      return base.putAll?.('subtasks', rows) ?? Promise.resolve(0);
    },
    /** Прочитать подзадачи задачи (в порядке серверной сортировки — по id). */
    getSubtasks: (taskId) =>
      base.readAll?.('subtasks')
        .then((all) =>
          (Array.isArray(all) ? all : []).filter(
            (subtask) => subtask && String(subtask.taskId) === String(taskId),
          ),
        )
        .catch(() => []),
    /** Удалить подзадачи задачи (после применения outbox-операций). */
    deleteSubtasks: (taskId) =>
      base.readAll?.('subtasks')
        .then((all) =>
          Promise.all(
            (Array.isArray(all) ? all : [])
              .filter((subtask) => subtask && String(subtask.taskId) === String(taskId))
              .map((subtask) => base.delete?.('subtasks', subtask.id)),
          ),
        )
        .catch(() => undefined),
  };
}

/** Нормализовать значение `meta` (храним `{key, value}`). */
export function normalizeMetaValue(record) {
  if (!record || typeof record !== 'object') {
    return undefined;
  }
  return record.value;
}

/**
 * Свести `existing` (кэш) и `fresh` (сеть) в один список по `id`:
 * сеть выигрывает за задачи, не помеченные `_pending`; локальные `_pending`
 * задачи не затираются никаким ответом сети.
 *
 * @param {Array<object>} existing кэшированные задачи.
 * @param {Array<object>} fresh задачи из сети (или параллельный источник).
 * @returns {Array<object>}
 */
export function mergeTasks(existing, fresh) {
  const byId = new Map();
  for (const task of Array.isArray(existing) ? existing : []) {
    if (task && typeof task === 'object' && task.id != null) {
      byId.set(task.id, task);
    }
  }
  for (const task of Array.isArray(fresh) ? fresh : []) {
    if (!task || typeof task !== 'object' || task.id == null) {
      continue;
    }
    const current = byId.get(task.id);
    if (current && current._pending) {
      continue; // локальное изменение — не затираем сетью (§5.3)
    }
    byId.set(task.id, { ...task, _pending: false });
  }
  return [...byId.values()];
}
