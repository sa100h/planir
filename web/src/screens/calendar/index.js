// web/src/screens/calendar/index.js
// Экран «Календарь» Mini App — P7-T4c-1 и P7-T4c-2.
//
// Показывает список подключённых календарей и три состояния: загрузка, пустой
// список, ошибка. Здесь же — форма подключения (P7-T4c-2): три поля (адрес,
// логин, пароль) и кнопка «Подключить». Синхронизация и отключение — следующие
// карты (T4c-3), поэтому в форме нет доступа к уже подключённым календарям.
//
// Единственный ход в API — `client.listCalendars()` и `client.connectCalendar()`
// (`web/src/api.js`). Данные (названия провайдеров, папок) и текст отказы
// попадают в разметку только через `textContent` — требование по XSS из ТЗ, как
// в остальных экранах (components/dom.js). Секреты (пароли) в текст не пишем.

import { el, mount } from '../../components/dom.js';
import { emptyBlock, errorBlock, loadingBlock } from '../../components/states.js';

/** Текстовая подсказка над формой подключения. */
const CONNECTION_HINT =
  'Для iCloud адрес https://caldav.icloud.com, логин — Apple ID, пароль — пароль приложения.';

/** Разобрать отказ подключения в текст рядом с формой. */
function connectMessage(error) {
  return error?.userMessage ?? error?.message ?? 'Неизвестная ошибка.';
}

/**
 * Создать экран «Календарь».
 *
 * @param {object} options
 * @param {{ listCalendars: Function, connectCalendar: Function }} options.client клиент API (api.js).
 * @param {HTMLElement} options.container узел, где рисуется экран.
 * @returns {{ mount: () => Promise<void>, reload: () => Promise<void>}}
 */
export function createCalendarScreen({ client, container }) {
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
  };

  /** Загрузить список календарей через `client.listCalendars()`. */
  async function load() {
    state.loading = true;
    state.error = null;
    render();
    try {
      const res = await client.listCalendars();
      state.calendars = res?.calendars ?? [];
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
    render();
    try {
      await client.connectCalendar({
        provider: 'caldav',
        baseUrl: state.baseUrl,
        username: state.username,
        secret: state.secret,
      });
      // Успех — очищаем форму и перечитываем список.
      state.baseUrl = '';
      state.username = '';
      state.secret = '';
      state.connectError = null;
      await reload();
    } catch (error) {
      // 422/409/401 и прочие отказы — текст рядом с формой, поля не трогаем.
      state.connectError = error;
    } finally {
      state.connecting = false;
      render();
    }
  }

  /** Разписать список подключений — строкой на каждое подключение. */
  function renderList() {
    if (state.loading && state.calendars.length === 0) {
      return loadingBlock('Загружаем календари…');
    }
    if (state.error) {
      return errorBlock(state.error, { onRetry: () => load(), title: 'Не удалось показать календари' });
    }
    if (state.calendars.length === 0) {
      return emptyBlock({
        title: 'Календари не подключены',
        hint: 'Подключение появится здесь, когда вы добавите календарь.',
      });
    }

    return el('ul', {
      className: 'calendar-list',
      children: state.calendars.map((calendar) =>
        el('li', {
          text: `${calendar.provider ?? ''}${calendar.folder ? ` · ${calendar.folder}` : ''}${
            calendar.active === false ? ' (не активен)' : ''
          }`,
        }),
      ),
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
      attrs: { type: 'button', 'data-role': 'connect' },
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
        children: [renderList(), connectionForm()],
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
