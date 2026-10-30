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
