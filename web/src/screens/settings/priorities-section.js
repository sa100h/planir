// web/src/screens/settings/priorities-section.js
// Секция «Приоритеты» (0.7.3): форма двух осей с названиями и отрицательными
// названиями, валидация, сброс к значениям по умолчанию и сохранение локально.
// Чистая логика — в `lib/user-priorities.js`; здесь только разметка и обработчики.

import { el } from '../../components/dom.js';
import {
  DEFAULT_PRIORITIES,
  MAX_NAME_LEN,
  validatePriorities,
} from '../../lib/user-priorities.js';

/**
 * Разобрать введённые значения формы в категории для сохранения.
 *
 * @param {Array} raw массив из двух {name, negativeName}.
 * @returns {{ok: true, priorities: Array} | {ok: false, errors: Object}}
 */
export function parsePrioritiesForm(raw) {
  const validated = validatePriorities(raw);
  if (!validated.ok) {
    return { ok: false, errors: validated.errors };
  }
  return { ok: true, priorities: validated.priorities };
}

/** Дефолтные значения формы — одна копия, чтобы форма не делилась ссылками. */
export function defaultPrioritiesForm() {
  return DEFAULT_PRIORITIES.map((c) => ({
    position: c.position,
    name: c.name,
    negativeName: c.negativeName,
    isActive: c.isActive,
  }));
}

function renderField({ index, field, label, cat, errors, onFieldChange }) {
  const key = `${index}.${field}`;
  const error = errors[key];
  return el('div', {
    className: 'field',
    children: [
      el('span', { text: label }),
      el('input', {
        attrs: {
          type: 'text',
          maxlength: MAX_NAME_LEN,
          value: cat[field] ?? '',
          'data-role': `priority-${field === 'name' ? 'name' : 'negative-name'}-${index}`,
          'aria-label': `${label} оси ${index + 1}`,
        },
        on: { input: (event) => onFieldChange(index, field, event.target.value) },
      }),
      error ? el('p', { className: 'field-error', text: error, attrs: { role: 'alert' } }) : null,
    ],
  });
}

function renderCategoryBlock({ index, cat, errors, onFieldChange }) {
  return el('div', {
    className: 'priority-cat-wrap',
    attrs: { 'data-role': 'priority-cat', 'data-position': String(index) },
    children: [
      el('h4', { text: `Ось ${index + 1}` }),
      renderField({ index, field: 'name', label: 'Название', cat, errors, onFieldChange }),
      renderField({ index, field: 'negativeName', label: 'Отрицательное название', cat, errors, onFieldChange }),
    ],
  });
}

/**
 * Секция «Приоритеты»: две оси, ошибки, сброс и сохранение.
 *
 * @param {object} args
 * @param {object} args.state состояние секции (priorities, errors, saving, notice).
 * @param {(position: number, field: string, value: string) => void} args.onFieldChange
 * @param {() => void} args.onSave
 * @param {() => void} args.onReset
 */
export function renderPrioritiesSection({ state, onFieldChange, onSave, onReset }) {
  const priorities = state.priorities ?? defaultPrioritiesForm();
  const errors = state.errors ?? {};
  const children = [
    el('h3', { text: 'Приоритеты' }),
    el('p', {
      className: 'state-hint',
      text: 'Две оси задают приоритет: цвет, фильтры, сортировка и квадранты матрицы. По умолчанию «срочно» и «важно».',
    }),
  ];

  for (let i = 0; i < 2; i += 1) {
    const cat = priorities[i] ?? { position: i, name: '', negativeName: '', isActive: true };
    children.push(renderCategoryBlock({ index: i, cat, errors, onFieldChange }));
  }

  children.push(
    el('div', {
      className: 'priority-actions',
      children: [
        el('button', {
          className: 'button button-secondary',
          text: 'Сбросить к значениям по умолчанию',
          attrs: { type: 'button', 'data-role': 'priorities-reset' },
          on: { click: () => onReset?.() },
        }),
        el('button', {
          className: 'button',
          text: state.saving ? 'Сохраняем…' : 'Сохранить',
          attrs: { type: 'button', 'data-role': 'priorities-save', disabled: state.saving ? '' : false },
          on: { click: () => onSave?.() },
        }),
      ],
    }),
  );

  if (state.notice) {
    const failed = state.notice.kind === 'error';
    children.push(
      el('p', {
        className: failed ? 'state state-error' : 'state state-loading',
        text: state.notice.text,
        attrs: { role: failed ? 'alert' : 'status' },
      }),
    );
  }

  return el('section', { className: 'section', attrs: { 'data-role': 'priorities-section' }, children });
}
