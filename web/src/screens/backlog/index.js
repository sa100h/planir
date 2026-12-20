//! Экран «Задачи» (backlog) Mini App — P7-T2 + R3.
//!
//! Шапка: «Планир» слева, кнопка поиска справа (SVG 24×24 из icons.js, 0.3.0-6);
//! по тапу раскрывается строка поиска.
//! Ниже — 6 кнопок-фильтров без текста с счётчиком в правом верхнем углу
//! (слайды: список все / пламя P0 / молния P1 / стрелка вверх P2 / часы P3 / галочка).
//! Счётчики приходят с сервера (0.3.0-2) — агрегат по всем задачам пользователя. Список — цветные кнопки задач с датами; выполнение — серые
//! с зачёркиванием. Тап по задаче открывает bottom-sheet редактирования `task-edit.js`.
//!
//! Разделение (карта t_5c4354b1): решения — `logic.js`, шаги потока — `flow.js`,
//! разметка — ниже; здесь связывание. Поиск работает только на клиенте (`filterTasks`),
//! поэтому набор текста в поле поиска не запускает перерисовку шапки — перерисовяется
//! только список, инпут сохраняет фокус.

import { el, mount } from '../../components/dom.js';
import { renderIcon } from '../../components/icons.js';
import { createFilterBar, toBarCounts } from '../../components/filters.js';
import { emptyBlock, errorBlock, loadingBlock } from '../../components/states.js';
import { createTaskItem } from '../../components/task-item.js';
import { createTaskEditSheet, draftFromTask } from '../../components/task-edit.js';
import { createTaskMenuSheet } from '../../components/task-menu-sheet.js';
import { matrixView } from './matrix-view.js';
import { ganttView } from './gantt-view.js';
import { calendarView } from './calendar-view.js';
import {
  daysInMonth,
  emptyHint,
  initialState,
  listPlaceholder,
  shiftMonth,
  tailHint,
  toLocalDay,
  visibleTasks,
} from './logic.js';
import { createDataLayer } from '../../offline/data.js';
import { loadPage } from './flow.js';
import { createBacklogHandlers } from './backlog-handlers.js';
import { createBacklogRenderer } from './backlog-render.js';

/** Допустимые представления экрана «Задачи» — единый источник правды (переключатель в tma.js/nav.js ссылается на этот список). */
export const VIEW_IDS = ['list', 'gantt', 'cal', 'matrix'];

/** Нормализовать id представления к допустимому; неподдерживаемое значение — список. */
export function normalizeView(id) {
  return VIEW_IDS.includes(id) ? id : 'list';
}

/** Разметка строки поиска (шапка, выпадающая панель). */
function searchDrawer(state, { onSearchInput }) {
  const input = el('input', {
    className: 'search-input',
    attrs: {
      type: 'search',
      name: 'q',
      placeholder: 'Найти задачу или #тег…',
      'aria-label': 'Поиск',
      autocomplete: 'off',
      value: state.filters.q,
    },
  });
  input.addEventListener('input', () => {
    onSearchInput(input.value);
  });
  return el('div', { className: 'search-drawer', children: [input] });
}

/** Шапка экрана: заголовок + кнопка поиска; строка поиска — выпадающая панель. */
export function headerView(state, { onSearchToggle, onSearchInput }) {
  return el('header', {
    className: 'screen-head',
    children: [
      el('div', {
        className: 'head-row',
        children: [
          el('h2', { className: 'screen-title', text: 'Планир' }),
          el('button', {
            className: 'icon-search-btn',
            attrs: {
              type: 'button',
              'aria-label': state.searchOpen ? 'Скрыть поиск' : 'Поиск',
              'aria-expanded': state.searchOpen ? 'true' : 'false',
            },
            on: { click: onSearchToggle },
            children: [renderIcon('search')],
          }),
        ],
      }),
      state.searchOpen ? searchDrawer(state, { onSearchInput }) : null,
    ].filter(Boolean),
  });
}

/** Список задач (или заглушка вместо него). */
export function listView(state, { onOpen, onDone, onMenu, onDragAction, onMore, onRetry, onSelectDay, onMonthChange, now }) {
  const placeholder = listPlaceholder(state);
  if (placeholder === 'loading') {
    return loadingBlock('Загружаю задачи…');
  }
  if (placeholder === 'error') {
    return errorBlock(state.error, { onRetry });
  }
  if (placeholder === 'empty') {
    return emptyBlock({ title: 'Задач нет', hint: emptyHint(state.filters, state.tasks) });
  }

  if (state.view === 'gantt') {
    return ganttView(state, { onOpen, now });
  }
  if (state.view === 'cal') {
    return calendarView(state, { onOpen, onSelectDay, onMonthChange, now });
  }

  const visible = visibleTasks(state);
  const body = state.view === 'matrix'
    ? matrixView(state, { onOpen, onDragAction })
    : el('ul', {
        className: 'task-list',
        children: visible.map((task) => createTaskItem(task, { onOpen, onDone, onMenu, onDragAction })),
      });

  const tail = [];
  if (state.offline) {
    // Показано кэшированные данные: человек понимает, что сеть не работает.
    tail.push(el('p', { className: 'state-hint offline-hint', text: 'Офлайн — показан кэш (данные могут быть устаревшими)' }));
  }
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
    tail.push(el('p', { className: 'state-hint', text: tailHint(visible.length) }));
  }

  return el('div', { children: [body, el('div', { className: 'list-tail', children: tail })] });
}

/**
 * Создать экран задач.
 *
 * @param {object} options
 * @param {{get: Function, patch: Function, del: Function}} options.client клиент API.
 * @param {HTMLElement} options.container узел, куда рисуется экран.
 * @param {string} [options.view] начальная раскладка: 'list' (дефолт) или 'matrix'.
 * @returns {{mount: () => Promise<void>, reload: () => Promise<void>}}
 */
export function createBacklogScreen({ client, container, view = 'list', now = () => new Date(), data = null, outbox = null } = {}) {
  const state = initialState();
  // Офлайн-слой данных: read-through кэш над API (ТЗ §5.3). Если не передан —
  // деградированный (без IndexedDB) слой над тем же клиентом.
  const dataLayer = data ?? createDataLayer({ api: client });
  // Поддерживаемые экраном раскладки — VIEW_IDS; любой другой id
  // (например сохранённый ещё не реализованный) — список.
  state.view = normalizeView(view);
  {
    const today = now();
    state.calYear = today.getFullYear();
    state.calMonth = today.getMonth();
    state.calDay = toLocalDay(today.toISOString());
  }
  const ctx = {
    client,
    data: dataLayer,
    state,
    outbox,
    render: () => render(),
  };

  // Справочник категорий — для ячеек «Категория» в форме редактирования.
  // Загружается при каждом открытии формы; ошибка не блокирует форму (теги
  // задачи всегда остаются доступными как чекбоксы из `draft.tags`).
  async function loadCategories() {
    try {
      // Через слой данных (ТЗ §5.3): кэш → сеть; при ошибке сети — кэш + offline.
      const result = await dataLayer.loadCategories();
      state.categories = Array.isArray(result?.categories) ? result.categories : [];
    } catch {
      state.categories = state.categories ?? [];
    }
  }

  // Состояние рендерера доступно обработчикам (они зовут его на каждый рендер).
  const renderer = { render: () => {}, renderList: () => {} };
  const handlers = createBacklogHandlers({
    state,
    ctx,
    container,
    loadCategories,
    render: () => renderer.render(),
    renderList: () => renderer.renderList(),
  });
  const { render, renderList } = createBacklogRenderer({
    container,
    state,
    handlers,
    headerView,
    listView,
    now,
    ctx,
  });
  renderer.render = render;
  renderer.renderList = renderList;

  /** Смена представления; неподдерживаемые id — список. */
  function setView(id) {
    const next = normalizeView(id);
    if (next === state.view) {
      return;
    }
    state.view = next;
    render();
  }

  return {
    /** Переключить вид ('list' | 'gantt' | 'cal' | 'matrix'); неподдерживаемые значения — список. */
    setView,
    /** Показать экран и загрузить первую страницу. */
    async mount() {
      render();
      await loadPage(ctx, { reset: true });
    },
    /** Перезагрузить список с теми же фильтрами. */
    async reload() {
      await loadPage(ctx, { reset: true });
    },
    /** Текущий календарный отчёт (для тестов). */
    get view() { return state.view; },
  };
}
