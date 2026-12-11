//! Bottom-sheet редактирования задачи (0.3.0-4).
//!
//! По тапу на карточку открывается панель с названием, описанием, сроком
//! (дата + время + «без времени» из 0.3.1), стартом, приоритетом и статусом,
//! а также «Удалить». Все поля — чистый DOM-представление: валидацию и
//! отправку делает экран (`screens/backlog/flow.js`), сюда приходит только
//! подписка на изменения черновика и intent'ы.

import { el } from './dom.js';
import { errorBlock } from './states.js';

export const DEFAULT_PRIORITY = 1;
export const PRIORITY_MAX = 3;
export const TITLE_MIN_LEN = 3;
export const TITLE_MAX_LEN = 512;
export const DESCRIPTION_MAX_LEN = 10_000;

/** Локальная дата «YYYY-MM-DD» (не UTC — как в `formatFull`). */
export function toLocalDateString(date) {
  const year = date.getFullYear();
  const month = String(date.getMonth() + 1).padStart(2, '0');
  const day = String(date.getDate()).padStart(2, '0');
  return `${year}-${month}-${day}`;
}

/** Локальное время «HH:MM». */
export function toLocalTimeString(date) {
  const hours = String(date.getHours()).padStart(2, '0');
  const minutes = String(date.getMinutes()).padStart(2, '0');
  return `${hours}:${minutes}`;
}

/** Собрать черновик из задачи (все поля, которые правит экран). */
export function draftFromTask(task) {
  return {
    title: task.title ?? '',
    description: task.description ?? '',
    dueDate: task.dueAt ? toLocalDateString(new Date(task.dueAt)) : '',
    dueTime: task.dueAt && task.dueHasTime ? toLocalTimeString(new Date(task.dueAt)) : '',
    noTime: Boolean(task.dueAt) && !task.dueHasTime,
    startDate: task.startAt ? toLocalDateString(new Date(task.startAt)) : '',
    priority: Number.isInteger(task.priority) ? task.priority : DEFAULT_PRIORITY,
  };
}

/** Реальное время задачи из составного ввода (или `null`). */
function parseDateInput(date, time = '') {
  if (!date) return null;
  const parts = String(date).split('-').map((part) => Number.parseInt(part, 10));
  if (parts.length !== 3 || parts.some((part) => Number.isNaN(part))) return null;
  const [hours, minutes] = (String(time) || '00:00').split(':').map((part) => Number.parseInt(part, 10));
  const dateTime = new Date(
    parts[0], parts[1] - 1, parts[2],
    Number.isNaN(hours) ? 0 : hours,
    Number.isNaN(minutes) ? 0 : minutes,
    0, 0,
  );
  return Number.isNaN(dateTime.getTime()) ? null : dateTime;
}

/**
 * Валидация черновика — как в домене (title 3..512, start_at ≤ due_at).
 *
 * @returns {{valid: boolean, errors: Object<string, string>, payload: object|null}}
 * payload — тело PATCH: `null` у поля означает «очистить».
 */
export function checkEditDraft(draft, now = new Date()) {
  const errors = {};
  const title = String(draft.title ?? '').trim();
  if (title.length < TITLE_MIN_LEN) {
    errors.title = `Название короче ${TITLE_MIN_LEN} символов.`;
  } else if (title.length > TITLE_MAX_LEN) {
    errors.title = `Название длиннее ${TITLE_MAX_LEN} символов.`;
  }

  const description = String(draft.description ?? '').trim();
  if (description.length > DESCRIPTION_MAX_LEN) {
    errors.description = `Описание длиннее ${DESCRIPTION_MAX_LEN} символов.`;
  }

  const startAt = parseDateInput(draft.startDate);
  if (draft.startDate && !startAt) errors.startAt = 'Не удалось разобрать дату начала.';
  const dueAt = parseDateInput(draft.dueDate, draft.dueTime);
  if (draft.dueDate && !dueAt) {
    errors.dueAt = 'Не удалось разобрать срок.';
  } else if (dueAt && dueAt.getTime() < now.getTime() - 24 * 3_600_000) {
    errors.dueAt = 'Срок не должен быть раньше чем за 24 часа назад.';
  } else if (dueAt && dueAt.getTime() > now.getTime() + 3650 * 86_400_000) {
    errors.dueAt = 'Срок отдален более чем на 10 лет.';
  }

  if (startAt && dueAt && startAt.getTime() > dueAt.getTime()) {
    errors.startAt = 'Дата начала не раньше срока.';
  }

  if (Object.keys(errors).length > 0) {
    return { valid: false, errors, payload: null };
  }

  const payload = { title, description: description || null };
  if (dueAt) {
    payload.dueAt = dueAt.toISOString();
    payload.dueHasTime = Boolean(draft.dueTime && !draft.noTime);
  } else {
    payload.dueAt = null;
  }
  if (startAt) {
    payload.startAt = startAt.toISOString();
  } else {
    payload.startAt = null;
  }
  payload.priority = Number(draft.priority);
  return { valid: true, errors: {}, payload };
}

/**
 * Собрать нижний лист «Редактировать».
 *
 * @param {object} options
 * @param {object} options.task задача, которую редактируют.
 * @param {object} options.draft черновик из `draftFromTask`/`checkEditDraft`.
 * @param {boolean} [options.saving] идут дозапросы.
 * @param {string|null} [options.errorMessage] общая ошибка действия.
 * @param {Object<string, string>} [options.fieldErrors] ошибки по полям.
 * @param {() => void} [options.onClose] закрыть лист (крестик/клик по затемнению).
 * @param {(draft: object) => void} [options.onSave] «Сохранить».
 * @param {(status: string) => void} [options.onStatus] смена статуса.
 * @param {() => void} [options.onDelete] удалить задачу (подтверждение — на экране).
 * @param {(draft: object) => void} [options.onDraftChange] черновик изменился.
 * @returns {HTMLElement}
 */
export function createTaskEditSheet({
  task,
  draft,
  saving = false,
  errorMessage = null,
  fieldErrors = {},
  onClose,
  onSave,
  onStatus,
  onDelete,
  onDraftChange,
}) {
  const values = { ...draft };

  function setField(name, value) {
    values[name] = value;
    onDraftChange?.({ ...values });
  }

  const close = () => onClose?.();

  function fieldError(name) {
    const text = fieldErrors[name];
    return text
      ? el('p', { className: 'sheet-field-error', text, attrs: { role: 'alert' } })
      : null;
  }

  const titleInput = el('input', {
    className: 'sheet-input',
    attrs: { type: 'text', name: 'title', placeholder: 'Название', value: values.title || '' },
    on: { input: (event) => setField('title', event.target.value) },
  });

  const descriptionInput = el('textarea', {
    className: 'sheet-input sheet-textarea',
    attrs: { name: 'description', rows: 3, placeholder: 'Описание' },
    on: { input: (event) => setField('description', event.target.value) },
  });
  descriptionInput.value = values.description || '';

  const dueInput = el('input', {
    className: 'sheet-input',
    attrs: { type: 'date', name: 'dueDate', value: values.dueDate || '' },
    on: { input: (event) => setField('dueDate', event.target.value) },
  });

  const timeInput = el('input', {
    className: 'sheet-input sheet-input-time',
    attrs: { type: 'time', name: 'dueTime', value: values.dueTime || '' },
    on: { input: (event) => setField('dueTime', event.target.value) },
  });

  const noTimeCheckbox = el('input', {
    className: 'sheet-checkbox',
    attrs: { type: 'checkbox', name: 'noTime' },
    on: {
      change: (event) => {
        setField('noTime', event.target.checked);
        if (event.target.checked) setField('dueTime', '');
      },
    },
  });
  noTimeCheckbox.checked = Boolean(values.noTime);

  const startInput = el('input', {
    className: 'sheet-input',
    attrs: { type: 'date', name: 'startDate', value: values.startDate || '' },
    on: { input: (event) => setField('startDate', event.target.value) },
  });

  // Приоритет — 4 кнопки P0..P3.
  const priorityRow = el('div', {
    className: 'sheet-segmented',
    attrs: { role: 'group', 'aria-label': 'Приоритет' },
    children: [0, 1, 2, 3].map((priority) =>
      el('button', {
        className: `sheet-segment${values.priority === priority ? ' selected' : ''}`,
        text: `P${priority}`,
        attrs: { type: 'button', 'aria-pressed': values.priority === priority ? 'true' : 'false' },
        on: { click: () => setField('priority', priority) },
      }),
    ),
  });

  // Статус: только разрешённые переходы (зеркало домена — как в statuses.js).
  const statusButtons = statusButtonsFor(task.status).map((choice) =>
    el('button', {
      className: 'button button-status',
      text: choice.label,
      attrs: { type: 'button', disabled: saving ? 'disabled' : null, 'data-status': choice.status },
      on: { click: () => onStatus?.(choice.status) },
    }),
  );

  const errorBlockEl = errorMessage
    ? errorBlock({ userMessage: errorMessage }, { title: 'Не удалось сохранить' })
    : positionErrors(fieldErrors);

  const sheet = el('div', {
    className: 'sheet sheet-edit',
    attrs: { role: 'dialog', 'aria-modal': 'true', 'aria-label': 'Редактировать задачу' },
    children: [
      el('div', { className: 'sheet-bar' }),
      el('div', {
        className: 'sheet-head',
        children: [
          el('h2', { className: 'sheet-title', text: 'Редактировать' }),
          el('button', {
            className: 'sheet-close',
            text: '×',
            attrs: { type: 'button', 'aria-label': 'Закрыть' },
            on: { click: close },
          }),
        ],
      }),
      el('div', {
        className: 'sheet-body',
        children: [
          el('label', {
            className: 'sheet-field',
            children: [
              el('span', { className: 'sheet-field-label', text: 'Название' }),
              titleInput,
              fieldError('title'),
            ],
          }),
          el('label', {
            className: 'sheet-field',
            children: [
              el('span', { className: 'sheet-field-label', text: 'Описание' }),
              descriptionInput,
              fieldError('description'),
            ],
          }),
          el('div', {
            className: 'sheet-field',
            children: [
              el('span', { className: 'sheet-field-label', text: 'Срок' }),
              el('div', {
                className: 'sheet-due-row',
                children: [
                  dueInput,
                  noTimeCheckboxWrapper(noTimeCheckbox),
                  ...(values.noTime ? [] : [timeInput]),
                ],
              }),
              fieldError('dueAt'),
            ],
          }),
          el('label', {
            className: 'sheet-field',
            children: [
              el('span', { className: 'sheet-field-label', text: 'Начало' }),
              startInput,
              fieldError('startAt'),
            ],
          }),
          el('div', {
            className: 'sheet-field',
            children: [
              el('span', { className: 'sheet-field-label', text: 'Приоритет' }),
              priorityRow,
              fieldError('priority'),
            ],
          }),
          task.tags?.length
            ? el('div', {
                className: 'sheet-tags',
                children: [
                  el('span', { className: 'sheet-field-label', text: 'Теги' }),
                  el('span', {
                    className: 'sheet-tags-list',
                    text: task.tags.map((tag) => `#${tag}`).join(' '),
                  }),
                ],
              })
            : null,
          errorBlockEl,
          el('div', {
            className: 'sheet-actions',
            children: [
              el('button', {
                className: 'button button-primary',
                text: saving ? 'Сохраняю…' : 'Сохранить',
                attrs: { type: 'button', disabled: saving ? 'disabled' : null },
                on: { click: () => onSave?.({ ...values }) },
              }),
              el('button', {
                className: 'button button-danger',
                text: 'Удалить',
                attrs: { type: 'button', disabled: saving ? 'disabled' : null },
                on: { click: () => onDelete?.() },
              }),
            ],
          }),
          statusButtons.length
            ? el('div', {
                className: 'sheet-status-row',
                children: [
                  el('span', { className: 'sheet-field-label', text: 'Статус' }),
                  el('div', { className: 'button-row', children: statusButtons }),
                ],
              })
            : null,
        ],
      }),
    ],
  });

  const mask = el('div', {
    className: 'sheet-mask open',
    children: [sheet],
    on: {
      click: (event) => {
        if (event.target === mask) close();
      },
    },
  });

  return mask;
}

// ===== Внутренние помощники =====

function noTimeCheckboxWrapper(checkbox) {
  return el('label', {
    className: 'sheet-checkbox-row',
    children: [checkbox, el('span', { className: 'sheet-checkbox-label', text: 'без времени' })],
  });
}

function positionErrors(fieldErrors) {
  const entries = Object.entries(fieldErrors ?? {});
  if (entries.length === 0) return null;
  return el('div', {
    className: 'sheet-field-error-block',
    attrs: { role: 'alert' },
    children: entries.map(([name, message]) =>
      el('p', { className: 'sheet-field-error', text: `${name}: ${message}` }),
    ),
  });
}

/** Кнопки статуса по доменному зеркалу (тот же набор, что в card). */
function statusButtonsFor(status) {
  // Импорт — локальный, чтобы не тянуть циклически.
  const labels = { backlog: 'Беклог', todo: 'К выполнению', doing: 'В работу', done: 'Выполнено', canceled: 'Отменено' };
  const rank = { backlog: 0, todo: 1, doing: 2, done: 3 };
  const allowed = (from, to) => {
    if (from === to) return false;
    if (['backlog', 'todo', 'doing'].includes(from) && to === 'canceled') return true;
    if (from === 'canceled' && to === 'backlog') return true;
    if (from === 'done' && to === 'todo') return true;
    const rankFrom = rank[from];
    const rankTo = rank[to];
    if (rankFrom === undefined || rankTo === undefined) return false;
    return rankTo > rankFrom;
  };
  return ['backlog', 'todo', 'doing', 'done', 'canceled']
    .filter((candidate) => candidate !== status && allowed(status, candidate))
    .map((candidate) => ({ status: candidate, label: labels[candidate] ?? candidate }));
}
