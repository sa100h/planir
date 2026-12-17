//! Раскладка экрана «Обратная связь» (0.5.0-2) — чистый render, без состояния.
//!
//! Состояние формы живёт в index.js; views.js только рисует. Обработчики
//! приходят через data-role-атрибуты — index.js привязывает их к состоянию.

import { el } from '../../components/dom.js';
import { renderIcon } from '../../components/icons.js';
import {
  KINDS,
  IMPORTANCES,
  SCREENS,
  TITLE_MAX,
  BODY_MAX,
  screenLabel,
} from './logic.js';

function segmentRow(name, options, value, dataRole) {
  const buttons = options.map((option) => {
    const active = value === option.id;
    const button = el('button', {
      className: `fb-choice${active ? ' is-active' : ''}`,
      attrs: {
        type: 'button',
        'data-role': dataRole,
        'data-value': option.id,
        'aria-pressed': active ? 'true' : 'false',
      },
      text: option.label,
    });
    return button;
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
 * @param {object} state {kind, screen, title, body, importance, screenshot, sending, sent, errors, status}
 * @returns {Node}
 */
export function formView(state) {
  const title = state.title ?? '';
  const body = state.body ?? '';
  const errors = state.errors ?? {};

  const header = el('header', {
    className: 'fb-header',
    children: [
      el('button', {
        className: 'fb-back',
        attrs: { type: 'button', 'data-role': 'back', 'aria-label': 'Назад' },
        children: [renderIcon('chevron-left')],
      }),
      el('h1', { className: 'fb-title', text: 'Обратная связь' }),
    ],
  });

  const typeSection = fieldSection({
    label: 'Тип',
    error: errors.kind,
    control: segmentRow('Тип заявки', KINDS, state.kind ?? '', 'set-kind'),
    hint: errors.kind ? null : 'Выберите тип заявки.',
  });

  const screenControl = el('div', {
    className: 'fb-screen-row',
    children: [
      el('span', { className: 'fb-screen-label', text: `Где: ${screenLabel(state.screen) ?? state.screen ?? '—'}` }),
      el('button', {
        className: 'fb-change',
        attrs: { type: 'button', 'data-role': 'toggle-screen', 'aria-pressed': state.screenPickerOpen ? 'true' : 'false' },
        text: 'Изменить',
      }),
    ],
  });
  if (state.screenPickerOpen) {
    screenControl.appendChild(segmentRow('Экран', SCREENS, state.screen ?? '', 'set-screen'));
  }
  const screenSection = fieldSection({
    label: 'Где это было',
    control: screenControl,
    error: errors.screen,
  });

  const titleInput = el('input', {
    className: 'fb-input',
    text: title,
    attrs: {
      type: 'text',
      'data-role': 'title',
      'aria-label': 'Заголовок',
      maxlength: String(TITLE_MAX),
      'aria-describedby': 'fb-title-hint',
      autofocus: '',
    },
  });
  // фиктивный атрибут автофокуса отключаем, чтобы тесты не ловили всплывающие окна.
  titleInput.removeAttribute('autofocus');
  const titleSection = fieldSection({
    label: 'Заголовок',
    error: errors.title,
    control: titleInput,
    hint: `${title.length}/${TITLE_MAX}`,
  });

  const bodyInput = el('textarea', {
    className: 'fb-textarea',
    text: body,
    attrs: {
      'data-role': 'body',
      'aria-label': 'Описание',
      maxlength: String(BODY_MAX),
      'aria-describedby': 'fb-body-hint',
      rows: '6',
    },
  });
  const bodySection = fieldSection({
    label: 'Описание',
    error: errors.body,
    control: bodyInput,
    hint: `${body.length}/${BODY_MAX} — что случилось и шаги`,
  });

  const importanceSection = fieldSection({
    label: 'Важность',
    control: segmentRow('Важность', IMPORTANCES, state.importance ?? '', 'set-importance'),
    hint: 'Часть заголовка не блокирует отправку — только если не выбрано.',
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
        : 'Заполните тип, заголовок и описание, чтобы отправить.';

  const submitWrap = el('footer', {
    className: 'fb-footer',
    children: [
      el('button', {
        className: 'fb-send',
        attrs: {
          type: 'button',
          'data-role': 'submit',
          disabled: submitDisabled ? '' : null,
          'aria-busy': state.sending ? 'true' : 'false',
        },
        text: state.sending ? 'Отправляем…' : 'Отправить',
      }),
      ...(submitHint ? [el('p', { className: 'fb-hint', text: submitHint })] : []),
      ...(state.status ? [el('p', { className: 'fb-error', attrs: { role: 'alert' }, text: state.status })] : []),
    ],
  });

  const root = el('div', { className: 'screen screen-feedback', children: [
    header,
    typeSection,
    screenSection,
    titleSection,
    bodySection,
    importanceSection,
    shotSection,
    submitWrap,
  ] });
  return root;
}

/**
 * Экран-подтверждение (§2.2): «Спасибо! Заявка №<short> принята».
 *
 * @param {object} state {shortId, handlers?}
 * @returns {Node}
 */
export function confirmationView(state = {}) {
  const headline = `Спасибо! Заявка №${state.shortId ?? '—'} принята`;
  return el('div', {
    className: 'screen screen-feedback fb-confirm',
    children: [
      el('div', { className: 'fb-confirm-mark', attrs: { 'aria-hidden': 'true' }, text: '✓' }),
      el('h2', { className: 'fb-confirm-title', text: headline }),
      el('p', { className: 'fb-confirm-sub', text: 'Можно отметить, что заявка важна — она появится в «Моих заявках».' }),
      el('button', {
        className: 'fb-confirm-cta',
        attrs: { type: 'button', 'data-role': 'show-list' },
        text: 'Мои заявки',
      }),
      el('button', {
        className: 'fb-confirm-close',
        attrs: { type: 'button', 'data-role': 'back' },
        text: 'Закрыть',
      }),
    ],
  });
}
