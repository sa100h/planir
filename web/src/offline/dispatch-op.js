// web/src/offline/dispatch-op.js — диспетчер операций outbox (0.6.6-4).
//
// Вынесено из offline/sync.js: вся логика «выполнить одну операцию» —
// разводка create/update/status/delete по API, обработка конфликтов 409,
// 404/422 и повторных попыток. sync.js остаётся контроллером FIFO-цикла
// (process/start/stop/dispose) и бейджа.
//
// Все эффекты (перезапись кэша, колбэки) — через инъекцию store/api,
// чтобы тесты гоняли на моках.

import { isRetryableError } from './outbox.js';

/** Выполнить одну операцию — бросает ApiError/ошибку сети. */
async function performOperation(op, { api, store, loadTask }) {
  switch (op.op) {
    case 'create': {
      const saved = await api.post('/tasks', { ...(op.payload ?? {}), id: op.taskId });
      await store.put('tasks', { ...(op.payload ?? {}), ...saved, _pending: false });
      return saved;
    }
    case 'update':
    case 'status': {
      const base = op.baseUpdatedAt ?? null;
      if (op.op === 'status') {
        const saved = await api.patch(`/tasks/${op.taskId}/status`, { status: op.payload?.status, base_updated_at: base });
        const cached = await loadTask(op.taskId);
        await store.put('tasks', { ...(cached ?? {}), ...saved, _pending: false });
        return saved;
      }
      const saved = await api.patch(`/tasks/${op.taskId}`, { ...(op.payload ?? {}), base_updated_at: base });
      const cached = await loadTask(op.taskId);
      await store.put('tasks', { ...(cached ?? {}), ...saved, _pending: false });
      return saved;
    }
    case 'delete': {
      const base = op.baseUpdatedAt ?? null;
      await api.del(`/tasks/${op.taskId}`, base ? { body: { base_updated_at: base } } : undefined);
      await store.delete('tasks', op.taskId);
      return null;
    }
    default:
      throw new Error(`неизвестная операция outbox: ${op.op}`);
  }
}

/** Записать конфликт 409 в meta (ТЗ §5.5): op не повторяется до решения пользователя. */
async function recordConflict(record, { store }) {
  try {
    const conflicts = (await store.metaGet('conflicts')) ?? {};
    conflicts[record.seq] = {
      seq: record.seq,
      op: record.op,
      taskId: record.taskId,
      localTask: record.localTask ?? null,
      serverTask: record.serverTask ?? null,
      at: Date.now(),
    };
    await store.metaSet('conflicts', conflicts);
  } catch {
    // meta — best effort, не блокирует синхронизацию
  }
}

/** Удалить запись конфликта из meta (по решению пользователя). */
async function clearConflict(seq, { store }) {
  try {
    const conflicts = (await store.metaGet('conflicts')) ?? {};
    if (conflicts[seq]) {
      delete conflicts[seq];
      await store.metaSet('conflicts', conflicts);
    }
  } catch {
    // best effort
  }
}

/** Слить сохранённое локальное состояние перед отправкой нового пакета. */
function fireCallback(callback, event) {
  if (typeof callback !== 'function') return;
  try {
    callback(event);
  } catch {
    // уведомления — best effort
  }
}

/**
 * Обработать одну операцию. Возвращает true, если очередь сокращается
 * (успех/конфликт/404/422/прочие 4xx) или false, если операция остаётся
 * (сетевые/5xx — повтор с паузой).
 *
 * @param {object} op {seq, op, taskId, payload, baseUpdatedAt}
 * @param {object} deps {api, store, loadTask, backoffAttempts, lastAttemptAt, now, scheduleRetry, onConflict, onError, onTaskSynced}
 */
export async function dispatchOperation(op, deps) {
  const {
    api,
    store,
    loadTask,
    backoffAttempts,
    lastAttemptAt,
    now,
    scheduleRetry,
    onConflict = null,
    onError = null,
    onTaskSynced = null,
  } = deps;
  const seq = op.seq;
  const isSubtaskOp = op.op === 'subtask_add' || op.op === 'subtask_patch' || op.op === 'subtask_delete';
  try {
    const saved = isSubtaskOp
      ? await performSubtaskOperation(op, { api, store })
      : await performOperation(op, { api, store, loadTask });
    backoffAttempts.delete(seq);
    lastAttemptAt.delete(seq);
    await store.outboxRemove(seq);
    if (isSubtaskOp) {
      fireCallback(onTaskSynced, { kind: 'subtask_synced', taskId: op.taskId, subtask: saved, op });
    } else if (op.op === 'delete') {
      fireCallback(onTaskSynced, { kind: 'deleted', taskId: op.taskId, op });
    } else {
      fireCallback(onTaskSynced, { kind: 'synced', taskId: op.taskId, task: saved, op });
    }
    return true;
  } catch (error) {
    const status = error?.status ?? 0;
    if (status === 409) {
      // Конфликт: не повторяем операцию. Решение принимает пользователь —
      // «Оставить моё» (повторить с новой базой) или «Принять серверное»
      // (переписать кэш ответом сервера).
      backoffAttempts.delete(seq);
      lastAttemptAt.delete(seq);
      await store.outboxRemove(seq);
      const serverTask = error?.task ?? null;
      await recordConflict({ seq, op: op.op, taskId: op.taskId, serverTask, localTask: await loadTask(op.taskId) }, { store });
      let choice = 'cancel';
      if (typeof onConflict === 'function') {
        try {
          choice = await onConflict({
            seq,
            op: op.op,
            taskId: op.taskId,
            payload: op.payload ?? null,
            localTask: await loadTask(op.taskId),
            serverTask,
            serverUpdatedAt: serverTask?.updatedAt ?? null,
            title: serverTask?.title ?? op.payload?.title ?? op.taskId ?? 'Задача',
          });
        } catch {
          choice = 'cancel';
        }
      }
      if (choice === 'accept-server' && serverTask) {
        await store.put('tasks', { ...serverTask, _pending: false });
        await clearConflict(seq, { store });
        fireCallback(onTaskSynced, { kind: 'synced', taskId: op.taskId, task: serverTask, op, conflict: true });
      } else if (choice === 'keep-mine') {
        await clearConflict(seq, { store });
        // Повтор с новой базой (сервер отдал её в ответе 409). Операция
        // перепоставлена — следующий триггер (таймер/online) отправит её.
        const base = serverTask?.updatedAt ?? null;
        if (op.op === 'delete' || op.op === 'update' || op.op === 'status') {
          await store.enqueue({ op: op.op, taskId: op.taskId, payload: op.payload ?? null, baseUpdatedAt: base });
          return false; // не обрабатываем её прямо сейчас — следующий тик отправит
        }
      }
      return true;
    }
    if (status === 404) {
      backoffAttempts.delete(seq);
      lastAttemptAt.delete(seq);
      await store.outboxRemove(seq);
      if (isSubtaskOp) {
        // подзадачи нет на сервере — чистим кэш шага (а не задачу)
        const subId = op.payload?.id;
        if (subId !== undefined && subId !== null) {
          await store.delete('subtasks', subId).catch(() => undefined);
        }
      } else {
        await store.delete('tasks', op.taskId).catch(() => undefined);
      }
      fireCallback(onError, { kind: 'not_found', op: op.op, taskId: op.taskId, payload: op.payload ?? null });
      return true;
    }
    if (status === 422) {
      backoffAttempts.delete(seq);
      lastAttemptAt.delete(seq);
      await store.outboxRemove(seq);
      const cached = await loadTask(op.taskId);
      if (cached) {
        await store.put('tasks', { ...cached, _pending: false, _error: error?.userMessage ?? error?.message ?? 'Сервер отклонил задачу.' });
      }
      fireCallback(onError, {
        kind: 'validation',
        op: op.op,
        taskId: op.taskId,
        title: cached?.title ?? op.payload?.title ?? op.taskId ?? 'Задача',
        message: error?.userMessage ?? error?.message ?? 'Сервер отклонил задачу.',
      });
      return true;
    }
    if (isRetryableError(error)) {
      backoffAttempts.set(seq, (backoffAttempts.get(seq) ?? 0) + 1);
      lastAttemptAt.set(seq, now());
      scheduleRetry(seq);
      fireCallback(onError, { kind: 'retry', op: op.op, taskId: op.taskId, message: error?.userMessage ?? error?.message ?? 'Повтор позже.' });
      return false;
    }
    // прочие 4xx — не повторяем
    backoffAttempts.delete(seq);
    lastAttemptAt.delete(seq);
    await store.outboxRemove(seq);
    fireCallback(onError, { kind: 'error', op: op.op, taskId: op.taskId, message: error?.userMessage ?? error?.message ?? 'Отправка не удалась.' });
    return true;
  }
}

// ── 0.8.0: операции подзадач ──────────────────────────────────────────────

/**
 * Выполнить одну подзадачную операцию (create/update/delete).
 * Бросает при ошибке сети/сервера — sync.js повторит или поставит на паузу.
 */
async function performSubtaskOperation(op, { api, store }) {
  const taskId = op.taskId;
  const payload = op.payload ?? {};

  if (op.op === 'subtask_add') {
    // Сервер принимает { id, title } — id клиентский, идемпотентный.
    const saved = await api.post(`/tasks/${taskId}/subtasks`, {
      id: payload.id,
      title: payload.title,
      position: payload.position ?? 0,
    });
    // Обновляем кэш: серверный id может отличаться от клиентского.
    if (saved?.id) {
      await store.delete('subtasks', payload.id);
      await store.put('subtasks', { ...saved, taskId, _pending: false });
    }
    return saved;
  }

  if (op.op === 'subtask_patch') {
    const subId = payload.id;
    const saved = await api.patch(`/tasks/${taskId}/subtasks/${subId}`, payload);
    await store.put('subtasks', { ...saved, taskId, _pending: false });
    return saved;
  }

  if (op.op === 'subtask_delete') {
    const subId = payload.id;
    await api.del(`/tasks/${taskId}/subtasks/${subId}`);
    await store.delete('subtasks', subId);
    return null;
  }

  throw new Error(`неизвестная подзадачная операция: ${op.op}`);
}
