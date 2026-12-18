// web/src/screens/calendar/index.js
// Экран «Календарь» Mini App — P7-T4c-1, P7-T4c-2 и P7-T4c-3.
//
// Показывает список подключённых календарей и три состояния: загрузка, пустой
// список, ошибка. Здесь же — форма подключения (P7-T4c-2): три поля (адрес,
// логин, пароль) и кнопка «Подключить». Синхронизация (P7-T4c-3) запускает
// задачу на сервере без подтверждения, отключение — только после диалога
// confirmAction, поэтому в форме нет доступа к уже подключённым календарям.
//
// Единственный ход в API — `client.listCalendars()`, `client.connectCalendar()`,
// `client.syncCalendar()` и `client.deleteCalendar()` (`web/src/api.js`). Данные
// (названия провайдеров, папок, время синхронизации) и текст отказа попадают в
// разметку только через `textContent` — требование по XSS из ТЗ, как в остальных
// экранах (components/dom.js). Секреты (пароли) в текст не пишем.

import { el, formatFull, mount } from '../../components/dom.js';
import { emptyBlock, errorBlock, loadingBlock } from '../../components/states.js';
import { confirmAction } from '../../components/confirm.js';
import { createDataLayer } from '../../offline/data.js';

/** Текстовая подсказка над формой подключения. */
const CONNECTION_HINT =
  'Для iCloud адрес https://caldav.icloud.com, логин — Apple ID, пароль — пароль приложения.';

/**
 * Разобрать отказ подключения в текст рядом с формой (экспорт — для испытания).
 *
 * `||`, а не `??`: отказ бывает с пустым `message` (422/409/401 с пустым телом),
 * и `??` пропустил бы пустую строку как значение — человек увидел бы молчащую форму.
 */
export function connectMessage(error) {
  return error?.userMessage || error?.message || 'Неизвестная ошибка.';
}

/**
 * Создать экран «Календарь».
 *
 * @param {object} options
 * @param {{ listCalendars: Function, connectCalendar: Function }} options.client клиент API (api.js).
 * @param {object} [options.data] слой данных (offline/data.js); дефолт — над клиентом.
 * @param {HTMLElement} options.container узел, где рисуется экран.
 * @returns {{ mount: () => Promise<void>, reload: () => Promise<void>}}
 */
export function createCalendarScreen({ client, container, data = null }) {
  // Через слой данных (ТЗ §5.3): календари — сетевые сущности, но всё же
  // читаются через слой (а не напрямую из fetch).
  const dataLayer = data ?? createDataLayer({ api: client });
  const state = {
    calendars: [],
    loading: false,
    error: null,
    // Поля формы подключения.
    connecting: false,
    baseUrl: '',
    username: '',
    secret: '',
    connectError: null,
    // Множество id, по которым сейчас идёт запрос синхронизации/отключения
    // (P7-T4c-3). Показывает флаг занятости и блокирует повторный вызов по тому
    // же подключению пока идёт запрос. Скаляр busyId выше (ниже удалён) не держал
    // охрану при перекрытых запросах по разным подключениям — находка ревью.
    busyIds: new Set(),
    // Текст отказа sync/delete: показывает пользователю текст отказа, пока
    // идёт запрос (находка ревью — отказывал sync/delete молча, строка
    // замерзала). Пустой — отказа нет.
    actionError: null,
    // Идентификатор последнего успешно запущенного подключения — для текста
    // «Синхронизация запущена» (P7-T4c-3).
    syncedId: null,
  };

  /** Загрузить список календарей через слой данных (offline/data.js). */
  async function load() {
    state.loading = true;
    state.error = null;
    render();
    try {
      const { calendars } = await dataLayer.loadCalendars();
      state.calendars = calendars ?? [];
    } catch (error) {
      state.error = error;
    } finally {
      state.loading = false;
      render();
    }
  }

  /** Отправить заявку на подключение: `connectCalendar` с полем `secret`. */
  async function connect() {
    if (state.connecting) {
      return;
    }
    state.connecting = true;
    state.connectError = null;
    render(); // «Подключаем…» — показываем, что идёт работа, но поля не трогаем

    let connected = false;
    try {
      await client.connectCalendar({
        provider: 'caldav',
        baseUrl: state.baseUrl,
        username: state.username,
        secret: state.secret,
      });
      // Успех — очищаем форму, список перечитает load() и сам отрисует экран.
      // `reload` — метод возвращаемого объекта, а не замыкания connect(): голое
      // `reload()` здесь давало ReferenceError (блокирующее ревью t_f39c53e5).
      connected = true;
      state.baseUrl = '';
      state.username = '';
      state.secret = '';
    } catch (error) {
      // 422/409/401 и отказ без сообщения — текст рядом с формой, поля не трогаем.
      // Храним нормализованный объект, а не сырое значение отказа: `if
      // (state.connectError)` в форме должно быть истинным даже когда клиент
      // отверг запрос без объекта ошибки (находка 3 ревью t_f39c53e5). `needsReauth`
      // держим отдельно, чтобы для 401 добавить общую подсказку (находка 4).
      state.connectError = {
        message: connectMessage(error),
        needsReauth: Boolean(error?.needsReauth),
      };
    } finally {
      // Флаг снимаем **до** отрисовки: иначе кнопка осталась бы «Подключаем…» и
      // disabled до следующего render, а его в успешном пути больше нет.
      state.connecting = false;
    }

    if (connected) {
      await load();
    } else {
      render();
    }
  }

  /** Кнопка «Синхронизировать» для подключения (P7-T4c-3). */
  function syncButton(id) {
    const busy = state.busyIds.has(id);
    return el('button', {
      className: 'button',
      text: busy ? 'Синхронизируем…' : 'Синхронизировать',
      attrs: { type: 'button', 'data-role': 'sync', disabled: busy ? 'disabled' : null },
      on: { click: () => syncCalendar(id) },
    });
  }

  /** Кнопка «Отключить» для подключения (P7-T4c-3): действует только после confirmAction. */
  function deleteButton(id) {
    const busy = state.busyIds.has(id);
    return el('button', {
      // Строка «Отключить» опасна для пользователя — помечаем button-danger как
      // у подтверждающей кнопки диалога (находка 8 ревью).
      className: 'button button-danger',
      text: busy ? 'Отключаем…' : 'Отключить',
      attrs: { type: 'button', 'data-role': 'delete', disabled: busy ? 'disabled' : null },
      on: { click: () => deleteCalendar(id) },
    });
  }

  /** Строка подключения: провайдер, папка, активность, последние синхронизации. */
  function renderCalendarRow(calendar) {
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
          }${statusText}${lastSyncText}`,
        }),
        el('div', {
          className: 'calendar-actions',
          children: [syncButton(calendar.id), deleteButton(calendar.id)],
        }),
      ],
    });
  }

  /** Синхронизировать подключение (P7-T4c-3): запустить задачу на сервере, потом перезагрузить. */
  async function syncCalendar(id) {
    // Гвард (находка ревью 2/3): по занятому подключению повтор не идёт — как
    // программно, так и через disabled-кнопку. Скаляр busyId не держал охрану
    // при перекрытых запросах по разным подключениям.
    if (state.busyIds.has(id)) {
      return;
    }
    // Очищаем прошлый текст запуска и ставим флаг занятости до запроса.
    state.syncedId = null;
    state.actionError = null;
    state.busyIds.add(id);
    render();
    let rejected = false;
    try {
      await client.syncCalendar(id);
    } catch (error) {
      // Отказ (409/422/401): показываем текст из userMessage/message (находка ревью 1),
      // состояние экрана не сбрасываем, список не перезагружаем.
      rejected = true;
      state.actionError = error?.userMessage || error?.message || 'Неизвестная ошибка.';
    } finally {
      // busyIds снимаем до перерисовки: кнопка должна снова нажаться.
      state.busyIds.delete(id);
    }
    // Перерисовываем экран (находка ревью 1): после отказа строка не замерзает —
    // иначе disabled-кнопка не получала бы кликов, а reload() вызывал бы sync.
    render();
    // Успех — запоминаем, что синхронизация запущена, чтобы показать текст,
    // и перезагружаем список, чтобы обновить время последней синхронизации.
    if (!rejected) {
      state.syncedId = id;
      await load();
    }
  }

  /** Отключить подключение (P7-T4c-3): запросить confirmAction, затем только DELETE. */
  async function deleteCalendar(id) {
    if (state.busyIds.has(id)) {
      return;
    }
    state.syncedId = null;
    state.actionError = null;
    state.busyIds.add(id);
    render();
    let rejected = false;
    try {
      const confirmed = await confirmAction({
        title: 'Отключить календарь?',
        text: 'События этого календаря перестанут синхронизироваться.',
        confirmLabel: 'Отключить',
      });
      if (!confirmed) {
        // Одно нажатие «Отмена» — ничего не удаляем. Убрали ранний return:
        // иначе строка замерзает до следующего reload()/перерисовки —
        // кнопка «Отключить/Синхронизировать» остаётся disabled.
        rejected = true;
      } else {
        await client.deleteCalendar(id);
      }
    } catch (error) {
      // Отказ (409/422/401): показываем текст из userMessage/message (находка ревью 1).
      rejected = true;
      state.actionError = error?.userMessage || error?.message || 'Неизвестная ошибка.';
    } finally {
      // busyIds снимаем в finally — кнопка снова нажата (флаг занятости).
      state.busyIds.delete(id);
    }
    if (rejected) {
      // Перерисовываем экран (находка ревью 1): после отказа кнопка не замерзает.
      render();
      return;
    }
    await load();
  }

  /** Расписать список подключений — строкой на каждое подключение. */
  function renderList() {
    const statusLines = syncStatusBlock();
    const actionErrorEl = actionErrorBlock();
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
            children: state.calendars.map((calendar) => renderCalendarRow(calendar)),
          })
        : null;
      const errorBlockEl = errorBlock(state.error, { onRetry: () => load(), title: 'Не удалось показать календари' });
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
        ? errorBlock(state.error, { onRetry: () => load(), title: 'Не удалось показать календари' })
        : el('div', { children: [top ?? null, emptyBlock({ title: 'Календари не подключены', hint: 'Подключение появится здесь, когда вы добавите календарь.' })] });
    }

    return bottom || state.error
      ? el('div', { className: 'calendar-list-with-error', children: [bottom ?? null, el('ul', { className: 'calendar-list', children: state.calendars.map((calendar) => renderCalendarRow(calendar)) })] })
      : el('ul', { className: 'calendar-list', children: state.calendars.map((calendar) => renderCalendarRow(calendar)) });
  }

  /** Блок над списком: текст «Синхронизация запущена» после успешного запуска задачи (P7-T4c-3). */
  function syncStatusBlock() {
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
  function actionErrorBlock() {
    if (!state.actionError) {
      return null;
    }
    return el('p', {
      className: 'state state-error',
      text: state.actionError,
      attrs: { role: 'alert' },
    });
  }

  /** Форма подключения CalDAV. */
  function connectionForm() {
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
          on: { input: (event) => { state.baseUrl = event.target.value; } },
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
          on: { input: (event) => { state.username = event.target.value; } },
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
          on: { input: (event) => { state.secret = event.target.value; } },
        }),
      ],
    });

    const button = el('button', {
      className: 'button',
      text: state.connecting ? 'Подключаем…' : 'Подключить',
      attrs: { type: 'button', 'data-role': 'connect', disabled: state.connecting ? 'disabled' : null },
      on: { click: () => connect() },
    });

    const children = [
      el('p', { className: 'state-hint', text: CONNECTION_HINT }),
      addressField,
      loginField,
      passwordField,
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
          connect();
        },
      },
      children,
    });
  }

  function render() {
    mount(
      container,
      el('div', {
        className: 'screen',
        children: [
          el('h2', { text: 'Календарь' }),
          renderList(),
          connectionForm(),
        ],
      }),
    );
  }

  return {
    /** Показать экран и загрузить список календарей. */
    async mount() {
      await load();
    },
    /** Перезагрузить список. */
    async reload() {
      await load();
    },
  };
}
