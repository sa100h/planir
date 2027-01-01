// Разметка формы задачи (вынесена из конструктора — карта t_5c4354b1).
//
// Функции без состояния: получают состояние формы и обработчики, возвращают
// узел. Поля — `input`/`textarea`/`select`; события ввода приходят снаружи.

import { el } from '../../components/dom.js';
import { errorBlock } from '../../components/states.js';
import { createTagsDropdown } from '../../components/tags-dropdown.js';
import { DEFAULT_PRIORITIES } from '../../lib/user-priorities.js';

/** Поле с подписью и местом под причину отказа. */
export function field(labelText, control, errorText) {
  return el('label', {
    className: 'field',
    children: [
      el('span', { className: 'field-label', text: labelText }),
      control,
      errorText ? el('span', { className: 'field-error', text: errorText }) : null,
    ].filter(Boolean),
  });
}

/** Текстовый ввод. */
export function input(name, { type = 'text', value = '', placeholder = '', attrs = {}, onInput }) {
  return el('input', {
    className: 'input',
    attrs: { type, name, value, placeholder, ...attrs },
    on: { input: onInput },
  });
}

/** Многострочный ввод. */
export function textarea(name, value, onInput) {
  return el('textarea', {
    className: 'input input-area',
    attrs: { name, rows: '4', placeholder: 'Подробности, если нужны' },
    text: value,
    on: { input: onInput },
  });
}

/**
 * Галочки двух осей приоритета.
 *
 * @param {object} state состояние формы (`axis`: {0: bool, 1: bool}).
 * @param {object} handlers обработчики (`onAxis(position, checked)`).
 * @param {Array|null} priorities справочник осей из GET /api/v1/priorities;
 *   при ошибке сети — дефолты «срочно»/«важно» (без id).
 */
export function axisCheckboxes(state, handlers, priorities = null) {
  const categories = (Array.isArray(priorities) && priorities.length >= 2)
    ? priorities
    : DEFAULT_PRIORITIES.map((c) => ({ ...c }));
  const axis = state.axis ?? { 0: false, 1: true };
  return el('div', {
    className: 'sheet-axes',
    attrs: { role: 'group', 'aria-label': 'Оси приоритета' },
    children: categories.map((cat) => {
      const position = cat.position;
      const checkbox = el('input', {
        className: 'sheet-axis-checkbox',
        attrs: { type: 'checkbox', name: `axis-${position}`, 'aria-label': cat.name },
        on: { change: (event) => handlers.onAxis?.(position, event.target.checked) },
      });
      checkbox.checked = Boolean(axis[position]);
      return el('label', {
        className: 'sheet-axis',
        children: [
          checkbox,
          el('span', { className: 'sheet-axis-text', text: cat.name }),
        ],
      });
    }),
  });
}

/** Блок успеха: что создано и куда дальше. */
export function successBlock(created, { onAgain, onCreated, pending = false }) {
  return el('div', {
    className: 'state state-done',
    children: [
      el('p', { className: 'state-title', text: pending ? 'Задача сохранена офлайн.' : 'Задача создана.' }),
      el('p', {
        className: 'state-hint',
        text: pending
          ? 'Сохранится локально и уйдёт на сервер при подключении.'
          : (created?.title ?? ''),
      }),
      el('div', {
        className: 'actions',
        children: [
          el('button', {
            className: 'button',
            text: 'Создать ещё',
            attrs: { type: 'button' },
            on: { click: onAgain },
          }),
          onCreated
            ? el('button', {
                className: 'button button-ghost',
                text: 'К списку',
                attrs: { type: 'button' },
                on: { click: onCreated },
              })
            : null,
        ].filter(Boolean),
      }),
    ],
  });
}

/** Заголовок и общий блок отказа сервера. */
export function formHeader(state, { onRetry }) {
  return [
    el('h2', { className: 'screen-title', text: 'Новая задача' }),
    state.serverError
      ? errorBlock(state.serverError, { title: 'Не удалось создать задачу', onRetry })
      : null,
  ].filter(Boolean);
}

/** Поля формы (без заголовка и кнопки отправки). */
export function formFields(state, handlers) {
  return [
    field(
      'Заголовок',
      input('title', {
        value: state.title,
        placeholder: 'Что сделать',
        onInput: handlers.onInput,
      }),
      state.errors.title,
    ),
    field('Описание', textarea('description', state.description, handlers.onInput), state.errors.description),
    el('div', {
      className: 'field-row',
      children: [
        field(
          'Срок',
          input('dueDate', { type: 'date', value: state.dueDate, onInput: handlers.onInput }),
          state.errors.dueAt,
        ),
        field(
          'Время',
          input('dueTime', { type: 'time', value: state.dueTime, onInput: handlers.onInput }),
          null,
        ),
      ],
    }),
    el('div', {
      className: 'field-row',
      children: [
        field(
          'Начало',
          input('startDate', { type: 'date', value: state.startDate, onInput: handlers.onInput }),
          state.errors.startAt,
        ),
        field(
          'Время начала',
          input('startTime', { type: 'time', value: state.startTime ?? '', onInput: handlers.onInput }),
          null,
        ),
      ],
    }),
    field(
      'Приоритет',
      axisCheckboxes(state, handlers, state.priorities),
      state.errors.priority,
    ),
    el('div', {
      className: 'field',
      children: [
        el('span', { className: 'field-label', text: 'Теги' }),
        createTagsDropdown({
          categories: state.categories ?? [],
          selected: state.selectedTags ?? [],
          onChange: (next) => handlers.onTagsChange?.(next),
        }),
        input('tags', {
          value: state.tags,
          placeholder: 'Свой тег: работа, дом',
          attrs: { 'aria-label': 'Добавить теги вручную' },
          onInput: handlers.onInput,
        }),
        state.errors.tags ? el('span', { className: 'field-error', text: state.errors.tags }) : null,
      ].filter(Boolean),
    }),
  ];
}

/** Кнопка отправки. */
export function submitButton(busy) {
  return el('button', {
    className: 'button button-primary',
    text: busy ? 'Сохраняю…' : 'Создать задачу',
    attrs: { type: 'submit', disabled: busy ? 'disabled' : null },
  });
}

/** Вся форма целиком. */
export function formView(state, handlers) {
  return el('form', {
    className: 'screen',
    attrs: { novalidate: 'novalidate' },
    children: [
      ...formHeader(state, handlers),
      ...formFields(state, handlers),
      submitButton(state.busy),
    ],
    on: {
      submit: (event) => {
        event.preventDefault();
        handlers.onSubmit();
      },
    },
  });
}
