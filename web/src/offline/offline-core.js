//! Ядро офлайн-хранилища (0.6.6-5): открытие IndexedDB, транзакции, safe-обёртка.
//! Без «real»-методов — они в `offline-real.js`.

import { STORE_NAMES } from './store.js';

/** Одноразовый предупреждающий вызов (клиентский хук не должен ронять хранилище). */
export function createWarnOnce(warn) {
  return function warnOnce(message) {
    if (typeof warn === 'function') {
      try {
        warn(message);
      } catch {
        /* клиентский хук не должен ронять хранилище */
      }
    }
  };
}

/** Открытие IndexedDB (ленивое, с кешированием промиса). */
export function createOpener({ name, version, warnOnce }) {
  let dbPromise = null;
  let resolvedDb = null;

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

  function isReady() {
    return Boolean(resolvedDb);
  }

  function close() {
    if (dbPromise) {
      dbPromise.then((db) => db?.close?.()).catch(() => {});
      dbPromise = null;
      resolvedDb = null;
    }
  }

  return { open, isReady, close };
}

/** Выполнить работу в транзакции. */
export function tx(db, storeName, mode, work) {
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

/** Выполнить fn над db; при ошибке — warnOnce и fallback. */
export async function safe(fn, fallback, label, warnOnce, open) {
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
