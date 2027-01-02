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
//
// 0.6.6-4: построители секций (форма подключения и список) вынесены в
// `sections.js` — здесь только контроллер: состояние, действия и `render()`.

import { el, mount } from '../../components/dom.js';
import { confirmAction } from '../../components/confirm.js';
import { createDataLayer } from '../../offline/data.js';
import { renderCalendarList, renderConnectionForm, CONNECTION_HINT, ACCESS_MODES } from './sections.js';
import { createPullToRefresh } from '../../components/pull-to-refresh.js';

// Переносим подсказку формы из sections.js, чтобы внешний импорт не менялся.
export { CONNECTION_HINT };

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
  let ptr = null; // pull-to-refresh component
  const state = {
    calendars: [],
    loading: false,
    error: null,
    // Поля формы подключения.
    connecting: false,
    baseUrl: '',
    username: '',
    secret: '',
    accessMode: 'write',
    connectError: null,
    // Множество id, по которым сейчас идёт запрос синхронизации/отключения
    // (P7-T4c-3). Показывает флаг занятости и блокирует повторный вызов по тому
    // же подключению пока идёт запрос. Скалярный busyId не держал охрану при
    // перекрытых запросах по разным подключениям — находка ревью.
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
        accessMode: state.accessMode,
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

  /** Синхронизировать подключение (P7-T4c-3): запустить задачу на сервере, потом перезагрузить. */
  async function syncCalendar(id) {
    // Гвард (находка ревью 2/3): по занятому подключению повтор не идёт — как
    // программно, так и через disabled-кнопку. Скалярный busyId не держал охрану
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

  /**
   * Сменить права у существующего подключения (0.8.0, ТЗ §3.4).
   * Понижение прав подтверждается: события на сервере НЕ удаляются,
   * но при `read`/`write` планир перестаёт записывать/читать часть данных.
   */
  async function patchAccess(calendar, nextMode) {
    if (state.busyIds.has(calendar.id)) return;
    const current = calendar.accessMode ?? 'write';
    if (nextMode === current) return;
    const modeLabel = (id) => ACCESS_MODES.find((m) => m.id === id)?.label ?? id;
    // Понижение = смена режима на «read» или «write» из любого более высокого режима:
    //   • read → write (пропущено чтение), read_write → write (пропущено чтение),
    //   • write → read (пропущена запись), read_write → read (пропущена запись).
    // Блокер 2 ревью t_60c3425c: write → read шёл без confirmAction, потому что
    // проверка ограничивалась current === 'read_write'. Любое понижение до read
    // требует подтверждения с текстом «события на сервере не удаляются».
    const downgrade = (nextMode === 'read' && current !== 'read') || (current === 'read_write' && nextMode === 'write');
    if (downgrade) {
      const confirmed = await confirmAction({
        title: 'Понизить права?',
        text: `Режим сменится на «${modeLabel(nextMode)}». События на сервере не удалятся, но ${
          nextMode === 'read'
            ? 'задачи перестанут записываться в этот календарь'
            : 'занятость перестанет читаться'
        }.`,
        confirmLabel: 'Понизить',
      });
      if (!confirmed) return;
    }
    state.syncedId = null;
    state.actionError = null;
    state.busyIds.add(calendar.id);
    render();
    let rejected = false;
    try {
      await client.patchCalendar(calendar.id, { accessMode: nextMode });
    } catch (error) {
      rejected = true;
      state.actionError = error?.userMessage || error?.message || 'Неизвестная ошибка.';
    } finally {
      state.busyIds.delete(calendar.id);
    }
    if (rejected) { render(); return; }
    await load();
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

  function render() {
    mount(
      container,
      el('div', {
        className: 'screen',
        children: [
          el('h2', { text: 'Календарь' }),
          renderCalendarList({ state, onRetry: () => load(), onSync: (id) => syncCalendar(id), onDelete: (id) => deleteCalendar(id), onPatchAccess: (cal, mode) => patchAccess(cal, mode) }),
          renderConnectionForm({
            state,
            onConnect: () => connect(),
            onChange: (field, value) => { state[field] = value; },
            connectMessage,
          }),
        ],
      }),
    );
  }

  return {
    /** Показать экран и загрузить список календарей. */
    async mount() {
      await load();
      // Инициализировать pull-to-refresh после первого рендера.
      if (!ptr && typeof container !== 'undefined') {
        ptr = createPullToRefresh({
          container,
          onRefresh: async () => {
            await load();
          },
          onSuccess: () => {
            // Успех — индикатор уже скрыт компонентом.
          },
          onError: (error) => {
            // Ошибка — показать уведомление (если нужно).
            console.error('Calendar pull-to-refresh failed:', error);
          },
          isEmpty: () => state.calendars.length === 0,
        });
      }
    },
    /** Перезагрузить список. */
    async reload() {
      await load();
    },
  };
}
