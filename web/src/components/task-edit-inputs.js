//! Поля-ввод экрана редактирования задачи (0.6.6-5): название, описание, срок,
//! начало, приоритет. Вынесено из `createTaskEditSheet` — DOM-представление,
//! без валидации и отправки (это делает экран).

import { el } from './dom.js';

/** «без времени»: чекбокс с подписью в лейбле. */
export function noTimeCheckboxWrapper(checkbox) {
  return el('label', {
    className: 'sheet-checkbox-row',
    children: [checkbox, el('span', { className: 'sheet-checkbox-label', text: 'без времени' })],
  });
}

/**
 * Создать поля ввода (title/description/due/start/priority).
 *
 * @param {object} deps
 * @param {object} deps.values текущий черновик.
 * @param {(name: string, value: any) => void} deps.setField обновить черновик.
 */
export function createEditInputs({ values, setField }) {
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

  return {
    titleInput,
    descriptionInput,
    dueInput,
    timeInput,
    noTimeCheckbox,
    startInput,
    priorityRow,
  };
}
