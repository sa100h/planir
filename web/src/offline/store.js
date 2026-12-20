//! Офлайн-хранилище (PWA): IndexedDB-слой для кэша и outbox (ТЗ §5.3).
//!
//! Публичный API — единственный `createOfflineStore`, возвращающий объект с
//! методами `readAll/put/putAll/delete/enqueue/outboxList/outboxRemove/metaGet/metaSet/isReady/close/clear`.
//! Реализация разделена на ядро (`offline-core.js`) и реальные методы
//! (`offline-real.js`); `disabled`-заглушки — здесь.

export const DB_NAME = 'planir-pwa';
export const DB_VERSION = 1;
export const STORE_NAMES = ['tasks', 'categories', 'profile', 'outbox', 'meta'];

import { createWarnOnce, createOpener, safe } from './offline-core.js';
import { createRealStore } from './offline-real.js';

/**
 * Создать офлайн-хранилище.
 *
 * @param {object} [options]
 * @param {string} [options.name] имя базы.
 * @param {number} [options.version] версия базы.
 * @param {Function} [options.warn] хук предупреждений (диагностика).
 * @returns {object} хранилище с методами readAll/put/putAll/delete/enqueue/
 *   outboxList/outboxRemove/metaGet/metaSet/isReady/close/clear.
 */
export function createOfflineStore({ name = DB_NAME, version = DB_VERSION, warn = null } = {}) {
  const warnOnce = createWarnOnce(warn);
  const { open, isReady, close } = createOpener({ name, version, warnOnce });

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

  const real = createRealStore({
    open,
    isReady,
    close,
    safe: (fn, fallback, label, _warn, _open) => safe(fn, fallback, label, warnOnce, open),
    warnOnce,
  });

  return Object.assign(disabled, real);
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
