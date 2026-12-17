//! Раскладка экрана «Обратная связь» (0.5.0-2) — чистый render, без состояния.
//!
//! Состояние формы живёт в index.js; views.js только рисует и вешает обработчики
//! через data-role-атрибуты — index.js привязывает их к состоянию. Только el(),
//! никаких innerHTML с пользовательским текстом (§2.4).

import { el } from '../../components/dom.js';
import { renderIcon } from '../../components/icons.js';
import {
  KINDS,
  IMPORTANCES,
  SCREENS,
  TITLE_MAX,
  BODY_MAX,
  TITLE_MIN,
  BODY_MIN,
  screenLabel,
} from './logic.js';

export const BODY_PLACEHOLDERS = [
  'Как сейчас: что происходит',
  'Как хотелось бы: что должно быть',
];

function segmentRow(name, options, value, dataRole, handlers) {
  const buttons = options.map((option) => {
    const active = value === option.id;
    return el('button', {
      className: `fb-choice${active ? ' is-active' : ''}`,
      attrs: {
        type: 'button',
        'data-role': dataRole,
        'data-value': option.id,
        'aria-pressed': active ? 'true' : 'false',
      },
      on: { click: () => handlers?.[dataRole]?.(option.id) },
      text: option.label,
    });
  });
  return el('div', { className: 'fb-choices', attrs: { role: 'group', 'aria-label': name }, children: buttons });
}

function fieldSection({ label, control, error, hint }) {
  const children = [el('label', { className: 'fb-section-label', text: label })];
  if (error) {
    children.push(el('p', { className: 'fb-error', attrs: { role: 'alert' }, text: error }));
  }
  children.push(control);
  if (hint) {
    children.push(el('p', { className: 'fb-hint', text: hint }));
  }
  return el('section', { className: 'fb-section', children });
}

/**
 * Форма (§2.2): тип → «Где» → заголовок → описание → важность → скриншот → отправить.
 *
 * @param {object} state {kind, screen, title, body, importance, screenshot, sending, sent,
 *   errors, status, screenshotError, screenPickerOpen, submittable, bodyPlaceholderIndex}
 * @param {object} [handlers] {onBack, onKind, onScreenToggle, onScreen, onTitle, onBody,
 *   onBodyFocus, onBodyBlur, onImportance, onScreenshotPick, onScreenshotRemove, onSubmit}
 * @returns {Node}
 */
export function formView(state, handlers = {}) {
  const title = state.title ?? '';
  const body = state.body ?? '';
  const errors = state.errors ?? {};

  const header = el('header', {
    className: 'fb-header',
    children: [
      el('button', {
        className: 'fb-back',
        attrs: { type: 'button', 'data-role': 'back', 'aria-label': 'Назад' },
        on: { click: () => handlers.onBack?.() },
        children: [renderIcon('chevron-left')],
      }),
      el('h1', { className: 'fb-title', text: 'Обратная связь' }),
    ],
  });

  const typeSection = fieldSection({
    label: 'Тип',
    error: errors.kind,
    control: segmentRow('Тип заявки', KINDS, state.kind ?? '', 'set-kind', {
      'set-kind': (id) => handlers.onKind?.(id),
    }),
    hint: errors.kind ? null : 'Выберите тип заявки.',
  });

  const pickerChildren = [
    el('span', { className: 'fb-screen-label', text: `Экран: ${screenLabel(state.screen) ?? state.screen ?? '—'}` }),
    el('button', {
      className: 'fb-change',
      attrs: {
        type: 'button',
        'data-role': 'toggle-screen',
        'aria-pressed': state.screenPickerOpen ? 'true' : 'false',
      },
      on: { click: () => handlers.onScreenToggle?.() },
      text: state.screenPickerOpen ? 'Скрыть' : 'Изменить',
    }),
  ];
  if (state.screenPickerOpen) {
    pickerChildren.push(segmentRow('Экран', SCREENS, state.screen ?? '', 'set-screen', {
      'set-screen': (id) => handlers.onScreen?.(id),
    }));
  }
  const screenSection = fieldSection({
    label: 'Где это было',
    control: el('div', { className: 'fb-screen-row', children: pickerChildren }),
    error: errors.screen,
  });

  const titleInput = el('input', {
    className: 'fb-input',
    attrs: {
      type: 'text',
      'data-role': 'title',
      'aria-label': 'Заголовок',
      placeholder: 'Коротко: что не так или что хочется',
      maxlength: String(TITLE_MAX),
      value: title,
    },
    on: { input: (event) => handlers.onTitle?.(event.target.value) },
  });
  const titleHint = el('p', { className: 'fb-hint fb-counter', attrs: { 'data-role': 'title-hint' }, text: `${title.length}/${TITLE_MAX}` });
  const titleSection = fieldSection({
    label: 'Заголовок',
    error: errors.title,
    control: el('div', { className: 'fb-input-wrap', children: [titleInput, titleHint] }),
  });

  const bodyInput = el('textarea', {
    className: 'fb-textarea',
    attrs: {
      'data-role': 'body',
      'aria-label': 'Описание',
      placeholder: BODY_PLACEHOLDERS[state.bodyPlaceholderIndex ?? 0],
      maxlength: String(BODY_MAX),
      rows: '6',
    },
    on: {
      input: (event) => handlers.onBody?.(event.target.value, event.target),
      focus: (event) => handlers.onBodyFocus?.(event.target),
      blur: (event) => handlers.onBodyBlur?.(event.target),
    },
    text: body,
  });
  const bodyHint = el('p', { className: 'fb-hint fb-counter', attrs: { 'data-role': 'body-hint' }, text: `${body.length}/${BODY_MAX}` });
  const bodySection = fieldSection({
    label: 'Описание',
    error: errors.body,
    control: el('div', { className: 'fb-input-wrap', children: [bodyInput, bodyHint] }),
  });

  const importanceSection = fieldSection({
    label: 'Важность',
    control: segmentRow('Важность', IMPORTANCES, state.importance ?? '', 'set-importance', {
      'set-importance': (id) => handlers.onImportance?.(id),
    }),
  });

  // Скриншот (необязательно).
  const shotChildren = [];
  if (state.screenshot) {
    shotChildren.push(
      el('div', {
        className: 'fb-shot',
        children: [
          el('img', {
            className: 'fb-shot-thumb',
            attrs: { src: state.screenshot.url, alt: 'Скриншот' },
          }),
          el('span', { className: 'fb-shot-name', text: state.screenshot.name ?? 'скриншот.jpg' }),
          el('button', {
            className: 'fb-shot-remove',
            attrs: { type: 'button', 'data-role': 'remove-screenshot', 'aria-label': 'Убрать скриншот' },
            on: { click: () => handlers.onScreenshotRemove?.() },
            text: 'Убрать',
          }),
        ],
      }),
    );
  } else {
    shotChildren.push(
      el('label', {
        className: 'fb-shot-pick',
        attrs: { 'data-role': 'pick-screenshot-label', for: 'fb-screenshot-input' },
        text: 'Прикрепить скриншот',
      }),
    );
  }
  const shotSection = el('section', {
    className: 'fb-section',
    children: [
      el('label', { className: 'fb-section-label', text: 'Скриншот (необязательно)' }),
      ...shotChildren,
      el('input', {
        className: 'fb-shot-input',
        attrs: {
          type: 'file',
          accept: 'image/jpeg,image/png,image/webp',
          'data-role': 'screenshot-input',
          id: 'fb-screenshot-input',
          hidden: '',
        },
        on: { change: (event) => handlers.onScreenshotPick?.(event.target?.files?.[0] ?? null) },
      }),
      ...(state.screenshotError ? [el('p', { className: 'fb-error', attrs: { role: 'alert' }, text: state.screenshotError })] : []),
      el('p', { className: 'fb-hint', text: 'JPEG/PNG/WebP, до 5 МБ. Сжимается на клиенте — 1600 р., JPEG 0.8.' }),
    ],
  });

  const submitDisabled = state.sending || state.sent || !state.submittable;
  const submitHint = state.sent
    ? null
    : state.sending
      ? 'Отправляем…'
      : state.submittable
        ? null
        : `Заполните тип, заголовок (≥ ${TITLE_MIN}) и описание (≥ ${BODY_MIN}), чтобы отправить.`;

  const submitWrap = el('footer', {
    className: 'fb-footer',
    children: [
      el('button', {
        className: `fb-send${submitDisabled ? ' is-disabled' : ''}`,
        attrs: {
          type: 'button',
          'data-role': 'submit',
          'aria-disabled': submitDisabled ? 'true' : 'false',
          'aria-busy': state.sending ? 'true' : 'false',
        },
        on: { click: () => handlers.onSubmit?.() },
        text: state.sending ? 'Отправляем…' : 'Отправить',
      }),
      ...(submitHint ? [el('p', { className: 'fb-hint', text: submitHint })] : []),
      ...(state.status ? [el('p', { className: 'fb-error', attrs: { role: 'alert' }, text: state.status })] : []),
    ],
  });

  return el('div', {
    className: 'screen screen-feedback',
    children: [
      header,
      typeSection,
      screenSection,
      titleSection,
      bodySection,
      importanceSection,
      shotSection,
      submitWrap,
    ],
  });
}

/**
 * Экран-подтверждение (§2.2): «Спасибо! Заявка №<short> принята».
 *
 * @param {object} state {shortId, listHint?}
 * @param {object} [handlers] {onBack, onShowList}
 * @returns {Node}
 */
export function confirmationView(state = {}, handlers = {}) {
  const headline = `Спасибо! Заявка №${state.shortId ?? '—'} принята`;
  return el('div', {
    className: 'screen screen-feedback fb-confirm',
    children: [
      el('div', { className: 'fb-confirm-mark', attrs: { 'aria-hidden': 'true' }, text: '✓' }),
      el('h2', { className: 'fb-confirm-title', text: headline }),
      el('p', { className: 'fb-confirm-sub', text: 'Заявка принята. Она появится в «Моих заявках» после того, как её просмотрят.' }),
      el('button', {
        className: 'fb-confirm-cta',
        attrs: { type: 'button', 'data-role': 'show-list' },
        on: { click: () => handlers.onShowList?.() },
        text: 'Мои заявки',
      }),
      ...(state.listHint ? [el('p', { className: 'fb-hint', text: state.listHint })] : []),
      el('button', {
        className: 'fb-confirm-close',
        attrs: { type: 'button', 'data-role': 'back' },
        on: { click: () => handlers.onBack?.() },
        text: 'Закрыть',
      }),
    ],
  });
}
