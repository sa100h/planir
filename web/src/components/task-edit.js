//! Экран редактирования задачи (0.4.1).
//!
//! Полноэкранный экран (не нижний лист и не «окно в окне»): шапка с кнопкой
//! «назад», прокручиваемое тело и прилипающая нижняя панель действий с
//! safe-area. Текущее поведение (`.sheet-edit`) убирает эффект вложенной
//! модальной панели: никаких затемняющих масков, анимаций и скейлов — экран
//! как у любого другого (заголовок + тело + низ экрана).
//!
//! Все поля — чистый DOM-представление: валидацию и отправку делает экран
//! (`screens/backlog/flow.js`), сюда приходит только подписка на изменения
//! черновика и intent'ы. Категории (теги) редактируются через чекбоксы
//! справочника `GET /categories`: выбранные значения уходят в `PATCH`.

import { el } from './dom.js';
import { cleanTags, createTagsField } from './task-edit-tags.js';
import { createEditInputs, noTimeCheckboxWrapper } from './task-edit-inputs.js';
import { renderIcon } from './icons.js';
import { errorBlock } from './states.js';
import { statusChoices } from './statuses.js';

export const DEFAULT_PRIORITY = 1;
export const PRIORITY_MAX = 3;
export const TITLE_MIN_LEN = 3;
export const TITLE_MAX_LEN = 512;
export const DESCRIPTION_MAX_LEN = 10_000;

/** Лимит тегов и их длины — зеркало домена (`src/tasks/domain.rs`, `TAGS_MAX_*`). */
export const TAGS_MAX_COUNT = 20;
export const TAG_MAX_LEN = 50;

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

/** Очистить массив тегов: только строки, непустые, без дублей. */
export { cleanTags } from './task-edit-tags.js';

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
    tags: cleanTags(task.tags),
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
 * Валидация черновика — как в домене (title 3..512, start_at ≤ due_at,
 * tags: ≤20, каждый 1..50).
 *
 * @returns {{valid: boolean, errors: Object<string, string>, payload: object|null}}
 * payload — тело PATCH: `null` у поля означает «очистить».
 */
export function checkEditDraft(draft, now = new Date()) {
  const errors = {};
  const title = String(draft.title ?? '').trim();
  if (title.length < TITLE_MIN_LEN || title.length > TITLE_MAX_LEN) {
    errors.title = `Заголовок должен быть от ${TITLE_MIN_LEN} до ${TITLE_MAX_LEN} символов.`;
  }

  const description = String(draft.description ?? '').trim();
  if (description.length > DESCRIPTION_MAX_LEN) {
    errors.description = `Описание не должно превышать ${DESCRIPTION_MAX_LEN} символов.`;
  }

  const startAt = parseDateInput(draft.startDate);
  if (draft.startDate && !startAt) errors.startAt = 'Не удалось разобрать дату начала.';
  const dueAt = parseDateInput(draft.dueDate, draft.dueTime);
  if (draft.dueDate && !dueAt) {
    errors.dueAt = 'Не удалось разобрать срок.';
  } else if (dueAt && dueAt.getTime() > now.getTime() + 3650 * 86_400_000) {
    errors.dueAt = 'Срок отдален более чем на 10 лет.';
  }

  if (startAt && dueAt && startAt.getTime() > dueAt.getTime()) {
    errors.startAt = 'Дата начала не раньше срока.';
  }

  const tags = cleanTags(draft.tags);
  if (tags.length > TAGS_MAX_COUNT) {
    errors.tags = `Не больше ${TAGS_MAX_COUNT} категорий.`;
  } else {
    for (const tag of tags) {
      if (tag.length > TAG_MAX_LEN) {
        errors.tags = `Название категории не должно превышать ${TAG_MAX_LEN} символов.`;
        break;
      }
    }
  }

  if (Object.keys(errors).length > 0) {
    return { valid: false, errors, payload: null };
  }

  const payload = { title, description: description || null, tags };
  if (draft.dueDate || dueAt) {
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
 * Собрать экран редактирования задачи.
 *
 * @param {object} options
 * @param {object} options.task задача, которую редактируют.
 * @param {object} options.draft черновик из `draftFromTask`/`checkEditDraft`.
 * @param {Array<{id: string, name: string}>} [options.categories] категории
 *   справочника `GET /categories` (человекочитаемые имена). Теги задачи без
 *   категории в справочнике показываются тоже — чтобы их можно было снять.
 * @param {boolean} [options.saving] идут дозапросы.
 * @param {string|null} [options.errorMessage] общая ошибка действия.
 * @param {Object<string, string>} [options.fieldErrors] ошибки по полям.
 * @param {() => void} [options.onClose] закрыть экран («назад»/«Отмена»).
 * @param {(draft: object) => void} [options.onSave] «Сохранить».
 * @param {(status: string) => void} [options.onStatus] смена статуса.
 * @param {() => void} [options.onDelete] удалить задачу (подтверждение — на экране).
 * @param {(draft: object) => void} [options.onDraftChange] черновик изменился.
 * @returns {HTMLElement}
 */
export function createTaskEditSheet({
  task,
  draft,
  categories = [],
  saving = false,
  errorMessage = null,
  fieldErrors = {},
  onClose,
  onSave,
  onStatus,
  onDelete,
  onDraftChange,
}) {
  const values = { ...draft, tags: cleanTags(draft.tags) };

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

  const {
    titleInput,
    descriptionInput,
    dueInput,
    timeInput,
    noTimeCheckbox,
    startInput,
    priorityRow,
  } = createEditInputs({ values, setField });

  // Статус: только разрешённые переходы (зеркало домена — как в statuses.js).
  const statusButtons = statusChoices(task.status).map((choice) =>
    el('button', {
      className: 'button button-status',
      text: choice.label,
      attrs: { type: 'button', disabled: saving ? 'disabled' : null, 'data-status': choice.status },
      on: { click: () => onStatus?.(choice.status) },
    }),
  );

  const tagsField = createTagsField({ values, setField, categories, fieldError });

  const errorBlockEl = errorMessage
    ? errorBlock({ userMessage: errorMessage }, { title: 'Не удалось сохранить' })
    : null;

  const screen = el('div', {
    className: 'edit-screen sheet-edit',
    attrs: { role: 'dialog', 'aria-modal': 'true', 'aria-label': 'Редактировать задачу' },
    children: [
      el('header', {
        className: 'edit-head',
        children: [
          el('button', {
            className: 'sheet-close',
            attrs: { type: 'button', 'aria-label': 'Назад' },
            on: { click: close },
            children: [renderIcon('cross')],
          }),
          el('h2', { className: 'sheet-title', text: 'Редактировать' }),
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
          tagsField,
          errorBlockEl,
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
      el('div', {
        className: 'edit-actions',
        children: [
          el('div', {
            className: 'edit-actions-row',
            children: [
              el('button', {
                className: 'button button-ghost',
                text: 'Отмена',
                attrs: { type: 'button' },
                on: { click: close },
              }),
              el('button', {
                className: 'button button-primary',
                text: saving ? 'Сохраняю…' : 'Сохранить',
                attrs: { type: 'button', disabled: saving ? 'disabled' : null },
                on: { click: () => onSave?.({ ...values }) },
              }),
            ],
          }),
          el('button', {
            className: 'button button-danger edit-delete',
            text: 'Удалить',
            attrs: { type: 'button', disabled: saving ? 'disabled' : null },
            on: { click: () => onDelete?.() },
          }),
        ],
      }),
    ],
  });

  return screen;
}
