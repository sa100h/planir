// web/src/offline/outbox.js — постановка операций офлайн-режима (ТЗ §5.4).
//
// Три роли:
//   1. Классификаторы ошибок запросов (isNetworkError, isRetryableError).
//   2. Локальная оптимистичная запись задачи в кэш (IndexedDB).
//   3. Постановка операции в outbox (seq autoIncrement, FIFO).
//
// Сам runner (FIFO, триггеры, паузы, обработка 409/404/422) — web/src/offline/sync.js.
// Здесь не выполняется никаких запросов: вызывающий код (экран) решает,
// отправить ли запрос сразу или поставить операцию в outbox.

export const OPS = ['create', 'update', 'status', 'delete'];

/** Определение сетевых ошибок/таймаутов: запрос не дошёл до сервера. */
export function isNetworkError(error) {
  if (!error) return true;
  if (error.code === 'network_error' || error.code === 'timeout') return true;
  const status = error.status;
  if (status === 0 || status === undefined || status === null) return true;
  return false;
}

/** Повтор возможен: сетевые ошибки, 408, 429, 5xx. */
export function isRetryableError(error) {
  if (isNetworkError(error)) return true;
  const status = error?.status ?? 0;
  return status === 408 || status === 429 || status >= 500;
}

/**
 * Создать постановщик outbox над хранилищем офлайн-режима.
 *
 * @param {object} options
 * @param {object} options.store из createOfflineStore().
 * @param {((event: object) => void)|null} [options.onChange] вызов после постановки/удаления.
 * @returns {object} { enqueueCreate, enqueueUpdate, enqueueStatus, enqueueDelete, pendingCount }
 */
export function createOutbox({ store, onChange = null }) {
  if (!store || typeof store !== 'object') {
    throw new Error('createOutbox: нужен store (web/src/offline/store.js)');
  }

  function notify(kind, seq, taskId) {
    if (typeof onChange === 'function') {
      try {
        onChange({ kind, seq, taskId });
      } catch {
        // уведомление — best effort, не должен ронять постановку операции
      }
    }
  }

  /**
   * Поставить операцию create. Локально задача помечается `_pending`,
   * id передаётся вызывающим кодом (`crypto.randomUUID()`).
   */
  async function enqueueCreate({ id, payload }) {
    if (!id) {
      throw new Error('enqueueCreate: нужен id (crypto.randomUUID())');
    }
    const body = { ...(payload ?? {}) };
    const local = { ...body, id, _pending: true };
    await store.put('tasks', local);
    const seq = await store.enqueue({ op: 'create', taskId: id, payload: { ...body }, baseUpdatedAt: null });
    notify('created', seq, id);
    return local;
  }

  /** Поставить операцию update (правка поля/раскладки задачи). */
  async function enqueueUpdate(task, patch, { baseUpdatedAt = undefined } = {}) {
    if (!task || !task.id) {
      throw new Error('enqueueUpdate: нужна задача (task)');
    }
    const base = baseUpdatedAt !== undefined ? baseUpdatedAt : (task.updatedAt ?? null);
    const merged = { ...task, ...(patch ?? {}), _pending: true, _baseUpdatedAt: base };
    await store.put('tasks', merged);
    const seq = await store.enqueue({
      op: 'update',
      taskId: task.id,
      payload: { ...(patch ?? {}) },
      baseUpdatedAt: base,
    });
    notify('updated', seq, task.id);
    return merged;
  }

  /** Поставить операцию status (смена статуса задачи). */
  async function enqueueStatus(task, status, { baseUpdatedAt = undefined } = {}) {
    if (!task || !task.id) {
      throw new Error('enqueueStatus: нужна задача (task)');
    }
    const base = baseUpdatedAt !== undefined ? baseUpdatedAt : (task.updatedAt ?? null);
    const merged = { ...task, status, _pending: true, _baseUpdatedAt: base };
    await store.put('tasks', merged);
    const seq = await store.enqueue({
      op: 'status',
      taskId: task.id,
      payload: { status },
      baseUpdatedAt: base,
    });
    notify('status', seq, task.id);
    return merged;
  }

  /** Поставить операцию delete. Задача локально удаляется из кэша. */
  async function enqueueDelete(task, { baseUpdatedAt = undefined } = {}) {
    if (!task || !task.id) {
      throw new Error('enqueueDelete: нужна задача (task)');
    }
    const base = baseUpdatedAt !== undefined ? baseUpdatedAt : (task.updatedAt ?? null);
    await store.delete('tasks', task.id);
    const seq = await store.enqueue({
      op: 'delete',
      taskId: task.id,
      payload: null,
      baseUpdatedAt: base,
    });
    notify('deleted', seq, task.id);
    return null;
  }

  /** Количество операций в очереди. */
  async function pendingCount() {
    try {
      const ops = await store.outboxList();
      return Array.isArray(ops) ? ops.length : 0;
    } catch {
      return 0;
    }
  }

  return { enqueueCreate, enqueueUpdate, enqueueStatus, enqueueDelete, pendingCount };
}
