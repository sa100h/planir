// Чистая логика формы задачи (вынесена из конструктора — карта t_5c4354b1).
//
// Здесь только решения: как состояние формы превращается в данные запроса и как
// отказ сервера раскладывается по полям. Ни DOM, ни клиента API — проверяется
// юнит-тестами в Node.

import { composeDueAt, parseTags, validateForm } from './rules.js';
import { priorityFromAxes } from '../../lib/user-priorities.js';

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
    startTime: '',
    // Две оси: position 0 = «срочно», position 1 = «важно».
    axis: { 0: false, 1: true },
    // Справочник категорий из GET /api/v1/priorities (null — дефолты, без id).
    priorities: null,
    // Справочник тегов из GET /api/v1/categories и выбранные теги (мультивыбор).
    categories: [],
    selectedTags: [],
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
  const axis = state.axis ?? { 0: false, 1: true };
  const priority = priorityFromAxes({ a: Boolean(axis[0]), b: Boolean(axis[1]) });
  const selected = Array.isArray(state.selectedTags) ? state.selectedTags : [];
  const typed = parseTags(state.tags);
  const tags = [...new Set([...selected, ...typed])];
  const checked = validateForm(
    {
      title: state.title,
      description: state.description,
      dueAt,
      dueTime: state.dueTime,
      startAt: state.startDate || null,
      startTime: state.startTime ?? '',
      priority,
      tags,
    },
    now(),
  );
  if (!checked.valid) {
    return { valid: false, errors: checked.errors, payload: null };
  }
  const payload = { ...checked.payload, priority };
  if (Array.isArray(state.priorities)) {
    const axes = [];
    for (const position of [0, 1]) {
      const cat = state.priorities.find((c) => c?.position === position);
      if (!cat || !cat.id) continue;
      axes.push({ categoryId: cat.id, isSet: Boolean(axis[position]) });
    }
    if (axes.length > 0) {
      payload.priorities = axes;
    }
  }
  return { valid: true, errors: {}, payload };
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
