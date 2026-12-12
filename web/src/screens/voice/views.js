// Отрисовка экрана «Голос» (вынесена из конструктора — карта t_5c4354b1).
//
// Каждая функция получает состояние и обработчики снаружи и возвращает узел:
// своего состояния у них нет, поэтому конструктор экрана остаётся тонкой
// обёрткой-делегатом, а тексты и разметка живут в одном месте.

import { el, formatFull } from '../../components/dom.js';
import { errorBlock } from '../../components/states.js';
import { priorityLabel } from '../../components/statuses.js';
import { MAX_DURATION_SECS, WARNING_AT_SECS } from './recorder.js';
import {
  attemptsHint,
  clock,
  confirmRows,
  idleHint,
  isNearLimit,
  stageText,
} from './logic.js';

/** Экран для клиента без `MediaDevices`: разбор делает бот. */
export function botFallbackView(botUsername) {
  const children = [
    el('h2', { className: 'screen-title', text: 'Голосовая задача' }),
    el('p', {
      className: 'state-hint',
      text: 'В этом клиенте запись из Mini App недоступна. Отправьте голосовое сообщение прямо в чат с ботом — разбор и подтверждение придут там же.',
    }),
  ];
  if (botUsername) {
    children.push(
      el('a', {
        className: 'button button-primary',
        text: 'Открыть бота',
        attrs: { href: `https://t.me/${botUsername}`, target: '_blank', rel: 'noopener' },
      }),
    );
  } else {
    children.push(
      el('p', {
        className: 'state-hint',
        text: 'Откройте чат с ботом и отправьте голосовое сообщение.',
      }),
    );
  }
  return el('div', { className: 'screen', children });
}

/** Простой экран: заголовок и кнопка записи. */
export function idleView(state, { onStart, onClearError }) {
  return el('div', {
    className: 'screen',
    children: [
      el('h2', { className: 'screen-title', text: 'Голосовая задача' }),
      state.hint ? el('p', { className: 'state-hint', text: state.hint }) : null,
      el('p', { className: 'state-hint', text: idleHint(MAX_DURATION_SECS, state.seconds) }),
      state.error
        ? errorBlock(state.error, { title: 'Запись не началась', onRetry: onClearError })
        : null,
      el('button', {
        className: 'button button-primary button-record',
        text: 'Начать запись',
        attrs: { type: 'button' },
        on: { click: onStart },
      }),
    ].filter(Boolean),
  });
}

/** Секундомер и кнопки остановки/отмены. */
export function recordingView(state, { onStop, onCancel }) {
  return el('div', {
    className: 'screen',
    children: [
      el('h2', { className: 'screen-title', text: 'Запись' }),
      el('p', { className: 'recorder-timer', text: clock(state.seconds) }),
      isNearLimit(state.seconds, WARNING_AT_SECS)
        ? el('p', {
            className: 'state-hint state-warn',
            text: `Осталось ${clock(MAX_DURATION_SECS - state.seconds)} — запись остановится сама.`,
          })
        : null,
      el('div', {
        className: 'actions',
        children: [
          el('button', {
            className: 'button button-primary',
            text: 'Остановить и разобрать',
            attrs: { type: 'button' },
            on: { click: onStop },
          }),
          el('button', {
            className: 'button button-ghost',
            text: 'Отменить',
            attrs: { type: 'button' },
            on: { click: onCancel },
          }),
        ],
      }),
    ].filter(Boolean),
  });
}

/**
 * Этап загрузки/разбора: спиннер, текст этапа, таймер увёл и кнопки заблокированы.
 * Текст таймера (`.processing-elapsed`) обновляется без перерисовки — см. index.js.
 */
export function progressView(state) {
  const elapsed = state.elapsedSec ?? 0;
  return el('div', {
    className: 'screen',
    attrs: { role: 'status', 'aria-busy': 'true' },
    children: [
      el('h2', { className: 'screen-title', text: 'Голосовая задача' }),
      el('div', {
        className: 'spinner',
        attrs: { role: 'img', 'aria-label': 'Обрабатываем', 'aria-hidden': 'true' },
      }),
      el('p', {
        className: 'state-hint processing-stage',
        text: stageText(state.phase, state),
      }),
      el('p', {
        className: 'state-hint processing-elapsed',
        text: `Уже идёт ${elapsed} с…`,
      }),
      el('div', { className: 'actions', children: [
        el('button', {
          className: 'button',
          text: 'Обрабатываю…',
          attrs: { type: 'button', disabled: 'disabled' },
        }),
      ] }),
    ],
  });
}

/** Строка «подпись → значение». */
function fieldRow(label, value) {
  return el('div', {
    className: 'field',
    children: [
      el('span', { className: 'field-label', text: label }),
      el('span', { className: 'field-value', text: value }),
    ],
  });
}

/** Экран подтверждения: извлечённые поля, правка формулировки, кнопки. */
export function confirmView(state, { onConfirm, onEdit, onCancel, onEditInput }) {
  const hint = attemptsHint(state.attemptsLeft);
  return el('div', {
    className: 'screen',
    children: [
      el('h2', { className: 'screen-title', text: 'Проверьте задачу' }),
      state.error ? errorBlock(state.error, { title: 'Не удалось подтвердить' }) : null,
      ...confirmRows(state.fields, { formatFull, priorityLabel }).map((row) =>
        fieldRow(row.label, row.value),
      ),
      el('div', {
        className: 'field',
        children: [
          el('span', { className: 'field-label', text: 'Изменить формулировку' }),
          el('textarea', {
            className: 'input input-area',
            attrs: {
              name: 'edit',
              rows: '3',
              placeholder: 'Скажите иначе: «завтра в 10 позвонить маме»',
            },
            text: state.editText,
            on: { input: onEditInput },
          }),
          hint ? el('span', { className: 'state-hint', text: hint }) : null,
        ].filter(Boolean),
      }),
      el('div', {
        className: 'actions',
        children: [
          el('button', {
            className: 'button button-primary',
            text: state.busy ? 'Создаю…' : 'Подтвердить',
            attrs: { type: 'button', disabled: state.busy ? 'disabled' : null },
            on: { click: onConfirm },
          }),
          el('button', {
            className: 'button',
            text: 'Пересчитать',
            attrs: {
              type: 'button',
              disabled: state.busy || state.attemptsLeft === 0 ? 'disabled' : null,
            },
            on: { click: onEdit },
          }),
          el('button', {
            className: 'button button-ghost',
            text: 'Отменить',
            attrs: { type: 'button' },
            on: { click: onCancel },
          }),
        ],
      }),
    ].filter(Boolean),
  });
}

/** Задача создана. */
export function createdView(state, { onAgain, onApproved }) {
  return el('div', {
    className: 'screen',
    children: [
      el('h2', { className: 'screen-title', text: 'Задача создана' }),
      el('p', { className: 'state-hint', text: String(state.created?.title ?? '') }),
      state.created?.calendarSync
        ? el('p', { className: 'state-hint', text: 'Отправлена в календарь.' })
        : null,
      el('div', {
        className: 'actions',
        children: [
          el('button', {
            className: 'button',
            text: 'Записать ещё',
            attrs: { type: 'button' },
            on: { click: onAgain },
          }),
          onApproved
            ? el('button', {
                className: 'button button-ghost',
                text: 'К списку',
                attrs: { type: 'button' },
                on: { click: onApproved },
              })
            : null,
        ].filter(Boolean),
      }),
    ].filter(Boolean),
  });
}

/** Разбор не удался: понятная причина + техническая строка + путь к боту. */
export function failedView(state, { onRetry, botUsername }) {
  return el('div', {
    className: 'screen',
    children: [
      el('h2', { className: 'screen-title', text: 'Не удалось разобрать' }),
      state.error ? errorBlock(state.error, { title: 'Что случилось', onRetry }) : null,
      state.error?.userMessage && state.error?.message
        ? el('p', {
            className: 'state-hint',
            text: `Техническая причина: ${state.error.message}`,
          })
        : null,
      botUsername
        ? el('a', {
            className: 'button',
            text: 'Отправить голосовое боту',
            attrs: { href: `https://t.me/${botUsername}`, target: '_blank', rel: 'noopener' },
          })
        : null,
    ].filter(Boolean),
  });
}
