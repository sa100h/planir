// web/src/screens/calendar/index.js
// Экран «Календарь» Mini App — P7-T4c-1.
//
// Показывает список подключённых календарей и три состояния: загрузка, пустой
// список, ошибка. Подключение, синхронизация и отключение — следующие карты
// (T4c-2, T4c-3), поэтому здесь нет кнопки «Подключить» и форм: область ввода
// человека пока пуста.
//
// Единственный ход в API — `client.listCalendars()` (`web/src/api.js`), ответ —
// `{ calendars: [...] }`. Внешние данные (названия провайдеров, папок) попадают в
// разметку только через `textContent` — требование по XSS из ТЗ, как и в остальных
// экранах (components/dom.js).

import { el, mount } from '../../components/dom.js';
import { emptyBlock, errorBlock, loadingBlock } from '../../components/states.js';

/**
 * Создать экран «Календарь».
 *
 * @param {object} options
 * @param {{ listCalendars: Function }} options.client клиент API (api.js).
 * @param {HTMLElement} options.container узел, куда рисуются календари.
 * @returns {{ mount: () => Promise<void>, reload: () => Promise<void>}}
 */
export function createCalendarScreen({ client, container }) {
  const state = {
    calendars: [],
    loading: false,
    error: null,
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

  /** Нарисовать список подключений — строкой на каждое подключение. */
  function renderList() {
    if (state.loading && state.calendars.length === 0) {
      return loadingBlock('Загружаем календари…');
    }
    if (state.error && state.calendars.length === 0) {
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

  function render() {
    mount(
      container,
      el('div', {
        className: 'screen',
        children: [renderList()],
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
