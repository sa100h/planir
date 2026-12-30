// Поток формы задачи (вынесен из конструктора — карта t_5c4354b1).
//
// Один шаг — одна функция верхнего уровня: `submitForm` проверяет, отправляет и
// разбирает отказ. Конструктор в `index.js` только связывает её с состоянием.

import { applyServerFields, checkForm } from './logic.js';
import { isRetryableError } from '../../offline/outbox.js';

/**
 * Отправить форму задачи.
 *
 * @param {{client: object, state: object, render: () => void, now: () => Date}} ctx
 *   контекст: клиент API, состояние формы, перерисовка, источник времени.
 * @returns {Promise<void>}
 */
export async function submitForm(ctx) {
  const { client, state, render, now, outbox = null, data = null } = ctx;
  if (state.busy) {
    return;
  }
  state.serverError = null;
  state.createdOffline = false;

  const checked = checkForm(state, now);
  state.errors = checked.errors;
  if (!checked.valid) {
    render();
    return;
  }

  state.busy = true;
  render();
  try {
    state.created = await client.post('/tasks', checked.payload);
    state.createdOffline = false;
    // Офлайн-кэш: созданная задача — в кэш (0.7.17). Иначе при следующем
    // холодном старте её не будет в кэше до первого ответного запроса.
    data?.putTask?.(state.created);
  } catch (error) {
    // 422 означает «сервер не согласен с полями» — причины раскладываем по
    // полям. Сетевые/5xx — задача создаётся локально и уходит на сервер
    // офлайн-очередью (ТЗ §5.4). Всё остальное (сеть не в сети-синхронно,
    // 401, 500) показываем общим блоком.
    if (error.status === 422 && error.fields) {
      const applied = applyServerFields(error.fields);
      state.errors = applied.errors;
      state.serverError = applied.serverError;
    } else if (outbox && isRetryableError(error)) {
      const id = generateTaskId();
      const payload = { ...checked.payload, id };
      const local = await outbox.enqueueCreate({ id, payload });
      state.created = local;
      state.createdOffline = true;
    } else {
      state.serverError = error;
    }
  } finally {
    state.busy = false;
    render();
  }
}

/** id задачи: crypto.randomUUID (нельзя генерировать вручную — ТЗ §5.4). */
function generateTaskId() {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  return `task-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
}
