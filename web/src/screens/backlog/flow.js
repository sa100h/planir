// Поток экрана «Задачи» (вынесен из конструктора — карта t_5c4354b1).
//
// Шаги объявлены на уровне модуля: загрузка страницы, смена статуса, удаление.
// Конструктор в `index.js` только связывает их с состоянием и разметкой.

import { confirmAction } from '../../components/confirm.js';
import { applyLoadError, applyPage, pageQuery } from './logic.js';

/**
 * @typedef {object} BacklogContext
 * @property {object} client клиент API.
 * @property {object} state состояние экрана.
 * @property {() => void} render перерисовать.
 */

/**
 * Загрузить страницу задач.
 *
 * @param {BacklogContext} ctx
 * @param {{reset: boolean}} options `reset` — заменить список, иначе дописать.
 */
export async function loadPage(ctx, { reset }) {
  const { client, state, render } = ctx;
  state.loading = true;
  state.error = null;
  if (reset) {
    state.cursor = null;
  }
  render();
  try {
    const page = await client.get('/tasks', { query: pageQuery(state.filters, state.cursor) });
    Object.assign(state, applyPage(state, page, reset));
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
    render();
  }
}

/** Сменить статус выбранной задачи и перечитать список. */
export async function changeSelectedStatus(ctx, status) {
  const { client, state, render } = ctx;
  const task = state.selected;
  if (!task || state.busy) {
    return;
  }
  state.busy = true;
  state.cardError = null;
  render();
  try {
    state.selected = await client.patch(`/tasks/${task.id}/status`, { status });
    await loadPage(ctx, { reset: true });
  } catch (error) {
    state.cardError = error;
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
  render();
  try {
    await client.del(`/tasks/${task.id}`);
    state.selected = null;
    await loadPage(ctx, { reset: true });
  } catch (error) {
    state.cardError = error;
  } finally {
    state.busy = false;
    render();
  }
}
