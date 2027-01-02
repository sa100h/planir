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

export const OPS = ['create', 'update', 'status', 'delete', 'subtask_add', 'subtask_patch', 'subtask_delete'];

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

// ── 0.8.0: операции подзадач ──────────────────────────────────────────────
//
// Подзадачи (чек-лист карточки) мутируются офлайн через тот же outbox:
//   - subtask_add    — новый шаг; у клиента свой `id` (клиентский ключ для
//                     идемпотентности: сервер принимает `{ id, taskId, title }`
//                     и при повторе отдаёт уже созданный шаг);
//   - subtask_patch  — правка шага (isDone / title / position);
//   - subtask_delete — удаление шага.
//
// Кэш подзадач держится в store `subtasks` (store.js, DB_VERSION 2).

/** Клиентский id шага (для идемпотентности subtask_add). */
export function subtaskClientId() {
  if (globalThis.crypto?.randomUUID) {
    return globalThis.crypto.randomUUID();
  }
  return `st-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
}

/**
 * Постановщик операций подзадач (0.8.0). Работает поверх того же outbox.
 *
 * @param {object} options
 * @param {object} options.store из createOfflineStore().
 * @param {((event: object) => void)|null} [options.onChange] вызов после постановки/удаления.
 */
export function createSubtaskOutbox({ store, onChange = null }) {
  if (!store || typeof store !== 'object') {
    throw new Error('createSubtaskOutbox: нужен store (web/src/offline/store.js)');
  }

  function notify(kind, seq, taskId) {
    if (typeof onChange === 'function') {
      try {
        onChange({ kind, seq, taskId });
      } catch {
        // уведомление — best effort
      }
    }
  }

  /**
   * Офлайн-добавление шага. `id` — клиентский ключ идемпотентности;
   * шаг сразу кладётся в кэш `subtasks`, операция — в outbox.
   * @param {string|number} taskId задача.
   * @param {string} title заголовок шага.
   * @param {object} [options] { id?, position? }
   */
  async function addSubtask(taskId, title, { id = subtaskClientId(), position = null } = {}) {
    if (!taskId || !title) {
      throw new Error('addSubtask: нужны taskId и title');
    }
    const trimmed = String(title).trim();
    if (!trimmed) {
      throw new Error('addSubtask: пустой заголовок шага');
    }
    const local = {
      id,
      taskId,
      title: trimmed,
      isDone: false,
      position: position ?? 0,
      _pending: true,
      clientId: id,
    };
    await store.put('subtasks', local);
    const seq = await store.enqueue({
      op: 'subtask_add',
      taskId,
      payload: { id, title: trimmed, position: position ?? 0, clientId: id },
      baseUpdatedAt: null,
    });
    notify('subtask_add', seq, taskId);
    return local;
  }

  /**
   * Офлайн-правка шага (isDone/title/position).
   * @param {object} subtask подзадача из кэша.
   * @param {object} patch правки.
   */
  async function patchSubtask(subtask, patch) {
    if (!subtask || !subtask.id || subtask.taskId === undefined || subtask.taskId === null) {
      throw new Error('patchSubtask: нужна подзадача (subtask)');
    }
    if (subtask.id.startsWith('tmp-') && !subtask.clientId) {
      // временный шаг без постановки: его ещё нет ни на сервере, ни в outbox
      throw new Error('patchSubtask: временный шаг ещё не добавлен');
    }
    const merged = { ...subtask, ...(patch ?? {}), _pending: true };
    await store.put('subtasks', merged);
    const seq = await store.enqueue({
      op: 'subtask_patch',
      taskId: subtask.taskId,
      payload: { id: subtask.id, ...(patch ?? {}) },
      baseUpdatedAt: null,
    });
    notify('subtask_patch', seq, subtask.taskId);
    return merged;
  }

  /** Офлайн-удаление шага: кэш чистится сразу, сервер — при отправке. */
  async function deleteSubtask(subtask) {
    if (!subtask || !subtask.id || subtask.taskId === undefined || subtask.taskId === null) {
      throw new Error('deleteSubtask: нужна подзадача (subtask)');
    }
    const clientId = subtask.clientId ?? (subtask.id.startsWith('tmp-') ? subtask.id : null);
    await store.delete('subtasks', subtask.id);
    if (clientId && subtask.id.startsWith('tmp-')) {
      // временный шаг (ещё не отправлен) — просто убираем из кэша:
      // на сервере его нет, ставить операцию нечего.
      notify('subtask_delete', -1, subtask.taskId);
      return null;
    }
    const seq = await store.enqueue({
      op: 'subtask_delete',
      taskId: subtask.taskId,
      payload: { id: subtask.id },
      baseUpdatedAt: null,
    });
    notify('subtask_delete', seq, subtask.taskId);
    return null;
  }

  return { addSubtask, patchSubtask, deleteSubtask };
}
