// Чистая логика формы задачи (вынесена из конструктора — карта t_5c4354b1).
//
// Здесь только решения: как состояние формы превращается в данные запроса и как
// отказ сервера раскладывается по полям. Ни DOM, ни клиента API — проверяется
// юнит-тестами в Node.

import { composeDueAt, DEFAULT_PRIORITY, parseTags, validateForm } from './rules.js';

/** Ключи сервера (snake_case) → поля формы. */
const SERVER_FIELDS = { due_at: 'dueAt', remind_at: 'remindAt', start_at: 'startAt' };

/** Пустое состояние формы (и то, к чему возвращает `reset`). */
export function initialState() {
  return {
    title: '',
    description: '',
    dueDate: '',
    dueTime: '',
    startDate: '',
    priority: DEFAULT_PRIORITY,
    tags: '',
    busy: false,
    errors: {},
    serverError: null,
    created: null,
    createdOffline: false,
  };
}

/**
 * Проверить форму перед запросом.
 *
 * @param {object} state состояние формы.
 * @param {() => Date} now источник времени (испытания).
 * @returns {{valid: boolean, errors: object, payload: object|null}} результат.
 */
export function checkForm(state, now) {
  const dueAt = composeDueAt(state.dueDate, state.dueTime);
  const checked = validateForm(
    {
      title: state.title,
      description: state.description,
      dueAt,
      dueTime: state.dueTime,
      startAt: state.startDate || null,
      priority: state.priority,
      tags: parseTags(state.tags),
    },
    now(),
  );
  return { valid: checked.valid, errors: checked.errors, payload: checked.payload ?? null };
}

/**
 * Разложить отказ сервера (422 с картой «поле → причина») по полям формы.
 *
 * Причины приходят с серверными именами (`due_at`), а поля формы называются
 * `dueAt` — без перевода ошибка не покажется у нужного поля. Если карта пуста,
 * показываем общий блок, чтобы отказ не потерялся.
 *
 * @param {object|null} fields карта отказа от сервера.
 * @returns {{errors: object, serverError: object|null}} новое состояние ошибок.
 */
export function applyServerFields(fields) {
  const errors = {};
  for (const [name, reason] of Object.entries(fields ?? {})) {
    errors[SERVER_FIELDS[name] ?? name] = String(reason);
  }
  if (Object.keys(errors).length === 0) {
    return {
      errors,
      serverError: {
        status: 422,
        code: 'validation',
        message: 'Сервер отклонил поля задачи.',
        fields: fields ?? null,
      },
    };
  }
  return { errors, serverError: null };
}
