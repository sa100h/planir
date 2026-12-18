// Разметка формы задачи (вынесена из конструктора — карта t_5c4354b1).
//
// Функции без состояния: получают состояние формы и обработчики, возвращают
// узел. Поля — `input`/`textarea`/`select`; события ввода приходят снаружи.

import { el } from '../../components/dom.js';
import { errorBlock } from '../../components/states.js';
import { priorityLabel } from '../../components/statuses.js';
import { PRIORITY_MAX, PRIORITY_MIN } from './rules.js';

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

/** Выбор приоритета (варианты — из домена). */
export function prioritySelect(value, onChange) {
  const options = [];
  for (let current = PRIORITY_MIN; current <= PRIORITY_MAX; current += 1) {
    options.push(
      el('option', {
        text: priorityLabel(current),
        attrs: {
          value: String(current),
          selected: current === value ? 'selected' : null,
        },
      }),
    );
  }
  const select = el('select', {
    className: 'input',
    attrs: { name: 'priority' },
    children: options,
    on: { change: onChange },
  });
  select.value = String(value);
  return select;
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
    field(
      'Дата начала (для Ганта, опц.)',
      input('startDate', { type: 'date', value: state.startDate, onInput: handlers.onInput }),
      state.errors.startAt,
    ),
    field('Приоритет', prioritySelect(state.priority, handlers.onPriority), state.errors.priority),
    field(
      'Теги',
      input('tags', {
        value: state.tags,
        placeholder: 'работа, дом',
        onInput: handlers.onInput,
      }),
      state.errors.tags,
    ),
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
