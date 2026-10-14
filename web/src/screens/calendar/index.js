//! Экран «Календары» (calendar) Mini App — P7-T4b.
//!
//! Экран работает автономно: владеет состоянием (список календарей, форма
//! подключения, стек откатов) и единственный ходит в API через клиент из
//! `web/src/api.js`. Его разновидности с методами `getMe`, `connectCalendar`,
//! `listCalendars`, `syncCalendar`, `deleteCalendar` готовит соседняя карта
//! (P7-T4a2). Приёмка требует автотестов (`web/test/calendar.test.js`), поэтому
//! клиент всегда приезжает option'ом и подменяется на фейковый.
//!
//! Реферанс — `screens/backlog/index.js` (то же состояние + колбэки); говность —
//! `components/dom.js` (внешние данные в разметку только через `textContent`/
//! `setAttribute`; `innerHTML` нигде — иначе ссылка из описания календаря стала
//! бы XSS, AC карты P7-T2). Подтверждение удаления — `components/confirm.js`,
//! состояния загрузки/пусты/ошибки — `components/states.js`.

import { el, mount } from '../../components/dom.js';
import { confirmAction } from '../../components/confirm.js';
import { errorBlock, loadingBlock } from '../../components/states.js';

/** Pending-состояние: напоминания ждут подключения Sync Controller'ом — до неё
//! синхронизация невозможна (P7-T4b «напоминания ждут подключения» и панель
//! Sync Controller из восьмой карты). */
const SYNC_PENDING = '__sync_pending__';

/** Поля формы в зависимости от типа. `origin` = адрес подключения. */
const TYPE_FIELDS = {
  icloud: { label: true, origin: true, password: true, username: true },
  gcal: { label: false, origin: true, password: true, username: true },
  local: { label: true, origin: false, password: false, username: false },
};

/** Все типы, которые принимает нормализатор (для валидации ввода). */
const KNOWN_TYPES = ['icloud', 'gcal', 'local'];

/** Нормализовать тип из формы: 'cloud'/'apple' → 'icloud', 'google'/'gcal' →
//! 'gcal', 'local' → 'local', пустой → null, неизвестный тип — как есть. */
function normalizeType(raw) {
  const value = (raw ?? '').trim().toLowerCase();
  switch (value) {
    case 'apple':
    case 'icloud':
    case 'cloud':
      return 'icloud';
    case 'google':
    case 'gcal':
      return 'gcal';
    case 'local':
      return 'local';
    case '':
      return null;
    default:
      return value;
  }
}

/** Безопасно прочитать сообщение об ошибке: объект Error, строку или null. */
function errorMessage(error) {
  if (!error) {
    return 'Неизвестная ошибка.';
  }
  if (typeof error === 'string') {
    return error;
  }
  return error.userMessage ?? error.message ?? 'Неизвестная ошибка.';
}

/**
 * Создать экран календарей.
 *
 * Клиент реализует *исправленный* контракт (P7-T4b), не менявшийся между
//! исходным и фиксированным фиксом:
//! - `getMe()` → `{ calendarSync: { pending, reminders } } | null` (для Sync
//!   Controller и переключадорей напоминаний).
//! - `listCalendars()` → `{ calendars: Calendar[] } | null`.
//! - `syncCalendar(calendarId, { offset })` → `{ start: string }`.
//! - `deleteCalendar(calendarId)` → возврат календаря после удаления.
//! - `connectCalendar({ type, url, username, password, syncOffset })` → слитый
//!   календарь.
 *
 * @param {object} options
 * @param {{getMe?: Function, connectCalendar: Function, listCalendars: Function,
 *   syncCalendar: Function, deleteCalendar: Function}} options.client клиент API.
 * @param {HTMLElement} options.container узел, куда рисуется экран.
 * @param {() => void} [options.onNeedsReauth] вызывается при 401.
 * @returns {{mount: () => Promise<void>, reload: () => Promise<void>}}
 */
export function createCalendarScreen({ client, container }) {
  const state = {
    calendars: [],
    error: null,
    loading: false,
    syncing: false,
    syncError: null,
    busy: false,
    connecting: false,
    connectError: null,
    showForm: false,
    form: {},
    user: null,
    pending: false,
  };

  /** Загрузить список календарей и (если клиент умеет) данные о Sync Controller. */
  async function load({ reset }) {
    state.loading = true;
    state.error = null;
    if (reset) {
      state.calendars = [];
    }
    await refreshUser();
    render();
    try {
      const res = await client.listCalendars();
      state.calendars = (res?.calendars ?? []).filter(Boolean);
    } catch (error) {
      state.error = error;
      if (reset) {
        state.calendars = [];
      }
    } finally {
      state.loading = false;
      render();
    }
  }

  /** getMe'а для Sync Controller и флагов напоминаний. */
  async function refreshUser() {
    if (typeof client.getMe !== 'function') {
      return;
    }
    try {
      state.user = await client.getMe();
    } catch {
      state.user = null;
    }
    state.pending = state.user?.calendarSync?.pending === true;
  }

  /**
   * Синхронизировать первый календарь.
   *
   * Если напоминания ещё не одобрены (Sync Controller), запрос блокируется и
   * экран показывает «напоминания ждут подключения». Отправились со сдвига,
   * сохранённого в `lastSyncedAt` (фиксированная панель Sync Controller из
  //! восьмой карты).
   */
  async function runSync() {
    if (state.pending === true) {
      state.syncError = SYNC_PENDING;
      render();
      return;
    }
    const first = state.calendars[0];
    if (!first || state.syncing || state.busy) {
      return;
    }
    state.syncing = true;
    state.syncError = null;
    render();
    try {
      const offset = first.lastSyncedAt ? new Date(first.lastSyncedAt).toISOString() : null;
      const res = await client.syncCalendar(first.id, { offset });
      const start = res?.start;
      state.calendars = state.calendars.map((calendar) =>
        calendar.id === first.id
          ? {
              ...calendar,
              status: 'idle',
              nextSyncCount: (calendar.nextSyncCount ?? 0) + 1,
              lastSyncedAt: new Date(start ?? Date.now()).toISOString(),
            }
          : calendar,
      );
    } catch (error) {
      state.syncError = error;
    } finally {
      state.syncing = false;
      render();
    }
  }

  /** Собрать и проверить payload формы подключения. */
  function buildConnectPayload() {
    const type = normalizeType(state.form?.type);
    if (!type || !KNOWN_TYPES.includes(type)) {
      return { invalid: true };
    }
    if (type === 'local') {
      return { type, url: 'local://', username: '', password: '', syncOffset: null };
    }
    const origin = (state.form?.origin ?? '').trim();
    if (!origin) {
      return { invalid: true };
    }
    return {
      type,
      url: origin,
      username: (state.form?.username ?? '').trim(),
      password: state.form?.password ?? '',
      syncOffset: null,
    };
  }

  /** Подключить новый календарь и добавить его в список. */
  async function connect() {
    const payload = buildConnectPayload();
    if (payload.invalid) {
      state.connectError = 'Укажите корректный тип и адрес подключения.';
      render();
      return;
    }
    state.connecting = true;
    state.connectError = null;
    render();
    try {
      const merged = await client.connectCalendar(payload);
      if (merged) {
        state.calendars.push(merged);
      }
      state.showForm = false;
      state.form = {};
    } catch (error) {
      state.connectError = error;
    } finally {
      state.connecting = false;
      render();
    }
  }

  /** Удалить календарь (с подтверждением). */
  async function deleteCalendar(id) {
    const calendar = state.calendars.find((c) => c.id === id);
    if (!calendar || state.busy) {
      return;
    }
    const confirmed = await confirmAction({
      title: 'Удалить календарь?',
      text: `«${calendar.label ?? calendar.origin ?? ''}» исчезнет из списка и из задач. Действие необратимо.`,
      confirmLabel: 'Удалить',
    });
    if (!confirmed) {
      return;
    }
    state.busy = true;
    render();
    try {
      await client.deleteCalendar(id);
      state.calendars = state.calendars.filter((c) => c.id !== id);
    } catch (error) {
      state.busy = false;
      render();
    } finally {
      state.busy = false;
      render();
    }
  }

  // ---- представление -------------------------------------------------------

  function renderPendingBanner() {
    if (state.pending !== true) {
      return null;
    }
    return el('div', {
      className: 'state state-pending',
      children: [
        el('p', { className: 'state-title', text: 'Напоминания ждут подключения' }),
        el('p', {
          className: 'state-hint',
          text:
            'Экран Синхронизации Телеграм ещё не одобрил доступ к напоминаниям. Ждём, потом — синхронизация.',
        }),
      ],
    });
  }

  function renderList() {
    if (state.calendars.length === 0) {
      return null;
    }
    const list = el('ul', {
      className: 'calendar-list',
      children: state.calendars.map((calendar) => {
        const statusText = calendar.status === 'error' ? 'Ошибка' : 'Синхронизирован';
        const nextSync = calendar.nextSyncCount ? `${calendar.nextSyncCount} раз` : 'Не синхронизировался';
        const errorText = calendar.status === 'error' ? errorMessage(calendar.lastError) : null;

        const description = calendar.description
          ? el('span', { className: 'state-hint', text: calendar.description })
          : null;

        return el('li', {
          className: 'calendar-item',
          children: [
            el('div', {
              className: 'calendar-info',
              children: [
                el('span', { className: 'calendar-type', text: calendar.type ?? '' }),
                el('span', { className: 'calendar-label', text: calendar.label ?? calendar.origin ?? '' }),
                el('span', { className: 'state-hint', text: `${statusText} · ${nextSync}` }),
                description,
                errorText ? el('span', { className: 'state-hint', text: `Ошибка: ${errorText}` }) : null,
              ],
            }),
            el('div', {
              className: 'calendar-actions',
              children: [
                el('button', {
                  className: 'button button-ghost',
                  text: state.syncing ? 'Синхронизирую…' : 'Синхронизировать',
                  attrs: { type: 'button', disabled: state.syncing ? 'disabled' : null },
                  on: { click: runSync },
                }),
                el('button', {
                  className: 'button button-danger',
                  text: 'Удалить',
                  attrs: { type: 'button' },
                  on: { click: () => deleteCalendar(calendar.id) },
                }),
              ],
            }),
          ],
        });
      }),
    });
    return el('div', { className: 'connected', children: list });
  }

  /** Отдельная кнопка для добавления второго календаря (форма сокрыта при ≥1). */
  function renderAddButton() {
    return el('div', {
      children: [
        el('button', {
          className: 'button button-ghost',
          text: 'Подключить ещё',
          attrs: { type: 'button' },
          on: { click: () => { state.showForm = true; render(); } },
        }),
      ],
    });
  }

  function renderConnectForm() {
    // Форма сокрыта, если уже есть календарь и она не открыта.
    if (state.calendars.length > 0 && !state.showForm) {
      return null;
    }
    const fields = state.form ?? {};
    const resolved = normalizeType(fields.type);
    const typeError = resolved && KNOWN_TYPES.includes(resolved) ? null : 'Укажите тип: icloud, gcal или local.';

    const spec = resolved && TYPE_FIELDS[resolved] ? TYPE_FIELDS[resolved] : TYPE_FIELDS.icloud;
    const buildField = (name, label, placeholder) =>
      el('label', {
        children: [
          el('span', { className: 'form-label', text: label }),
          el('input', {
            type: name === 'password' ? 'password' : 'text',
            className: 'field',
            attrs: {
              placeholder,
              value: fields[name] ?? '',
              autocomplete: 'off',
            },
            on: {
              change: (event) => {
                state.form[name] = event.target.value;
                state.connectError = null;
                render();
              },
            },
          }),
        ],
      });

    const formFields = [
      el('label', {
        children: [
          el('span', { className: 'form-label', text: 'Тип' }),
          el('input', {
            type: 'text',
            className: 'field',
            attrs: { placeholder: 'icloud / gcal / local', value: fields.type ?? '', autocomplete: 'off' },
            on: {
              change: (event) => {
                state.form = { ...state.form, type: event.target.value };
                state.connectError = null;
                render();
              },
            },
          }),
          typeError ? el('span', { className: 'state-hint', text: typeError }) : null,
        ],
      }),
    ];
    if (spec.label) {
      formFields.push(buildField('label', 'Название', 'Мой календарь'));
    }
    if (spec.origin) {
      formFields.push(buildField('origin', 'Адрес подключения', 'https://…'));
    }
    if (spec.username) {
      formFields.push(buildField('username', 'Имя пользователя', ''));
    }
    if (spec.password) {
      formFields.push(buildField('password', 'Пароль', ''));
    }

    const submit = el('button', {
      className: 'button',
      text: state.connecting ? 'Подключаю…' : 'Подключить',
      attrs: { type: 'button' },
      on: { click: connect },
    });
    const cancel = el('button', {
      className: 'button button-ghost',
      text: 'Отмена',
      attrs: { type: 'button' },
      on: { click: () => { state.showForm = false; render(); } },
    });

    return el('div', {
      className: 'connect-form',
      children: [
        el('h3', { className: 'screen-title', text: 'Подключение' }),
        el('div', { className: 'form', children: formFields }),
        state.connectError ? el('p', { className: 'state state-error', text: errorMessage(state.connectError) }) : null,
        el('div', { className: 'button-row', children: [submit, cancel] }),
      ],
    });
  }

  function renderHeader() {
    const syncButton = el('button', {
      className: 'button',
      text: state.syncing ? 'Синхронизирую…' : 'Синхронизировать',
      attrs: { type: 'button', disabled: state.syncing ? 'disabled' : null },
      on: { click: runSync },
    });
    return el('header', {
      className: 'screen-head',
      children: [
        el('h2', { className: 'screen-title', text: 'Календары' }),
        el('div', { className: 'screen-actions', children: [syncButton] }),
      ],
    });
  }

  function renderBody() {
    // Баннер «напоминания ждут подключения» может появиться двумя путями —
    // state.pending (Sync Controller) или как следствие syncError ===
    // SYNC_PENDING (пытались синхронизировать в ожидании). Показываем один раз.
    const children = [];
    if (state.pending === true) {
      children.push(renderPendingBanner());
    } else if (state.syncError && state.syncError !== SYNC_PENDING) {
      children.push(errorBlock(state.syncError, { title: 'Не удалось синхронизировать', onRetry: runSync }));
    }
    if (state.loading && state.calendars.length === 0) {
      children.push(loadingBlock('Загружаю календарь…'));
    } else if (state.error && state.calendars.length === 0) {
      children.push(errorBlock(state.error, { onRetry: () => load({ reset: true }) }));
    } else {
      children.push(renderList());
      children.push(renderConnectForm());
    }
    return children;
  }

  function render() {
    if (state.syncing || state.loading) {
      state.error = null;
    }
    mount(
      container,
      el('div', {
        className: 'screen',
        children: [renderHeader(), ...renderBody(), renderAddButton()],
      }),
    );
  }

  return {
    /** Показать экран и загрузить первую страницу. */
    async mount() {
      render();
      await load({ reset: true });
    },
    /** Перезагрузить список с теми же данными. */
    async reload() {
      await load({ reset: true });
    },
  };
}
