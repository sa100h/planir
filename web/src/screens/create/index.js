// Экран «Создать» — форма задачи из Mini App (P7-T3).
//
// Форма проверяет поля до запроса (`rules.js` — зеркало домена) и повторяет
// проверки сервера: если сервер отказал (422 с картой «поле → причина»), причины
// показываются у самих полей. Данные в разметку попадают только через
// `textContent` (`components/dom.js`), поэтому заголовок с `<script>` остаётся
// текстом — требование по XSS из ТЗ.

import { el, mount } from '../../components/dom.js';
import { errorBlock } from '../../components/states.js';
import { priorityLabel } from '../../components/statuses.js';
import {
  composeDueAt,
  DEFAULT_PRIORITY,
  parseTags,
  PRIORITY_MAX,
  PRIORITY_MIN,
  validateForm,
} from './rules.js';

/** Ключи сервера (snake_case) → поля формы. */
const SERVER_FIELDS = { due_at: 'dueAt', remind_at: 'remindAt' };

/**
 * Создать экран формы задачи.
 *
 * @param {object} options
 * @param {{post: Function}} options.client клиент API.
 * @param {HTMLElement} options.container узел для отрисовки.
 * @param {() => void} [options.onCreated] позвать после создания (перейти к списку).
 * @param {() => Date} [options.now] источник времени (испытания).
 * @returns {{mount: () => Promise<void>, reset: () => void}}
 */
export function createCreateScreen({ client, container, onCreated = null, now = () => new Date() }) {
  const state = {
    title: '',
    description: '',
    dueDate: '',
    dueTime: '',
    priority: DEFAULT_PRIORITY,
    tags: '',
    busy: false,
    errors: {},
    serverError: null,
    created: null,
  };

  /** Поле с подписью и местом под причину отказа. */
  function field(labelText, control, errorText) {
    return el('label', {
      className: 'field',
      children: [
        el('span', { className: 'field-label', text: labelText }),
        control,
        errorText ? el('span', { className: 'field-error', text: errorText }) : null,
      ].filter(Boolean),
    });
  }

  function input(name, { type = 'text', value = '', placeholder = '', attrs = {} } = {}) {
    return el('input', {
      className: 'input',
      attrs: { type, name, value, placeholder, ...attrs },
      on: {
        input: (event) => {
          state[name] = event.target.value;
          if (state.errors[name]) {
            delete state.errors[name];
          }
        },
      },
    });
  }

  function textarea(name, value) {
    return el('textarea', {
      className: 'input input-area',
      attrs: { name, rows: '4', placeholder: 'Подробности, если нужны' },
      text: value,
      on: { input: (event) => { state[name] = event.target.value; } },
    });
  }

  function prioritySelect() {
    const options = [];
    for (let value = PRIORITY_MIN; value <= PRIORITY_MAX; value += 1) {
      options.push(
        el('option', {
          text: priorityLabel(value),
          attrs: { value: String(value), selected: value === state.priority ? 'selected' : null },
        }),
      );
    }
    const select = el('select', {
      className: 'input',
      attrs: { name: 'priority' },
      children: options,
      on: {
        change: (event) => {
          state.priority = Number.parseInt(event.target.value, 10);
        },
      },
    });
    select.value = String(state.priority);
    return select;
  }

  function summaryBlock() {
    if (state.serverError) {
      return errorBlock(state.serverError, { title: 'Не удалось создать задачу', onRetry: submit });
    }
    return null;
  }

  function successBlock() {
    return el('div', {
      className: 'state state-done',
      children: [
        el('p', { className: 'state-title', text: 'Задача создана.' }),
        el('p', { className: 'state-hint', text: state.created.title }),
        el('div', {
          className: 'actions',
          children: [
            el('button', {
              className: 'button',
              text: 'Создать ещё',
              attrs: { type: 'button' },
              on: { click: () => reset() },
            }),
            onCreated
              ? el('button', {
                  className: 'button button-ghost',
                  text: 'К списку',
                  attrs: { type: 'button' },
                  on: { click: () => onCreated() },
                })
              : null,
          ].filter(Boolean),
        }),
      ],
    });
  }

  function formView() {
    const controls = [
      field('Заголовок', input('title', { value: state.title, placeholder: 'Что сделать' }), state.errors.title),
      field('Описание', textarea('description', state.description), state.errors.description),
      el('div', {
        className: 'field-row',
        children: [
          field('Срок', input('dueDate', { type: 'date', value: state.dueDate }), state.errors.dueAt),
          field('Время', input('dueTime', { type: 'time', value: state.dueTime }), null),
        ],
      }),
      field('Приоритет', prioritySelect(), state.errors.priority),
      field('Теги', input('tags', { value: state.tags, placeholder: 'работа, дом' }), state.errors.tags),
      el('button', {
        className: 'button button-primary',
        text: state.busy ? 'Сохраняю…' : 'Создать задачу',
        attrs: { type: 'submit', disabled: state.busy ? 'disabled' : null },
      }),
    ];

    return el('form', {
      className: 'screen',
      attrs: { novalidate: 'novalidate' },
      children: [
        el('h2', { className: 'screen-title', text: 'Новая задача' }),
        summaryBlock(),
        ...controls,
      ].filter(Boolean),
      on: {
        submit: (event) => {
          event.preventDefault();
          submit();
        },
      },
    });
  }

  /** Перевести отказ сервера в причины у полей. */
  function applyServerFields(fields) {
    const errors = {};
    for (const [name, reason] of Object.entries(fields ?? {})) {
      errors[SERVER_FIELDS[name] ?? name] = String(reason);
    }
    state.errors = errors;
    if (Object.keys(errors).length === 0) {
      state.serverError = { status: 422, code: 'validation', message: 'Сервер отклонил поля задачи.', fields: fields ?? null };
    }
  }

  function reset() {
    Object.assign(state, {
      title: '',
      description: '',
      dueDate: '',
      dueTime: '',
      priority: DEFAULT_PRIORITY,
      tags: '',
      busy: false,
      errors: {},
      serverError: null,
      created: null,
    });
    render();
  }

  async function submit() {
    if (state.busy) {
      return;
    }
    state.serverError = null;
    const dueAt = composeDueAt(state.dueDate, state.dueTime);
    const checked = validateForm(
      {
        title: state.title,
        description: state.description,
        dueAt,
        priority: state.priority,
        tags: parseTags(state.tags),
      },
      now(),
    );
    state.errors = checked.errors;
    if (!checked.valid) {
      render();
      return;
    }

    state.busy = true;
    render();
    try {
      const task = await client.post('/tasks', checked.payload);
      state.created = task;
      state.busy = false;
      render();
    } catch (error) {
      state.busy = false;
      if (error.status === 422 && error.fields) {
        applyServerFields(error.fields);
      } else {
        state.serverError = error;
      }
      render();
    }
  }

  function render() {
    mount(container, state.created ? successBlock() : formView());
  }

  return {
    /** Показать форму. */
    async mount() {
      render();
    },
    /** Очистить форму. */
    reset,
  };
}
