//! Экран «Задачи» (backlog) Mini App — P7-T2.
//!
//! Экран владеет состоянием (фильтры, страница списка, выбранная задача) и
//! единственный ходит в API через клиент из `web/src/api.js`. Представление —
//! `components/*`, карточка — `task-card.js`. Фильтры и поиск пересобирают запрос
//! (`components/filters.js::buildQuery`), «Показать ещё» догружает страницу по
//! курсору, удаление спрашивает подтверждение (`components/confirm.js`).
//!
//! Разделение (карта t_5c4354b1): решения и склейка страниц — `logic.js`, шаги
//! потока — `flow.js`, разметка — `views.js`; здесь связывание.

import { el, mount } from '../../components/dom.js';
import { createFilterBar } from '../../components/filters.js';
import { emptyBlock, errorBlock, loadingBlock } from '../../components/states.js';
import { createTaskItem } from '../../components/task-item.js';
import { createTaskCard } from './task-card.js';
import { emptyHint, initialState, listPlaceholder, tailHint } from './logic.js';
import { changeSelectedStatus, loadPage, removeSelectedTask } from './flow.js';

/**
 * Отрисовать список задач (или заглушку вместо него).
 *
 * @param {object} state состояние экрана.
 * @param {object} handlers обработчики: `onOpen`, `onMore`, `onRetry`.
 * @returns {HTMLElement}
 */
export function listView(state, { onOpen, onMore, onRetry }) {
  const placeholder = listPlaceholder(state);
  if (placeholder === 'loading') {
    return loadingBlock('Загружаю задачи…');
  }
  if (placeholder === 'error') {
    return errorBlock(state.error, { onRetry });
  }
  if (placeholder === 'empty') {
    return emptyBlock({ title: 'Задач нет', hint: emptyHint(state.filters) });
  }

  const list = el('ul', {
    className: 'task-list',
    children: state.tasks.map((task) => createTaskItem(task, { onOpen })),
  });

  const tail = [];
  if (state.loading) {
    tail.unshift(loadingBlock());
  }
  if (state.error) {
    tail.unshift(errorBlock(state.error, { onRetry }));
  }
  if (state.hasMore) {
    tail.push(
      el('button', {
        className: 'button button-ghost',
        text: state.loading ? 'Загружаю…' : 'Показать ещё',
        attrs: { type: 'button', disabled: state.loading ? 'disabled' : null },
        on: { click: onMore },
      }),
    );
  } else {
    tail.push(el('p', { className: 'state-hint', text: tailHint(state.tasks.length) }));
  }

  return el('div', { children: [list, el('div', { className: 'list-tail', children: tail })] });
}

/** Шапка экрана с кнопкой обновления. */
export function headerView(state, { onRefresh }) {
  return el('header', {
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
            on: { click: onRefresh },
          }),
        ],
      }),
    ],
  });
}

/** Карточка выбранной задачи. */
export function cardView(state, { onBack, onStatus, onDelete }) {
  return createTaskCard({
    task: state.selected,
    onBack,
    onStatus,
    onDelete,
    busy: state.busy,
    error: state.cardError,
  });
}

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
  const state = initialState();
  const ctx = {
    client,
    state,
    render: () => render(),
  };

  const handlers = {
    onOpen: (opened) => {
      state.selected = opened;
      state.cardError = null;
      render();
    },
    onMore: () => loadPage(ctx, { reset: false }),
    onRetry: () => loadPage(ctx, { reset: true }),
    onRefresh: () => loadPage(ctx, { reset: true }),
    onBack: () => {
      state.selected = null;
      state.cardError = null;
      render();
    },
    onStatus: (status) => changeSelectedStatus(ctx, status),
    onDelete: () => removeSelectedTask(ctx),
    onFilters: (next) => {
      state.filters = next;
      loadPage(ctx, { reset: true });
    },
  };

  function render() {
    if (state.selected) {
      mount(
        container,
        el('div', {
          className: 'screen',
          children: [headerView(state, handlers), cardView(state, handlers)],
        }),
      );
      return;
    }
    mount(
      container,
      el('div', {
        className: 'screen',
        children: [
          headerView(state, handlers),
          createFilterBar({ value: state.filters, onChange: handlers.onFilters }),
          listView(state, handlers),
        ],
      }),
    );
  }

  return {
    /** Показать экран и загрузить первую страницу. */
    async mount() {
      render();
      await loadPage(ctx, { reset: true });
    },
    /** Перезагрузить список с теми же фильтрами. */
    async reload() {
      await loadPage(ctx, { reset: true });
    },
  };
}
