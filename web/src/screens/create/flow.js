// Поток формы задачи (вынесен из конструктора — карта t_5c4354b1).
//
// Один шаг — одна функция верхнего уровня: `submitForm` проверяет, отправляет и
// разбирает отказ. Конструктор в `index.js` только связывает её с состоянием.

import { applyServerFields, checkForm } from './logic.js';

/**
 * Отправить форму задачи.
 *
 * @param {{client: object, state: object, render: () => void, now: () => Date}} ctx
 *   контекст: клиент API, состояние формы, перерисовка, источник времени.
 * @returns {Promise<void>}
 */
export async function submitForm(ctx) {
  const { client, state, render, now } = ctx;
  if (state.busy) {
    return;
  }
  state.serverError = null;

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
  } catch (error) {
    // 422 означает «сервер не согласен с полями» — причины раскладываем по
    // полям. Всё остальное (сеть, 401, 500) показываем общим блоком.
    if (error.status === 422 && error.fields) {
      const applied = applyServerFields(error.fields);
      state.errors = applied.errors;
      state.serverError = applied.serverError;
    } else {
      state.serverError = error;
    }
  } finally {
    state.busy = false;
    render();
  }
}
