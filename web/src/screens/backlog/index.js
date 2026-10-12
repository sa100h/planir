//! Экран «Задачи» (backlog) Mini App — P7-T2.
//!
//! Экран владеет состоянием (фильтры, страница списка, выбранная задача) и
//! единственный ходит в API через клиент из `web/src/api.js`. Представление —
//! `components/*`, карточка — `task-card.js`. Фильтры и поиск пересобирают запрос
//! (`components/filters.js::buildQuery`), «Показать ещё» догружает страницу по
//! курсору, удаление спрашивает подтверждение (`components/confirm.js`).

import { el, mount } from '../../components/dom.js';
import { confirmAction } from '../../components/confirm.js';
import { buildQuery, createFilterBar, defaultFilters, hasActiveFilters } from '../../components/filters.js';
import { emptyBlock, errorBlock, loadingBlock } from '../../components/states.js';
import { createTaskItem } from '../../components/task-item.js';
import { createTaskCard } from './task-card.js';

const PAGE_LIMIT = 50;

/**
 * Создать экран задач.
 *
 * @param {object} options
 * @param {{get: Function, patch: Function, del: Function}} options.client клиент API.
 * @param {HTMLElement} options.container узел, куда рисуется экран.
 * @param {() => void} [options.onNeedsReauth] вызывается при 401 (по умолчанию — клиент).
 * @returns {{mount: () => Promise<void>, reload: () => Promise<void>}}
 */
export function createBacklogScreen({ client, container }) {
  const state = {
    filters: defaultFilters(),
    tasks: [],
    cursor: null,
    hasMore: false,
    loading: false,
    error: null,
    selected: null,
    busy: false,
    cardError: null,
  };

  async function load({ reset }) {
    state.loading = true;
    state.error = null;
    if (reset) {
      state.cursor = null;
    }
    render();
    try {
      const query = { ...buildQuery(state.filters), limit: PAGE_LIMIT };
      if (state.cursor) {
        query.cursor = state.cursor;
      }
      const page = await client.get('/tasks', { query });
      const tasks = page?.tasks ?? [];
      state.tasks = reset ? tasks : [...state.tasks, ...tasks];
      state.hasMore = Boolean(page?.hasMore);
      state.cursor = page?.cursor ?? (tasks.length ? tasks[tasks.length - 1].id : null);
    } catch (error) {
      state.error = error;
      if (reset) {
        state.tasks = [];
        state.hasMore = false;
      }
    } finally {
      state.loading = false;
      render();
    }
  }

  async function changeStatus(status) {
    const task = state.selected;
    if (!task || state.busy) {
      return;
    }
    state.busy = true;
    state.cardError = null;
    render();
    try {
      const updated = await client.patch(`/tasks/${task.id}/status`, { status });
      state.selected = updated;
      await load({ reset: true });
    } catch (error) {
      state.cardError = error;
    } finally {
      state.busy = false;
      render();
    }
  }

  async function removeSelected() {
    const task = state.selected;
    if (!task || state.busy) {
      return;
    }
    const confirmed = await confirmAction({
      title: 'Удалить задачу?',
      text: `«${task.title ?? ''}» исчезнет из списка и из календаря. Действие необратимо.`,
      confirmLabel: 'Удалить',
    });
    if (!confirmed) {
      return;
    }
    state.busy = true;
    state.cardError = null;
    render();
    try {
      await client.del(`/tasks/${task.id}`);
      state.selected = null;
      await load({ reset: true });
    } catch (error) {
      state.cardError = error;
    } finally {
      state.busy = false;
      render();
    }
  }

  function renderList() {
    if (state.loading && state.tasks.length === 0) {
      return loadingBlock('Загружаю задачи…');
    }
    if (state.error && state.tasks.length === 0) {
      return errorBlock(state.error, { onRetry: () => load({ reset: true }) });
    }
    if (state.tasks.length === 0) {
      return emptyBlock({
        title: 'Задач нет',
        hint: hasActiveFilters(state.filters)
          ? 'Под фильтры ничего не подошло — сбросьте их или измените поиск.'
          : 'Список пуст. Новые задачи появляются из бота и (следующая карта) из Mini App.',
      });
    }

    const list = el('ul', {
      className: 'task-list',
      children: state.tasks.map((task) =>
        createTaskItem(task, {
          onOpen: (opened) => {
            state.selected = opened;
            state.cardError = null;
            render();
          },
        }),
      ),
    });

    const tail = [];
    if (state.hasMore) {
      tail.push(
        el('button', {
          className: 'button button-ghost',
          text: state.loading ? 'Загружаю…' : 'Показать ещё',
          attrs: { type: 'button', disabled: state.loading ? 'disabled' : null },
          on: { click: () => load({ reset: false }) },
        }),
      );
    } else {
      tail.push(el('p', { className: 'state-hint', text: `Показано задач: ${state.tasks.length}` }));
    }
    if (state.loading) {
      tail.unshift(loadingBlock());
    }
    if (state.error) {
      tail.unshift(errorBlock(state.error, { onRetry: () => load({ reset: true }) }));
    }

    return el('div', { children: [list, el('div', { className: 'list-tail', children: tail })] });
  }

  function render() {
    const header = el('header', {
      className: 'screen-head',
      children: [
        el('h2', { className: 'screen-title', text: 'Задачи' }),
        el('div', {
          className: 'screen-actions',
          children: [
            el('button', {
              className: 'button button-ghost',
              text: 'Обновить',
              attrs: { type: 'button', disabled: state.loading ? 'disabled' : null },
              on: { click: () => load({ reset: true }) },
            }),
          ],
        }),
      ],
    });

    if (state.selected) {
      mount(
        container,
        el('div', {
          className: 'screen',
          children: [
            header,
            createTaskCard({
              task: state.selected,
              onBack: () => {
                state.selected = null;
                state.cardError = null;
                render();
              },
              onStatus: changeStatus,
              onDelete: removeSelected,
              busy: state.busy,
              error: state.cardError,
            }),
          ],
        }),
      );
      return;
    }

    mount(
      container,
      el('div', {
        className: 'screen',
        children: [
          header,
          createFilterBar({
            value: state.filters,
            onChange: (next) => {
              state.filters = next;
              load({ reset: true });
            },
          }),
          renderList(),
        ],
      }),
    );
  }

  return {
    /** Показать экран и загрузить первую страницу. */
    async mount() {
      render();
      await load({ reset: true });
    },
    /** Перезагрузить список с теми же фильтрами. */
    async reload() {
      await load({ reset: true });
    },
  };
}
