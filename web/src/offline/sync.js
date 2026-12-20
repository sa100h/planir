// web/src/offline/sync.js — FIFO-раннер outbox (ТЗ §5.4–5.5).
//
// Триггеры: событие `online`, старт приложения, после действия (экран вызывает
// process()), таймер 15 с при непустом outbox. Обработка результатов:
//   2xx → удалить операцию, локально обновить задачу ответом сервера;
//   409 → конфликт: не повторять, уведомить UI («Оставить моё» / «Принять серверное»);
//   404 → снять операцию и задачу из кэша;
//   422 → снять операцию, уведомить UI об ошибке;
//   сетевые/5xx/408/429 → операция остаётся, повтор с паузой (2/5/15/30/60 с),
//     не чаще одного попытки за 15 с;
//   прочие 4xx → операция снята, ошибка уведомления UI (не повторяем).
//
// Параллелизма нет: одна операция за раз. Вся логика обработки одной операции
// (разводка create/update/status/delete, конфликты, ретраи) — в
// offline/dispatch-op.js; здесь только цикл process/start/stop/dispose и бейдж.
// Все эффекты (перезапись кэша, колбэки) — через инъекцию store/api,
// чтобы тесты гоняли на моках.

import { dispatchOperation } from './dispatch-op.js';

/** Паузы между повторными попытками (мс). */
export const BACKOFF_MS = [2000, 5000, 15000, 30000, 60000];

/** Макс. одна попытка операции в 15 с. */
export const MIN_RETRY_INTERVAL_MS = 15_000;

/** Таймер опроса при непустом outbox. */
export const POLL_INTERVAL_MS = 15_000;

/** Статус бейджа по (online, pendingCount) (ТЗ §5.5). */
export function badgeState({ online = true, pendingCount = 0 } = {}) {
  const count = Number.isInteger(pendingCount) ? Math.max(0, pendingCount) : 0;
  if (!online) {
    return { kind: 'offline', text: count > 0 ? `Офлайн · ${count}` : 'Офлайн' };
  }
  if (count > 0) {
    return { kind: 'syncing', text: 'Синхронизация…' };
  }
  return { kind: 'synced', text: 'Всё сохранено' };
}

/**
 * Создать runner outbox.
 *
 * @param {object} options
 * @param {object} options.api клиент (web/src/api.js).
 * @param {object} options.store из createOfflineStore().
 * @param {(state: object) => void} [options.onBadge] бейдж (online, pendingCount, kind, text).
 * @param {(event: object) => void} [options.onConflict] конфликт 409 (op, serverTask...).
 * @param {(event: object) => void} [options.onError] отказ операции (kind, taskId, title...).
 * @param {(event: object) => void} [options.onTaskSynced] {kind:'synced', taskId, task} | {kind:'deleted', taskId}.
 * @param {() => boolean} [options.isOnline] доступность сети (по умолчанию всегда true).
 * @param {() => number} [options.now] миллисекунды с epoch.
 * @param {(fn: function, ms: number) => any} [options.setTimeoutFn] подмена setTimeout (тесты).
 * @param {(fn: function, ms: number) => any} [options.setIntervalFn] подмена setInterval (тесты).
 * @param {(id: any) => void} [options.clearIntervalFn] подмена clearInterval (тесты).
 * @param {(id: any) => void} [options.clearTimeoutFn] подмена clearTimeout (тесты).
 * @param {number} [options.maxBackoffMs] верхняя точка паузы (по умолчанию 60 с).
 * @returns {object} { process, start, stop, hasPending, scheduleRetry, retryAttempts, running: boolean, dispose }
 */
export function createSyncRunner({
  api,
  store,
  onBadge = null,
  onConflict = null,
  onError = null,
  onTaskSynced = null,
  isOnline = () => true,
  now = () => Date.now(),
  setTimeoutFn = (fn, ms) => setTimeout(fn, ms),
  setIntervalFn = (fn, ms) => setInterval(fn, ms),
  clearIntervalFn = (id) => clearInterval(id),
  clearTimeoutFn = (id) => clearTimeout(id),
  maxBackoffMs = 60000,
}) {
  if (!api) throw new Error('createSyncRunner: нужен api (web/src/api.js)');
  if (!store) throw new Error('createSyncRunner: нужен store (web/src/offline/store.js)');

  let running = false;
  let stopped = false;
  let pollInterval = null;
  let onlineListener = null;
  let lastAttemptAt = new Map(); // seq -> ms
  let backoffAttempts = new Map(); // seq -> count
  let pendingTimers = new Set(); // id таймеров повтора — для dispose

  function backoffFor(attempt) {
    const idx = Math.min(Math.max(0, attempt - 1), BACKOFF_MS.length - 1);
    return Math.min(BACKOFF_MS[idx], maxBackoffMs);
  }

  /** Загрузить локальный снапшот задачи из кэша (или null). */
  async function loadTask(taskId) {
    try {
      const tasks = await store.readAll('tasks');
      if (!Array.isArray(tasks)) return null;
      return tasks.find((t) => t && t.id === taskId) ?? null;
    } catch {
      return null;
    }
  }

  async function outboxList() {
    try {
      const ops = await store.outboxList();
      return Array.isArray(ops) ? ops.sort((a, b) => (a.seq ?? 0) - (b.seq ?? 0)) : [];
    } catch {
      return [];
    }
  }

  async function pendingCount() {
    return (await outboxList()).length;
  }

  async function emitBadge() {
    if (typeof onBadge !== 'function') return;
    try {
      const count = await pendingCount();
      const online = isOnline();
      onBadge({ ...badgeState({ online, pendingCount: count }), online, pendingCount: count });
    } catch {
      // бейдж — best effort
    }
  }

  function scheduleRetry(seq) {
    if (stopped) return;
    const attempt = (backoffAttempts.get(seq) ?? 1);
    const waitMs = backoffFor(attempt);
    const last = lastAttemptAt.get(seq) ?? 0;
    const elapsed = Math.max(0, now() - last);
    const extra = Math.max(0, MIN_RETRY_INTERVAL_MS - elapsed);
    const final = Math.max(waitMs, extra);
    if (final <= 0) {
      void process();
      return;
    }
    const id = setTimeoutFn(() => {
      pendingTimers.delete(id);
      void process();
    }, final);
    pendingTimers.add(id);
  }

  /**
   * Слить сохранённое локальное состояние перед отправкой нового пакета.
   * Операций нет — выход.
   */
  async function process() {
    if (running || stopped) return;
    const ops = await outboxList();
    if (!ops.length) {
      await emitBadge();
      return;
    }
    if (!isOnline()) {
      await emitBadge();
      return;
    }
    running = true;
    try {
      for (;;) {
        const ops2 = await outboxList();
        if (!ops2.length) break;
        const op = ops2[0];
        const progressed = await dispatchOperation(op, {
          api,
          store,
          loadTask,
          backoffAttempts,
          lastAttemptAt,
          now,
          scheduleRetry,
          onConflict,
          onError,
          onTaskSynced,
        });
        if (!progressed) break;
      }
    } finally {
      running = false;
      await emitBadge();
    }
  }

  function start({ poll = true } = {}) {
    if (stopped) return;
    void process();
    if (poll && !pollInterval && typeof setIntervalFn === 'function') {
      pollInterval = setIntervalFn(() => {
        void process();
      }, POLL_INTERVAL_MS);
    }
    if (!onlineListener && typeof document !== 'undefined' && typeof document.addEventListener === 'function') {
      onlineListener = () => { void process(); };
      document.addEventListener('online', onlineListener);
    }
  }

  function stop() {
    stopped = true;
    if (pollInterval && typeof clearIntervalFn === 'function') {
      try {
        clearIntervalFn(pollInterval);
      } catch {}
      pollInterval = null;
    }
    for (const id of Array.from(pendingTimers)) {
      try {
        clearTimeoutFn(id);
      } catch {}
    }
    pendingTimers.clear();
    if (onlineListener && typeof document !== 'undefined' && typeof document.removeEventListener === 'function') {
      try { document.removeEventListener('online', onlineListener); } catch { /* best effort */ }
    }
    onlineListener = null;
  }

  function dispose() {
    stop();
  }

  return {
    process,
    start,
    stop,
    dispose,
    hasPending: async () => (await pendingCount()) > 0,
    scheduleRetry,
    retryAttempts: backoffAttempts,
    running: () => running,
  };
}
