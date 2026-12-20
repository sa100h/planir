//! Реальные методы офлайн-хранилища (0.6.6-5): readAll/put/putAll/delete/
//! enqueue/outbox/meta/clear. Вынесено из `createOfflineStore` — остаток —
//! сборка `disabled`-заглушек и Object.assign.

import { STORE_NAMES } from './store.js';
import { tx } from './offline-core.js';

/**
 * Создать «настоящий» набор методов.
 *
 * @param {object} deps
 * @param {Function} deps.open открыть IndexedDB.
 * @param {Function} deps.safe safe-обёртка (fn, fallback, label, warnOnce, open).
 * @param {Function} deps.warnOnce одноразовый предупреждающий вызов.
 * @param {Function} deps.close закрыть подключение.
 * @param {Function} deps.isReady проверка готовности.
 */
export function createRealStore({ open, safe, warnOnce, close, isReady }) {
  return {
    open,
    isReady,
    close,
    readAll: (storeName) =>
      safe(async (db) => {
        const result = await tx(db, storeName, 'readonly', (store) => store.getAll());
        return Array.isArray(result) ? result : [];
      }, [], `readAll(${storeName})`, warnOnce, open),
    put: (storeName, value) =>
      safe(async (db) => {
        const result = await tx(db, storeName, 'readwrite', (store) => store.put(value));
        return result ?? value;
      }, null, `put(${storeName})`, warnOnce, open),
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
      }, 0, `putAll(${storeName})`, warnOnce, open),
    delete: (storeName, key) =>
      safe(async (db) => {
        await tx(db, storeName, 'readwrite', (store) => store.delete(key));
        return undefined;
      }, undefined, `delete(${storeName})`, warnOnce, open),
    enqueue: (op) =>
      safe(async (db) => {
        const payload = {
          ...(op ?? {}),
          createdAt: op?.createdAt ?? new Date().toISOString(),
        };
        const result = await tx(db, 'outbox', 'readwrite', (store) => store.add(payload));
        return typeof result === 'number' ? result : -1;
      }, -1, 'enqueue', warnOnce, open),
    outboxList: () =>
      safe(async (db) => {
        const result = await tx(db, 'outbox', 'readonly', (store) => store.getAll());
        return Array.isArray(result) ? result : [];
      }, [], 'outboxList', warnOnce, open),
    outboxRemove: (seq) =>
      safe(async (db) => {
        await tx(db, 'outbox', 'readwrite', (store) => store.delete(seq));
        return undefined;
      }, undefined, 'outboxRemove', warnOnce, open),
    metaGet: (key) =>
      safe(async (db) => {
        const result = await tx(db, 'meta', 'readonly', (store) => store.get(key));
        return result?.value;
      }, undefined, `metaGet(${key})`, warnOnce, open),
    metaSet: (key, value) =>
      safe(async (db) => {
        await tx(db, 'meta', 'readwrite', (store) => store.put({ key, value }));
        return undefined;
      }, undefined, `metaSet(${key})`, warnOnce, open),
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
}
