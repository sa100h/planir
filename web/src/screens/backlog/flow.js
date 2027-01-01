// Поток экрана «Задачи» (вынесен из конструктора — карта t_5c4354b1).
//
// Шаги объявлены на уровне модуля: загрузка страницы, смена статуса, удаление.
// Конструктор в `index.js` только связывает их с состоянием и разметкой.

import { confirmAction } from '../../components/confirm.js';
import { checkEditDraft } from '../../components/task-edit.js';
import { isRetryableError } from '../../offline/outbox.js';
import { applyLoadError, applyPage, pageQuery } from './logic.js';

/**
 * @typedef {object} BacklogContext
 * @property {object} client клиент API.
 * @property {object} data слой данных (offline/data.js) — read-through кэш.
 * @property {object} state состояние экрана.
 * @property {() => void} render перерисовать.
 */

/**
 * Загрузить страницу задач через слой данных (ТЗ §5.3): сначала кэш, затем сеть;
 * при ошибке сети — кэш + признак `offline` (для первой страницы).
 *
 * @param {BacklogContext} ctx
 * @param {{reset: boolean}} options `reset` — заменить список, иначе дописать.
 */
export async function loadPage(ctx, { reset }) {
  const { client, state, render, data } = ctx;
  state.loading = true;
  state.error = null;
  if (reset) {
    state.cursor = null;
    state.offline = false; // свежий список — красный флаг «офлайн» снимается
  }
  render();
  try {
    const page = await data.loadTasks({
      query: pageQuery(state.filters, state.cursor),
      reset,
      onCache: reset
        ? (snapshot) => {
            // Офлайн-кэш подставляется ТОЛЬКО когда показывать ещё нечего
            // (холодный старт / пустой список): иначе «призрачные» задачи из
            // кэша мелькают до ответа сети и пропадают (0.7.17). При
            // обновлении/свайпе/смене фильтра держим текущий список до ответа.
            if (snapshot?.tasks?.length && state.tasks.length === 0) {
              state.tasks = snapshot.tasks;
              render();
            }
          }
        : null,
    });
    Object.assign(state, applyPage(state, page, reset));
    state.offline = Boolean(page?.offline);
    if (page?.offline) {
      state.error = null; // кэш достаточно — ошибка уже свернута слоем данных
    }
  } catch (error) {
    Object.assign(state, applyLoadError(state, error, reset));
  } finally {
    state.loading = false;
    render();
  }
  if (reset) {
    // Счётчики на иконках — отдельный серверный агрегат по всем задачам
    // (0.3.0-2), не зависящий от страницы и фильтра. Обновляем их при каждом
    // полном перезаходе, в том числе после изменения задач. Ошибка счётчиков
    // не мешает показу списка — держим прежние цифры.
    try {
      state.counts = await client.get('/tasks/counts');
    } catch {
      // предыдущие счётчики остаются
    }
    // Занятость из внешних календарей (0.8.0): окно now − 7 дн .. now + 60 дн.
    try {
      const from = new Date(Date.now() - 7 * 86_400_000).toISOString();
      const to = new Date(Date.now() + 60 * 86_400_000).toISOString();
      const busy = await client.get('/calendars/busy', { query: { from, to } });
      state.busySlots = Array.isArray(busy) ? busy : (Array.isArray(busy?.slots) ? busy.slots : []);
    } catch {
      // нет подключённых календарей или сети — занятость не показываем
    }
    render();
  }
}

/**
 * Оптимистически применить частичное обновление к списку.
 * Возвращает функцию отката, если запрос упал.
 */
function optimisticUpdate(state, taskId, patch) {
  const index = state.tasks.findIndex((item) => item.id === taskId);
  const original = index >= 0 ? state.tasks[index] : null;
  if (original) {
    const optimistic = { ...original, ...patch };
    state.tasks[index] = optimistic;
  }
  // Собственно выбранная задача — тоже.
  if (state.selected && state.selected.id === taskId) {
    state.selected = { ...state.selected, ...patch };
  }
  const rollback = () => {
    if (original) {
      state.tasks[index] = original;
    }
    if (state.selected && state.selected.id === taskId) {
      state.selected = original;
    }
  };
  return rollback;
}


/** Пометить задачу как «ожидает синхронизации» (бейдж + чип в списке). */
function markPending(state, taskId) {
  const index = state.tasks.findIndex((item) => item.id === taskId);
  if (index >= 0) {
    state.tasks[index] = { ...state.tasks[index], _pending: true };
  }
  if (state.selected && state.selected.id === taskId) {
    state.selected = { ...state.selected, _pending: true };
  }
}

/** Сменить статус выбранной задачи: оптимистично, без перезагрузки. */
export async function setSelectedStatus(ctx, status) {
  const { client, state, render } = ctx;
  const task = state.selected;
  if (!task || state.busy) {
    return;
  }
  state.busy = true;
  state.cardError = null;
  state.fieldErrors = {};
  const rollback = optimisticUpdate(state, task.id, { status });
  render();
  try {
    const saved = await client.patch(`/tasks/${task.id}/status`, { status });
    Object.assign(state.tasks[state.tasks.findIndex((item) => item.id === task.id)], saved);
    state.selected = saved;
    // Синхронизировать с офлайн-кэшем (0.7.17) — чтобы при следующем
    // холодном старте кэш был актуальным, а не устаревшим.
    ctx.data?.putTask?.(saved);
  } catch (error) {
    if (isRetryableError(error) && ctx.outbox) {
      // Оффлайн (ТЗ §5.4): оптимистичная запись остаётся, операция — в outbox.
      await ctx.outbox.enqueueStatus(task, status, { baseUpdatedAt: task.updatedAt });
      markPending(state, task.id);
      state.cardError = null;
    } else {
      rollback();
      state.cardError = error?.userMessage ?? error?.message ?? String(error);
    }
  } finally {
    state.busy = false;
    render();
  }
}

/** Сохранить изменения задачи (PATCH): оптимистично, с откатом при ошибке. */
export async function editSelectedTask(ctx, draft) {
  const { client, state, render } = ctx;
  const task = state.selected;
  if (!task || state.busy) {
    return;
  }
  const { valid, errors, payload } = checkEditDraft(draft, new Date(), state.priorities ?? null);
  if (!valid) {
    state.fieldErrors = errors;
    state.cardError = null;
    render();
    return;
  }
  state.busy = true;
  state.cardError = null;
  state.fieldErrors = {};
  const optimisticPatch = {};
  if (payload.title !== task.title) optimisticPatch.title = payload.title;
  if (payload.description !== task.description) optimisticPatch.description = payload.description;
  if (payload.dueAt !== (task.dueAt ?? null)) optimisticPatch.dueAt = payload.dueAt;
  if (payload.dueHasTime !== undefined) optimisticPatch.dueHasTime = payload.dueHasTime;
  if (payload.startAt !== (task.startAt ?? null)) optimisticPatch.startAt = payload.startAt;
  if (payload.priority !== task.priority) optimisticPatch.priority = payload.priority;
  if (payload.priorities !== undefined) optimisticPatch.priorities = payload.priorities;
  const originalTags = Array.isArray(task.tags) ? task.tags : [];
  const newTags = Array.isArray(payload.tags) ? payload.tags : null;
  if (newTags && JSON.stringify(newTags) !== JSON.stringify(originalTags)) {
    optimisticPatch.tags = newTags;
  }
  const rollback = optimisticUpdate(state, task.id, optimisticPatch);
  render();
  try {
    const saved = await client.patch(`/tasks/${task.id}`, payload);
    const index = state.tasks.findIndex((item) => item.id === task.id);
    if (index >= 0) {
      state.tasks[index] = saved;
    }
    state.selected = null;
    state.editDraft = null;
    ctx.data?.putTask?.(saved);
  } catch (error) {
    if (isRetryableError(error) && ctx.outbox) {
      // Оффлайн (ТЗ §5.4): оптимистичная правка остаётся, операция update — в outbox.
      await ctx.outbox.enqueueUpdate(task, payload, { baseUpdatedAt: task.updatedAt });
      markPending(state, task.id);
      state.cardError = null;
    } else {
      rollback();
      state.cardError = error?.userMessage ?? error?.message ?? String(error);
    }
  } finally {
    state.busy = false;
    render();
  }
}

/** Удалить выбранную задачу, спросив подтверждение. */
export async function removeSelectedTask(ctx) {
  const { client, state, render } = ctx;
  const task = state.selected;
  if (!task || state.busy) {
    return;
  }
  const confirmed = await confirmAction({
    title: 'Удалить задачу?',
    text: `«${task.title ?? ''}» исчезнет из списка и из календаря. Действие необратимо.`,
    confirmLabel: 'Удалить',
  });
  if (!confirmed) {
    return;
  }
  state.busy = true;
  state.cardError = null;
  state.fieldErrors = {};
  const index = state.tasks.findIndex((item) => item.id === task.id);
  const original = index >= 0 ? state.tasks[index] : task;
  const originalSelected = state.selected;
  state.tasks.splice(index >= 0 ? index : 0, 1);
  state.selected = null;
  state.editDraft = null;
  render();
  try {
    await client.del(`/tasks/${task.id}`);
    state.cardError = null;
    ctx.data?.deleteTask?.(task.id);
  } catch (error) {
    if (isRetryableError(error) && ctx.outbox) {
      // Оффлайн (ТЗ §5.4): задача уже снята локально; операция delete — в outbox.
      await ctx.outbox.enqueueDelete(task, { baseUpdatedAt: task.updatedAt });
      state.cardError = null;
    } else {
      state.tasks.splice(index >= 0 ? index : 0, 0, original);
      state.selected = originalSelected;
      state.editDraft = null;
      state.cardError = error?.userMessage ?? error?.message ?? String(error);
    }
  } finally {
    state.busy = false;
    render();
  }
}

/**
 * Undo смены приоритета: вернуть прежний приоритет.
 *
 * @param {BacklogContext} ctx
 * @param {object} task
 * @param {number} prevPriority исходный приоритет.
 */
export async function undoTaskPriority(ctx, task, prevPriority) {
  await setTaskPriority(ctx, task, prevPriority);
}

/**
 * Перенести задачу на завтра (меню «Перенести на завтра»).
 * Оптимистично меняет dueAt на завтра. Бэкенд знает только `dueAt`
 * (ISO-дата, `due_has_time=false` — срок без времени, как в quick-add):
 * поле `dueDate` сервер молча игнорирует, задача бы не перенеслась.
 *
 * @param {BacklogContext} ctx
 * @param {object} task
 */
export async function rescheduleTomorrow(ctx, task) {
  const { client, state, render } = ctx;
  if (!task || state.busy) {
    return null;
  }
  // Локальная дата «завтра» (без UTC-сдвига) — начало дня, ISO в UTC.
  const tomorrow = new Date();
  tomorrow.setDate(tomorrow.getDate() + 1);
  const tomorrowStart = new Date(tomorrow.getFullYear(), tomorrow.getMonth(), tomorrow.getDate(), 0, 0, 0, 0);
  const dueAt = tomorrowStart.toISOString();
  // Прежний срок в ISO (для undo) или null, если срока не было.
  const prevDueAt = task.dueAt ?? null;
  state.busy = true;
  const rollback = optimisticUpdate(state, task.id, { dueAt, dueHasTime: false });
  render();
  try {
    const saved = await client.patch(`/tasks/${task.id}`, { dueAt, dueHasTime: false });
    const index = state.tasks.findIndex((item) => item.id === task.id);
    if (index >= 0) {
      state.tasks[index] = saved;
    }
    state.cardError = null;
    ctx.data?.putTask?.(saved);
  } catch (error) {
    if (isRetryableError(error) && ctx.outbox) {
      await ctx.outbox.enqueueUpdate(task, { dueAt, dueHasTime: false }, { baseUpdatedAt: task.updatedAt });
      markPending(state, task.id);
      state.cardError = null;
    } else {
      rollback();
      state.cardError = error?.userMessage ?? error?.message ?? String(error);
      return null;
    }
  } finally {
    state.busy = false;
    render();
  }
  return { task, prevDueAt };
}

/**
 * Выполнить задачу по свайпу вправо: оптимистично меняем статус в списке,
 * при ошибке возвращаем прежнее состояние. Вибрация — на best-effort (не
 * роняет действие, если API Telegram/браузера её не даёт).
 *
 * @param {BacklogContext} ctx
 * @param {object} task
 * @returns {Promise<{task: object, prevStatus: string}|null>} откат для undo-тоста
 *   (или null, если действие не выполнялось).
 */
export async function doneTask(ctx, task) {
  const { client, state, render } = ctx;
  if (!task || task.status === 'done' || state.busy) {
    return null;
  }
  const prevStatus = task.status ?? 'todo';
  state.busy = true;
  const rollback = optimisticUpdate(state, task.id, { status: 'done' });
  // Тихая вибрация при подтверждении свайпа (Telegram/Android; иначе — тишина).
  try {
    if (typeof navigator !== 'undefined' && typeof navigator.vibrate === 'function') {
      navigator.vibrate(30);
    }
  } catch {
    // вибрация — best-effort
  }
  render();
  try {
    const saved = await client.patch(`/tasks/${task.id}/status`, { status: 'done' });
    const index = state.tasks.findIndex((item) => item.id === task.id);
    if (index >= 0) {
      state.tasks[index] = saved;
    }
    state.cardError = null;
    ctx.data?.putTask?.(saved);
  } catch (error) {
    if (isRetryableError(error) && ctx.outbox) {
      // Оффлайн (ТЗ §5.4): оптимистичная запись остаётся, операция status — в outbox.
      await ctx.outbox.enqueueStatus(task, 'done', { baseUpdatedAt: task.updatedAt });
      markPending(state, task.id);
      state.cardError = null;
    } else {
      rollback();
      state.cardError = error?.userMessage ?? error?.message ?? String(error);
      return null;
    }
  } finally {
    state.busy = false;
    render();
  }
  return { task, prevStatus };
}

/**
 *Undo свайпа «выполнено»: вернуть статус задаче исходным (обычный PATCH статуса).
 * Откат оптимистичный; при ошибке состояние откатывается.
 *
 * @param {BacklogContext} ctx
 * @param {object} task
 * @param {string} status исходный статус ('todo' | 'in_progress' | ...).
 */
export async function undoTaskStatus(ctx, task, status) {
  const { client, state, render } = ctx;
  if (!task || state.busy) {
    return;
  }
  state.busy = true;
  const rollback = optimisticUpdate(state, task.id, { status });
  render();
  try {
    const saved = await client.patch(`/tasks/${task.id}/status`, { status });
    const index = state.tasks.findIndex((item) => item.id === task.id);
    if (index >= 0) {
      state.tasks[index] = saved;
    }
    state.cardError = null;
    ctx.data?.putTask?.(saved);
  } catch (error) {
    if (isRetryableError(error) && ctx.outbox) {
      await ctx.outbox.enqueueStatus(task, status, { baseUpdatedAt: task.updatedAt });
      markPending(state, task.id);
      state.cardError = null;
    } else {
      rollback();
      state.cardError = error?.userMessage ?? error?.message ?? String(error);
    }
  } finally {
    state.busy = false;
    render();
  }
}

/**
 * Сменить приоритет задачи (меню действий). Оптимистично, с откатом.
 *
 * @param {BacklogContext} ctx
 * @param {object} task
 * @param {number} priority 0–3
 * @returns {Promise<{task: object, prevPriority: number}|null>} откат для undo-тоста.
 */
export async function setTaskPriority(ctx, task, priority) {
  const { client, state, render } = ctx;
  if (!task || state.busy) {
    return null;
  }
  const value = Number(priority);
  if (!Number.isInteger(value) || value < 0 || value > 3 || value === task.priority) {
    return null;
  }
  const prevPriority = task.priority ?? 3;
  state.busy = true;
  const rollback = optimisticUpdate(state, task.id, { priority: value });
  render();
  // Актуальный объект задачи после PATCH: undo-тост передаёт его в
  // undoTaskPriority, где guard «value === task.priority» сравнивает с
  // текущим приоритетом. Если вернуть исходный (устаревший) снимок задачи,
  // undo к прежнему приоритету сочтётся no-op'ом и PATCH не уйдёт.
  let saved = null;
  try {
    saved = await client.patch(`/tasks/${task.id}`, { priority: value });
    const index = state.tasks.findIndex((item) => item.id === task.id);
    if (index >= 0) {
      state.tasks[index] = saved;
    }
    state.cardError = null;
    ctx.data?.putTask?.(saved);
  } catch (error) {
    if (isRetryableError(error) && ctx.outbox) {
      // Оффлайн (ТЗ §5.4): оптимистичная запись остаётся, операция update — в outbox.
      await ctx.outbox.enqueueUpdate(task, { priority: value }, { baseUpdatedAt: task.updatedAt });
      markPending(state, task.id);
      state.cardError = null;
    } else {
      rollback();
      state.cardError = error?.userMessage ?? error?.message ?? String(error);
      return null;
    }
  } finally {
    state.busy = false;
    render();
  }
  return { task: saved ?? task, prevPriority };
}

/**
 * Удалить задачу с подтверждением (меню действий) — та же процедура, что и у
 * выбранной задачи, но без зависимости от `state.selected`.
 *
 * @param {BacklogContext} ctx
 * @param {object} task
 */
export async function removeTask(ctx, task) {
  const { client, state, render } = ctx;
  if (!task || state.busy) {
    return;
  }
  const confirmed = await confirmAction({
    title: 'Удалить задачу?',
    text: `«${task.title ?? ''}» исчезнет из списка и из календаря. Действие необратимо.`,
    confirmLabel: 'Удалить',
  });
  if (!confirmed) {
    return;
  }
  state.busy = true;
  const index = state.tasks.findIndex((item) => item.id === task.id);
  const original = index >= 0 ? state.tasks[index] : task;
  state.tasks.splice(index >= 0 ? index : 0, 1);
  render();
  try {
    await client.del(`/tasks/${task.id}`);
    state.cardError = null;
    ctx.data?.deleteTask?.(task.id);
  } catch (error) {
    if (isRetryableError(error) && ctx.outbox) {
      // Оффлайн (ТЗ §5.4): задача уже снята локально; операция delete — в outbox.
      await ctx.outbox.enqueueDelete(task, { baseUpdatedAt: task.updatedAt });
      state.cardError = null;
    } else {
      state.tasks.splice(index >= 0 ? index : 0, 0, original);
      state.cardError = error?.userMessage ?? error?.message ?? String(error);
    }
  } finally {
    state.busy = false;
    render();
  }
}
