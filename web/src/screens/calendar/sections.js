// web/src/screens/calendar/sections.js
// Чистые построители секций экрана «Календарь» (0.6.6-4): форма подключения
// и список подключений. `createCalendarScreen` — контроллер (состояние + действия).

import { el, formatFull } from '../../components/dom.js';
import { emptyBlock, errorBlock, loadingBlock } from '../../components/states.js';

/** Текстовая подсказка над формой подключения. */
export const CONNECTION_HINT =
  'Для iCloud адрес https://caldav.icloud.com, логин — Apple ID, пароль — пароль приложения.';

/** Режимы доступа к календарю (0.8.0): пользователь выбирает сам. */
export const ACCESS_MODES = [
  { id: 'read', label: 'Только чтение занятости', hint: 'Планир не меняет и не удаляет события в этом календаре.' },
  { id: 'write', label: 'Только запись задач', hint: 'Задачи пишутся в календарь; занятость не читается.' },
  { id: 'read_write', label: 'Чтение и запись', hint: 'Занятость читается, задачи пишутся.' },
];

/** Подпись режима доступа для строки подключения. */
export function accessModeLabel(mode) {
  return ACCESS_MODES.find((item) => item.id === mode)?.label ?? 'Только запись задач';
}

/** Блок над списком: текст «Синхронизация запущена» после успешного запуска задачи (P7-T4c-3). */
function syncStatusBlock(state) {
  if (state.syncedId === null) {
    return null;
  }
  return el('p', {
    className: 'state state-success',
    text: 'Синхронизация запущена',
    attrs: { role: 'status' },
  });
}

/** Блок над списком: текст отказа sync/delete (находка ревью 1). */
function actionErrorBlock(state) {
  if (!state.actionError) {
    return null;
  }
  return el('p', {
    className: 'state state-error',
    text: state.actionError,
    attrs: { role: 'alert' },
  });
}

/** Кнопка «Синхронизировать» для подключения (P7-T4c-3). */
function syncButton(calendar, busyIds, onSync) {
  return el('button', {
    className: 'button',
    text: busyIds.has(calendar.id) ? 'Синхронизируем…' : 'Синхронизировать',
    attrs: { type: 'button', 'data-role': 'sync', disabled: busyIds.has(calendar.id) ? 'disabled' : null },
    on: { click: () => onSync(calendar.id) },
  });
}

/** Кнопка «Отключить» для подключения (P7-T4c-3): действует только после confirmAction. */
function deleteButton(calendar, busyIds, onDelete) {
  return el('button', {
    // Строка «Отключить» опасна для пользователя — помечаем button-danger как
    // у подтверждающей кнопки диалога (находка 8 ревью).
    className: 'button button-danger',
    text: busyIds.has(calendar.id) ? 'Отключаем…' : 'Отключить',
    attrs: { type: 'button', 'data-role': 'delete', disabled: busyIds.has(calendar.id) ? 'disabled' : null },
    on: { click: () => onDelete(calendar.id) },
  });
}

/**
 * Меню прав у существующего подключения (0.8.0, ТЗ §3.4): режим меняет
 * `PATCH /calendars/{id}` с телом `{ accessMode }`. События на сервере НЕ
 * удаляются — поэтому при понижении прав спрашиваем подтверждение.
 */
export function accessMenu(calendar, busyIds, onPatchAccess) {
  const busy = busyIds.has(calendar.id);
  const current = calendar.accessMode ?? 'write';
  return el('select', {
    className: 'select access-select',
    attrs: {
      'data-role': 'access-select',
      'data-calendar-id': String(calendar.id),
      'aria-label': 'Права доступа',
      disabled: busy ? 'disabled' : null,
    },
    on: {
      change: (event) => {
        onPatchAccess(calendar, event.target.value);
      },
    },
    children: ACCESS_MODES.map((item) =>
      el('option', {
        attrs: { value: item.id, selected: item.id === current ? 'selected' : null },
        text: item.label,
      }),
    ),
  });
}

/** Строка подключения: провайдер, папка, активность, последние синхронизации. */
function renderCalendarRow(calendar, busyIds, onSync, onDelete, onPatchAccess = null) {
  const statusText = calendar.active === false ? ' · отключён' : '';
  const lastSyncText = calendar.lastSyncAt
    ? ` · синхронизировался: ${formatFull(calendar.lastSyncAt)}`
    : ' · ещё не синхронизировался';
  return el('li', {
    className: 'calendar-item',
    children: [
      el('span', {
        className: 'calendar-info',
        text: `${calendar.provider ?? ''}${
          calendar.folder ? ` · ${calendar.folder}` : ''
        } · ${accessModeLabel(calendar.accessMode)}${statusText}${lastSyncText}`,
      }),
      el('div', {
        className: 'calendar-actions',
        children: [
          ...(onPatchAccess ? [accessMenu(calendar, busyIds, onPatchAccess)] : []),
          syncButton(calendar, busyIds, onSync),
          deleteButton(calendar, busyIds, onDelete),
        ],
      }),
    ],
  });
}

/** Список подключений — строкой на каждое подключение. */
export function renderCalendarList({ state, onRetry, onSync, onDelete, onPatchAccess = null }) {
  const statusLines = syncStatusBlock(state);
  const actionErrorEl = actionErrorBlock(state);
  const top =
    (statusLines ? el('div', { className: 'calendar-status', children: [statusLines] }) : null) ||
    actionErrorEl;

  if (state.loading && state.calendars.length === 0) {
    return top
      ? el('div', { children: [top, loadingBlock('Загружаем календари…')] })
      : loadingBlock('Загружаем календари…');
  }

  // Ошибка показывается всегда, когда она есть (находка 5 ревью t_f39c53e5):
  // при неудачном reload() поверх непустого списка список остаётся, а ошибка —
  // добавляется. На пустом списке рисуется только блок ошибки — он заменяет
  // «Календари не подключены» и не прячет то, чего ещё нет.
  if (state.error) {
    const list = state.calendars.length
      ? el('ul', {
          className: 'calendar-list',
          children: state.calendars.map((calendar) =>
            renderCalendarRow(calendar, state.busyIds, onSync, onDelete, onPatchAccess),
          ),
        })
      : null;
    const errorBlockEl = errorBlock(state.error, { onRetry, title: 'Не удалось показать календари' });
    // top («Синхронизация запущена») идёт перед ошибкой — находка 5 ревью
    // t_f39c53e5: ошибка повторной загрузки оставляет уже показанный список.
    const errorsChildren = [top ?? null, errorBlockEl, list].filter(Boolean);
    return errorsChildren.length === 1
      ? errorsChildren[0]
      : el('div', { className: 'calendar-list-with-error', children: errorsChildren });
  }

  const bottom = top
    ? el('div', { children: [top] })
    : null;

  if (state.calendars.length === 0) {
    return state.error && !top
      ? errorBlock(state.error, { onRetry, title: 'Не удалось показать календари' })
      : el('div', { children: [top ?? null, emptyBlock({ title: 'Календари не подключены', hint: 'Подключение появится здесь, когда вы добавите календарь.' })] });
  }

  return bottom || state.error
    ? el('div', { className: 'calendar-list-with-error', children: [bottom ?? null, el('ul', { className: 'calendar-list', children: state.calendars.map((calendar) => renderCalendarRow(calendar, state.busyIds, onSync, onDelete, onPatchAccess)) })] })
    : el('ul', { className: 'calendar-list', children: state.calendars.map((calendar) => renderCalendarRow(calendar, state.busyIds, onSync, onDelete, onPatchAccess)) });
}

/** Форма подключения CalDAV. */
export function renderConnectionForm({ state, onConnect, onChange, connectMessage }) {
  const addressField = el('label', {
    className: 'field',
    children: [
      el('span', { text: 'Адрес сервера' }),
      el('input', {
        attrs: {
          type: 'url',
          placeholder: 'https://caldav.icloud.com',
          value: state.baseUrl,
          autocomplete: 'off',
          'data-role': 'address',
        },
        on: { input: (event) => { onChange('baseUrl', event.target.value); } },
      }),
    ],
  });

  const loginField = el('label', {
    className: 'field',
    children: [
      el('span', { text: 'Логин' }),
      el('input', {
        attrs: {
          type: 'text',
          placeholder: 'Apple ID',
          value: state.username,
          autocomplete: 'off',
          'data-role': 'username',
        },
        on: { input: (event) => { onChange('username', event.target.value); } },
      }),
    ],
  });

  const passwordField = el('label', {
    className: 'field',
    children: [
      el('span', { text: 'Пароль' }),
      el('input', {
        attrs: {
          type: 'password',
          placeholder: 'пароль приложения',
          value: state.secret,
          autocomplete: 'current-password',
          'data-role': 'secret',
        },
        on: { input: (event) => { onChange('secret', event.target.value); } },
      }),
    ],
  });

  const button = el('button', {
    className: 'button',
    text: state.connecting ? 'Подключаем…' : 'Подключить',
    attrs: { type: 'button', 'data-role': 'connect', disabled: state.connecting ? 'disabled' : null },
    on: { click: () => onConnect() },
  });

  const mode = state.accessMode ?? 'write';
  const modeField = el('div', {
    className: 'field access-mode-field',
    attrs: { role: 'radiogroup', 'aria-label': 'Права доступа к календарю', 'data-role': 'access-mode' },
    children: [
      el('span', { className: 'field-label', text: 'Права доступа' }),
      ...ACCESS_MODES.map((item) => {
        const radio = el('input', {
          className: 'access-mode-radio',
          attrs: { type: 'radio', name: 'accessMode', value: item.id, 'data-role': `access-${item.id}` },
          on: { change: (event) => { if (event.target.checked) onChange('accessMode', item.id); } },
        });
        radio.checked = mode === item.id;
        return el('label', {
          className: `access-mode-option${mode === item.id ? ' active' : ''}`,
          children: [
            radio,
            el('span', {
              className: 'access-mode-text',
              children: [
                el('span', { className: 'access-mode-title', text: item.label }),
                el('span', { className: 'access-mode-hint', text: item.hint }),
              ],
            }),
          ],
        });
      }),
    ],
  });

  const children = [
    el('p', { className: 'state-hint', text: CONNECTION_HINT }),
    addressField,
    loginField,
    passwordField,
    modeField,
    button,
  ];

  if (state.connectError) {
    children.push(
      el('p', {
        className: 'state state-error',
        text: connectMessage(state.connectError),
        attrs: { role: 'alert' },
      }),
    );
    // Для 401 — общая подсказка «откройте Mini App заново» (находка 4 ревью
    // t_f39c53e5): errorBlock добавляет её сам, но здесь мы рисуем текст вручную,
    // поэтому отдельной строкой, только когда сессия устарела.
    if (state.connectError.needsReauth) {
      children.push(
        el('p', {
          className: 'state-hint',
          text: 'Откройте Mini App заново — вход устарел.',
        }),
      );
    }
  }

  return el('form', {
    className: 'connection-form',
    attrs: { noValidate: true },
    on: {
      submit: (event) => {
        event.preventDefault();
        onConnect();
      },
    },
    children,
  });
}
