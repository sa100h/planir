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
import { renderIcon } from './icons.js';
import { errorBlock } from './states.js';
import { statusChoices } from './statuses.js';
import { createTagsDropdown } from './tags-dropdown.js';
import { priorityFromAxes, DEFAULT_PRIORITIES } from '../lib/user-priorities.js';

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
export function cleanTags(tags) {
  if (!Array.isArray(tags)) return [];
  const seen = new Set();
  const out = [];
  for (const tag of tags) {
    if (typeof tag !== 'string') continue;
    const name = tag.trim();
    if (!name || seen.has(name)) continue;
    seen.add(name);
    out.push(name);
  }
  return out;
}

/**
 * Собрать черновик из задачи (все поля, которые правит экран).
 *
 * @param {object} task задача.
 * @param {Array|null} [priorities] две категории (из GET /priorities) — для
 *   разрешения `task.priorities` в per-position значения.
 */
export function draftFromTask(task, priorities = null) {
  const axisValues = resolveAxisValues(task, priorities);
  return {
    title: task.title ?? '',
    description: task.description ?? '',
    dueDate: task.dueAt ? toLocalDateString(new Date(task.dueAt)) : '',
    dueTime: task.dueAt && task.dueHasTime ? toLocalTimeString(new Date(task.dueAt)) : '',
    noTime: Boolean(task.dueAt) && !task.dueHasTime,
    startDate: task.startAt ? toLocalDateString(new Date(task.startAt)) : '',
    startTime: task.startAt && task.startHasTime ? toLocalTimeString(new Date(task.startAt)) : '',
    priority: Number.isInteger(task.priority) ? task.priority : DEFAULT_PRIORITY,
    priorities: axisValues,
    tags: cleanTags(task.tags),
    recurrenceRule: task.recurrenceRule ?? '',
    recurrenceMode: task.recurrenceMode ?? 'on_due',
  };
}

/**
 * Разрешить значения осей задачи: `{0: bool, 1: bool}`.
 *
 * Источник — `task.priorities` (массив `{categoryId, isSet}`), привязанный к
 * стабильным id категорий. Если нет значений — legacy `task.priority` (0..3):
 * 0→{0:true,1:true}, 1→{0:false,1:true}, 2→{0:true,1:false}, 3→{0:false,1:false}.
 * Если и legacy нет — дефолт {0:false, 1:false}.
 */
export function resolveAxisValues(task, priorities = null) {
  const values = Array.isArray(task?.priorities) ? task.priorities : null;
  if (values && values.length > 0) {
    const result = { 0: false, 1: false };
    let resolved = 0;
    for (const value of values) {
      if (!value || typeof value !== 'object') continue;
      let position = null;
      if (Number.isInteger(value.position)) {
        position = value.position;
      } else {
        position = categoryPosition(priorities, value.categoryId);
      }
      if (position === 0 || position === 1) {
        result[position] = Boolean(value.isSet);
        resolved += 1;
      }
    }
    if (resolved > 0) {
      return result;
    }
  }
  const legacy = Number(task?.priority);
  if (legacy === 0) return { 0: true, 1: true };
  if (legacy === 1) return { 0: false, 1: true };
  if (legacy === 2) return { 0: true, 1: false };
  if (legacy === 3) return { 0: false, 1: false };
  return { 0: false, 1: false };
}

function categoryPosition(priorities, categoryId) {
  if (!Array.isArray(priorities) || !categoryId) return null;
  const cat = priorities.find((c) => c?.id === categoryId);
  return cat && Number.isInteger(cat.position) ? cat.position : null;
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
export function checkEditDraft(draft, now = new Date(), prioritiesList = null) {
  const errors = {};
  const title = String(draft.title ?? '').trim();
  if (title.length < TITLE_MIN_LEN || title.length > TITLE_MAX_LEN) {
    errors.title = `Заголовок должен быть от ${TITLE_MIN_LEN} до ${TITLE_MAX_LEN} символов.`;
  }

  const description = String(draft.description ?? '').trim();
  if (description.length > DESCRIPTION_MAX_LEN) {
    errors.description = `Описание не должно превышать ${DESCRIPTION_MAX_LEN} символов.`;
  }

  const startAt = parseDateInput(draft.startDate, draft.startTime);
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
    errors.tags = `Не больше ${TAGS_MAX_COUNT} тегов.`;
  } else {
    for (const tag of tags) {
      if (tag.length > TAG_MAX_LEN) {
        errors.tags = `Тег длиннее ${TAG_MAX_LEN} символов.`;
        break;
      }
    }
  }

  if (Object.keys(errors).length > 0) {
    return { valid: false, errors, payload: null };
  }

  const payload = { title, description: description || null, tags };
  const rule = String(draft.recurrenceRule ?? '').trim();
  payload.recurrenceRule = rule || null;
  if (rule) {
    payload.recurrenceMode = draft.recurrenceMode === 'on_complete' ? 'on_complete' : 'on_due';
  }
  if (draft.dueDate || dueAt) {
    payload.dueAt = dueAt.toISOString();
    payload.dueHasTime = Boolean(draft.dueTime && !draft.noTime);
  } else {
    payload.dueAt = null;
  }
  if (startAt) {
    payload.startAt = startAt.toISOString();
    payload.startHasTime = Boolean(String(draft.startTime ?? '').trim());
  } else {
    payload.startAt = null;
  }
  // Значения осей — сериализуются в {categoryId, isSet} для бэкенда (0.7.3),
  // а priority выводится из них же (не из legacy-поля).
  const rawAxes = draft.priorities && typeof draft.priorities === 'object' ? draft.priorities : null;
  if (rawAxes) {
    const axisValues = {
      a: Boolean(rawAxes[0]),
      b: Boolean(rawAxes[1]),
    };
    const derived = priorityFromAxes(axisValues);
    payload.priority = derived ?? Number(draft.priority);
    const axes = [];
    for (const position of [0, 1]) {
      const cat = Array.isArray(prioritiesList) ? prioritiesList.find((c) => c?.position === position) : null;
      if (!cat) continue;
      axes.push({ categoryId: cat.id, isSet: Boolean(rawAxes[position]) });
    }
    if (axes.length > 0) {
      payload.priorities = axes;
    }
  } else {
    payload.priority = Number(draft.priority);
  }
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
 * @param {Array<{id: string, position: number, name: string, negativeName: string, isActive: boolean}>|null} [options.priorities]
 *   две категории приоритетов (из `GET /priorities`) — для переключателей
 *   значений задач (0.7.3). Если не переданы — показывается legacy-приоритет.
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
  priorities = null,
  saving = false,
  errorMessage = null,
  fieldErrors = {},
  subtasks = null,
  subtasksLoading = false,
  onClose,
  onSave,
  onStatus,
  onDelete,
  onDraftChange,
  onSubtaskToggle,
  onSubtaskAdd,
  onSubtaskDelete,
  onSubtaskMove,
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
        if (timeInput.style) {
          timeInput.style.display = event.target.checked ? 'none' : '';
        }
      },
    },
  });
  noTimeCheckbox.checked = Boolean(values.noTime);

  const startInput = el('input', {
    className: 'sheet-input',
    attrs: { type: 'date', name: 'startDate', value: values.startDate || '' },
    on: { input: (event) => setField('startDate', event.target.value) },
  });

  const startTimeInput = el('input', {
    className: 'sheet-input sheet-input-time',
    attrs: { type: 'time', name: 'startTime', value: values.startTime || '' },
    on: { input: (event) => setField('startTime', event.target.value) },
  });

  // ── 0.8.0: повтор и чек-лист ──────────────────────────────────────────────
  const RECURRENCE_CHOICES = [
    { value: '', label: 'Нет' },
    { value: 'daily', label: 'Каждый день' },
    { value: 'weekdays', label: 'По будням' },
    { value: 'weekly', label: 'Каждую неделю' },
    { value: 'monthly', label: 'Каждый месяц' },
    { value: 'yearly', label: 'Каждый год' },
    { value: 'custom', label: 'Свой интервал' },
  ];
  const rawRule = String(values.recurrenceRule || '');
  const isCustomRule = rawRule.startsWith('every:');
  let selectRule = rawRule;
  if (rawRule.startsWith('weekly:')) selectRule = 'weekly';
  else if (rawRule.startsWith('monthly:')) selectRule = 'monthly';
  else if (isCustomRule) selectRule = 'custom';
  const customParts = rawRule.split(':');
  const customN = isCustomRule ? (customParts[1] || '2') : '2';
  const customUnit = isCustomRule ? (customParts[2] === 'weeks' ? 'weeks' : 'days') : 'days';

  const recurrenceSelect = el('select', {
    className: 'sheet-input sheet-select',
    attrs: { name: 'recurrenceRule', 'aria-label': 'Повтор' },
    on: {
      change: (event) => {
        const next = event.target.value;
        setField('recurrenceRule', next === 'custom' ? `every:${customN}:${customUnit}` : next);
      },
    },
    children: RECURRENCE_CHOICES.map((choice) => {
      const option = el('option', { text: choice.label, attrs: { value: choice.value } });
      if (choice.value === selectRule) option.selected = true;
      return option;
    }),
  });

  const customEveryInput = el('input', {
    className: 'sheet-input sheet-input-narrow',
    attrs: { type: 'number', name: 'recurrenceEvery', min: '1', max: '365', value: customN, 'aria-label': 'Интервал, число' },
    on: {
      input: (event) => {
        const n = Math.max(1, Math.min(365, Number.parseInt(event.target.value, 10) || 1));
        setField('recurrenceRule', `every:${n}:${customUnit}`);
      },
    },
  });

  const customUnitSelect = el('select', {
    className: 'sheet-input sheet-input-narrow',
    attrs: { name: 'recurrenceUnit', 'aria-label': 'Интервал, единица' },
    on: {
      change: (event) => {
        const n = Math.max(1, Math.min(365, Number.parseInt(customEveryInput.value, 10) || 1));
        setField('recurrenceRule', `every:${n}:${event.target.value}`);
      },
    },
    children: [
      (() => { const o = el('option', { text: 'дн.', attrs: { value: 'days' } }); if (customUnit === 'days') o.selected = true; return o; })(),
      (() => { const o = el('option', { text: 'нед.', attrs: { value: 'weeks' } }); if (customUnit === 'weeks') o.selected = true; return o; })(),
    ],
  });

  const recurrenceModeRow = rawRule
    ? el('div', {
        className: 'sheet-seg-row',
        attrs: { role: 'group', 'aria-label': 'Считать повтор от' },
        children: [
          el('button', {
            className: `sheet-seg-btn${(values.recurrenceMode ?? 'on_due') === 'on_due' ? ' active' : ''}`,
            text: 'От срока',
            attrs: { type: 'button', 'data-mode': 'on_due', 'aria-pressed': (values.recurrenceMode ?? 'on_due') === 'on_due' ? 'true' : 'false' },
            on: { click: () => setField('recurrenceMode', 'on_due') },
          }),
          el('button', {
            className: `sheet-seg-btn${values.recurrenceMode === 'on_complete' ? ' active' : ''}`,
            text: 'От выполнения',
            attrs: { type: 'button', 'data-mode': 'on_complete', 'aria-pressed': values.recurrenceMode === 'on_complete' ? 'true' : 'false' },
            on: { click: () => setField('recurrenceMode', 'on_complete') },
          }),
        ],
      })
    : null;

  // Чек-лист: subtasks === null — карточка ещё не открывалась онлайн.
  const subtaskList = Array.isArray(subtasks) ? subtasks : null;
  const subtaskCount = subtaskList
    ? { done: subtaskList.filter((s) => s.isDone).length, total: subtaskList.length }
    : (task.subtaskCounts ?? { done: 0, total: 0 });

  const subtaskAddInput = el('input', {
    className: 'sheet-input subtask-add-input',
    attrs: { type: 'text', name: 'subtaskTitle', placeholder: 'Новый шаг', autocomplete: 'off', 'aria-label': 'Новый шаг' },
  });
  const subtaskAdd = () => {
    const title = String(subtaskAddInput.value ?? '').trim();
    if (!title) return;
    onSubtaskAdd?.(title);
    subtaskAddInput.value = '';
  };
  const subtaskAddButton = el('button', {
    className: 'button button-ghost subtask-add-btn',
    text: '+',
    attrs: { type: 'button', 'aria-label': 'Добавить шаг', disabled: saving ? 'disabled' : null },
    on: { click: subtaskAdd },
  });
  subtaskAddInput.addEventListener?.('keydown', (event) => {
    if (event.key === 'Enter') {
      event.preventDefault?.();
      subtaskAdd();
    }
  });

  const checklistRows = subtaskList
    ? subtaskList.map((sub, index) => {
        const checkbox = el('input', {
          className: 'sheet-checkbox subtask-checkbox',
          attrs: { type: 'checkbox', name: `subtask-${sub.id}`, 'aria-label': sub.title },
          on: { change: (event) => onSubtaskToggle?.(sub, event.target.checked) },
        });
        checkbox.checked = Boolean(sub.isDone);
        return el('li', {
          className: `subtask-item${sub.isDone ? ' subtask-done' : ''}`,
          attrs: { 'data-subtask-id': sub.id },
          children: [
            el('label', {
              className: 'subtask-label',
              children: [checkbox, el('span', { className: 'subtask-title', text: sub.title })],
            }),
            el('div', {
              className: 'subtask-actions',
              children: [
                el('button', {
                  className: 'subtask-icon-btn',
                  text: '↑',
                  attrs: { type: 'button', 'aria-label': 'Выше', disabled: index === 0 ? 'disabled' : null },
                  on: { click: () => onSubtaskMove?.(sub, -1) },
                }),
                el('button', {
                  className: 'subtask-icon-btn',
                  text: '↓',
                  attrs: { type: 'button', 'aria-label': 'Ниже', disabled: index === subtaskList.length - 1 ? 'disabled' : null },
                  on: { click: () => onSubtaskMove?.(sub, 1) },
                }),
                el('button', {
                  className: 'subtask-icon-btn subtask-remove',
                  text: '×',
                  attrs: { type: 'button', 'aria-label': 'Удалить шаг' },
                  on: { click: () => onSubtaskDelete?.(sub) },
                }),
              ],
            }),
          ],
        });
      })
    : [];

  const checklistSection = el('div', {
    className: 'sheet-field checklist-field',
    attrs: { 'data-role': 'checklist' },
    children: [
      el('div', {
        className: 'checklist-head',
        children: [
          el('span', { className: 'sheet-field-label', text: 'Чек-лист' }),
          subtaskCount.total > 0
            ? el('span', { className: 'chip chip-subtasks', text: `☑ ${subtaskCount.done}/${subtaskCount.total}` })
            : null,
        ].filter(Boolean),
      }),
      subtaskList === null
        ? el('p', {
            className: 'checklist-offline-hint',
            text: subtasksLoading
              ? 'Загружаем шаги…'
              : 'Список шагов загрузится при появлении сети.',
          })
        : el('ul', { className: 'subtask-list', children: checklistRows }),
      el('div', {
        className: 'subtask-add-row',
        children: [subtaskAddInput, subtaskAddButton],
      }),
    ],
  });

  // Значения по пользовательским осям: по одной галочке на ось. Без
  // категорий из бэкенда — дефолты («срочно»/«важно»).
  const activePriorities = (Array.isArray(priorities) ? priorities.filter((c) => c && c.isActive !== false) : []);
  const axisCategories = activePriorities.length >= 2
    ? activePriorities
    : DEFAULT_PRIORITIES.map((c) => ({ ...c }));
  const axisValues = (values.priorities && typeof values.priorities === 'object')
    ? { 0: Boolean(values.priorities[0]), 1: Boolean(values.priorities[1]) }
    : { 0: false, 1: false };

  const priorityRow = el('div', {
    className: 'sheet-axes',
    attrs: { role: 'group', 'aria-label': 'Оси приоритета' },
    children: axisCategories.map((cat) => {
      const position = cat.position;
      const checked = Boolean(axisValues[position]);
      const checkbox = el('input', {
        className: 'sheet-axis-checkbox',
        attrs: { type: 'checkbox', name: `axis-${position}`, 'aria-label': cat.name },
        on: {
          change: (event) => {
            const current = values.priorities && typeof values.priorities === 'object'
              ? { 0: Boolean(values.priorities[0]), 1: Boolean(values.priorities[1]) }
              : { 0: false, 1: false };
            const next = { ...current, [position]: event.target.checked };
            setField('priorities', next);
          },
        },
      });
      checkbox.checked = checked;
      return el('label', {
        className: 'sheet-axis',
        children: [
          checkbox,
          el('span', { className: 'sheet-axis-text', text: cat.name }),
        ],
      });
    }),
  });

  // Статус: только разрешённые переходы (зеркало домена — как в statuses.js).
  const statusButtons = statusChoices(task.status).map((choice) =>
    el('button', {
      className: 'button button-status',
      text: choice.label,
      attrs: { type: 'button', disabled: saving ? 'disabled' : null, 'data-status': choice.status },
      on: { click: () => onStatus?.(choice.status) },
    }),
  );

  // Категории (теги): выпадающее меню с чекбоксами — справочник + теги задачи,
  // которых нет в справочнике (чтобы их можно было снять).
  const tagsField = el('div', {
    className: 'sheet-field',
    children: [
      el('span', { className: 'sheet-field-label', text: 'Теги' }),
      createTagsDropdown({
        categories,
        selected: cleanTags(values.tags),
        onChange: (next) => setField('tags', next),
      }),
      fieldError('tags'),
    ],
  });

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
          el('div', {
            className: 'sheet-field',
            children: [
              el('span', { className: 'sheet-field-label', text: 'Начало' }),
              el('div', {
                className: 'sheet-due-row',
                children: [startInput, startTimeInput],
              }),
              fieldError('startAt'),
            ],
          }),
          el('div', {
            className: 'sheet-field',
            children: [
              el('span', { className: 'sheet-field-label', text: 'Повтор' }),
              el('div', {
                className: 'sheet-due-row',
                children: [
                  recurrenceSelect,
                  ...(selectRule === 'custom' ? [customEveryInput, customUnitSelect] : []),
                ],
              }),
              recurrenceModeRow,
              fieldError('recurrenceRule'),
            ].filter(Boolean),
          }),
          checklistSection,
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
                on: { click: () => onSave?.({ ...values, priorities: values.priorities ?? null }) },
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

// ===== Внутренние помощники =====

function noTimeCheckboxWrapper(checkbox) {
  return el('label', {
    className: 'sheet-checkbox-row',
    children: [checkbox, el('span', { className: 'sheet-checkbox-label', text: 'без времени' })],
  });
}
