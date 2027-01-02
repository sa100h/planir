//! Экран «Задачи» (backlog) Mini App — P7-T2 + R3.
//!
//! Шапка: «Планир» слева, кнопка поиска справа (SVG 24×24 из icons.js, 0.3.0-6);
//! по тапу раскрывается строка поиска.
//! Ниже — 6 кнопок-фильтров без текста с счётчиком в правом верхнем углу
//! (список все / пламя / молния / стрелка вверх / часы / галочка; подписи 0..3 —
//! заголовки квадрантов из осей).
//! Счётчики приходят с сервера (0.3.0-2) — агрегат по всем задачам пользователя. Список — цветные кнопки задач с датами; выполнение — серые
//! с зачёркиванием. Тап по задаче открывает bottom-sheet редактирования `task-edit.js`.
//!
//! Разделение (карта t_5c4354b1): решения — `logic.js`, шаги потока — `flow.js`,
//! разметка — ниже; здесь связывание. Поиск работает только на клиенте (`filterTasks`),
//! поэтому набор текста в поле поиска не запускает перерисовку шапки — перерисовяется
//! только список, инпут сохраняет фокус.

import { el, mount } from '../../components/dom.js';
import { renderIcon } from '../../components/icons.js';
import { createFilterBar, createFilterChips, toBarCounts, loadSavedFilters, saveFilters } from '../../components/filters.js';
import { emptyBlock, errorBlock, loadingBlock } from '../../components/states.js';
import { createTaskItem } from '../../components/task-item.js';
import { createTaskEditSheet, draftFromTask } from '../../components/task-edit.js';
import { createTaskMenuSheet } from '../../components/task-menu-sheet.js';
import { showUndoToast, flushPendingUndo } from '../../components/undo-toast.js';
import { createMonthPickerSheet } from '../../components/month-picker-sheet.js';
import { createPullToRefresh } from '../../components/pull-to-refresh.js';
import { matrixView } from './matrix-view.js';
import { prioritiesForMatrix, PRIORITIES_CHANGED_EVENT } from '../../lib/user-priorities.js';
import { ganttView } from './gantt-view.js';
import { calendarView } from './calendar-view.js';
import {
  daysInMonth,
  emptyHint,
  groupTasksByDate,
  initialState,
  listPlaceholder,
  shiftMonth,
  tailHint,
  toLocalDay,
  uniqueTags,
  visibleTasks,
} from './logic.js';
import { createDataLayer } from '../../offline/data.js';
import { createSubtaskOutbox } from '../../offline/outbox.js';
import {
  doneTask,
  editSelectedTask,
  loadPage,
  removeSelectedTask,
  removeTask,
  rescheduleTomorrow,
  setSelectedStatus,
  setTaskPriority,
  undoTaskPriority,
  undoTaskStatus,
} from './flow.js';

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

/** Шапка экрана: заголовок + кнопки «Обновить» и поиска; строка поиска — выпадающая панель. */
export function headerView(state, { onSearchToggle, onSearchInput, onRefresh }) {
  return el('header', {
    className: 'screen-head',
    children: [
      el('div', {
        className: 'head-row',
        children: [
          el('h2', { className: 'screen-title', text: 'Планир' }),
          el('div', {
            className: 'head-actions',
            children: [
              el('button', {
                className: `icon-refresh-btn${state.loading ? ' spinning' : ''}`,
                attrs: { type: 'button', 'aria-label': 'Обновить', title: 'Обновить' },
                on: { click: () => onRefresh?.() },
                children: [renderIcon('refresh')],
              }),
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
        ],
      }),
      state.searchOpen ? searchDrawer(state, { onSearchInput }) : null,
    ].filter(Boolean),
  });
}

/** Секции списка по датам со сворачиванием (0.7.10). */
function sectionsView(state, visible, { onOpen, onDone, onMenu, onDragAction, onToggleSection, now, priorities, sort }) {
  const moment = typeof now === 'function' ? now() : now;
  return el('div', {
    className: 'task-sections',
    children: groupTasksByDate(visible, moment, sort).map((section) => {
      const collapsed = Boolean(state.collapsedSections?.[section.id]);
      const toggle = el('button', {
        className: 'section-toggle',
        attrs: {
          type: 'button',
          'aria-expanded': collapsed ? 'false' : 'true',
          'data-section-toggle': section.id,
        },
        on: { click: () => onToggleSection?.(section.id) },
        children: [
          el('span', { className: 'section-title', text: `${section.title} (${section.tasks.length})` }),
          el('span', { className: `section-chevron${collapsed ? ' collapsed' : ''}`, children: [renderIcon('chevron-down')] }),
        ],
      });
      return el('section', {
        className: `task-section${collapsed ? ' collapsed' : ''}`,
        attrs: { 'data-section': section.id },
        children: [
          el('h3', { className: 'section-head', children: [toggle] }),
          collapsed
            ? null
            : el('ul', {
                className: 'task-list',
                children: section.tasks.map((task) =>
                  createTaskItem(task, { onOpen, onDone, onMenu, onDragAction, priorities }),
                ),
              }),
        ].filter(Boolean),
      });
    }),
  });
}

/** Список задач (или заглушка вместо него). */
export function listView(state, { onOpen, onDone, onMenu, onDragAction, onMoveTo, onCalendarView, onMonthPicker, onMore, onRetry, onSelectDay, onMonthChange, onToggleSection, now, priorities = null }) {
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
    return ganttView(state, { onOpen, now, priorities });
  }
  if (state.view === 'cal') {
    return calendarView(state, { onOpen, onSelectDay, onMonthChange, onCalendarView, onMonthPicker, now, priorities, busySlots: state.busySlots ?? [] });
  }

  const visible = visibleTasks(state);
  let body;
  if (state.view === 'matrix') {
    body = matrixView(state, { onOpen, onDragAction, onMoveTo, priorities });
  } else if (state.view === 'list' && state.filters.filter !== 'done') {
    // Сортировка внутри секций — выбранная в фильтрах (ревью 0.7.10, п.3).
    body = sectionsView(state, visible, { onOpen, onDone, onMenu, onDragAction, onToggleSection, now, priorities, sort: state.filters.sort });
  } else {
    body = el('ul', {
      className: 'task-list',
      children: visible.map((task) => createTaskItem(task, { onOpen, onDone, onMenu, onDragAction, priorities })),
    });
  }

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

function focusSearchInput(container) {
  // Stub-DOM в испытаниях не предоставляет focus — реальный DOM делает фокус.
  const input = container.querySelector?.('input.search-input');
  input?.focus?.();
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
export function createBacklogScreen({ client, container, view = 'list', now = () => new Date(), data = null, outbox = null, offlineStore = null } = {}) {
  const state = initialState();
  state.filters = loadSavedFilters();
  // Перестроить матрицу (подписи + распределение задач) при смене категорий
  // в настройках: экран «Настройки» пишет localStorage и диспатчит событие.
  if (typeof globalThis.addEventListener === 'function') {
    globalThis.addEventListener(PRIORITIES_CHANGED_EVENT, () => render());
  }
  // Офлайн-слой данных: read-through кэш над API (ТЗ §5.3). Если не передан —
  // деградированный (без IndexedDB) слой над тем же клиентом.
  const dataLayer = data ?? createDataLayer({ api: client });
  // Офлайн-операции подзадач (0.8.0): при офлайне mутации ставятся в outbox.
  // createSubtaskOutbox принимает тот же store, что и createOutbox.
  const subtaskOutbox = (offlineStore && outbox) ? createSubtaskOutbox({ store: offlineStore }) : null;
  // Поддерживаемые экраном раскладки — VIEW_IDS; любой другой id
  // (например сохранённый ещё не реализованный) — список.
  state.view = normalizeView(view);
  {
    const today = now();
    state.calYear = today.getFullYear();
    state.calMonth = today.getMonth();
    state.calDay = toLocalDay(today.toISOString());
    state.calendarView = 'month'; // 0.7.11: сегментированный переключатель «Месяц / Неделя».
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

  /** Загрузить подзадачи открытой карточки (0.8.0); при неудаче — офлайн-заглушка. */
  async function loadSubtasks(task) {
    state.subtasks = null;
    state.subtasksLoading = true;
    try {
      const res = await client.get(`/tasks/${task.id}/subtasks`);
      const list = Array.isArray(res?.subtasks) ? res.subtasks : [];
      if (state.selected?.id === task.id) {
        state.subtasks = list;
      }
      // Кэш подзадач (0.8.0): офлайн открываем карточку — список уже есть.
      if (list.length > 0) {
        dataLayer.putSubtasks?.(task.id, list);
      }
    } catch {
      // Нет сети: читаем кэш подзадач (0.8.0). Пустой кэш — остаётся
      // заглушка «список шагов загрузится при появлении сети».
      try {
        const cached = await dataLayer.getSubtasks?.(task.id);
        if (state.selected?.id === task.id && Array.isArray(cached) && cached.length > 0) {
          state.subtasks = cached.map((s) => ({ ...s, _pending: Boolean(s._pending) }));
        }
      } catch {
        // кэш best effort
      }
    } finally {
      state.subtasksLoading = false;
      if (state.selected?.id === task.id) render();
    }
  }

  const handlers = {
    // Офлайн-путь подзадач (0.8.0): мутации уходят в outbox (state.offline
    // переключается баннером и online/offline-событиями); онлайн — через API.
    subtaskOffline() {
      return Boolean(state.offline) && Boolean(subtaskOutbox?.patchSubtask);
    },
    onOpen: (opened) => {
      state.selected = opened;
      state.editDraft = draftFromTask(opened);
      state.cardError = null;
      state.fieldErrors = {};
      state.subtasks = null;
      render();
      loadSubtasks(opened);
      loadCategories().then(() => {
        if (state.selected) render();
      });
    },
    onMore: () => loadPage(ctx, { reset: false }),
    onRetry: () => loadPage(ctx, { reset: true }),
    onRefresh: () => loadPage(ctx, { reset: true }),
    onStatus: (status) => setSelectedStatus(ctx, status),
    onDelete: () => removeSelectedTask(ctx),
    onDone: (task) => doneTask(ctx, task).then((result) => {
      flushPendingUndo();
      if (result) {
        showUndoToast({
          text: 'Задача выполнена',
          onUndo: () => undoTaskStatus(ctx, result.task, result.prevStatus),
        });
      }
    }),
    onMenu: (task) => {
      state.menuTask = task;
      state.cardError = null;
      render();
    },
    onDragAction: (task, action) => {
      if (action === null) {
        return; // отмена жеста (вне зон / Escape / отмена) — ничего не делаем
      }
      if (action.type === 'priority') {
        setTaskPriority(ctx, task, action.priority).then((result) => {
          flushPendingUndo();
          if (result) {
            showUndoToast({
              text: 'Приоритет изменён',
              onUndo: () => undoTaskPriority(ctx, result.task, result.prevPriority),
              isBusy: () => state.busy,
            });
          }
        });
      } else if (action.type === 'delete') {
        removeTask(ctx, task);
      }
    },
    onMoveTo: (task) => {
      // Клавиатурная альтернатива переносу: открыть меню с квадрантами.
      // Пока — открываем обычное меню задачи (там уже есть приоритет).
      state.menuTask = task;
      state.cardError = null;
      render();
    },
    onMenuEdit: (task) => {
      state.menuTask = null;
      state.cardError = null;
      state.selected = task;
      state.editDraft = draftFromTask(task);
      state.subtasks = null;
      render();
      loadSubtasks(task);
      loadCategories().then(() => {
        if (state.selected) render();
      });
    },
    onMenuPriority: (task, priority) => {
      state.menuTask = null;
      state.cardError = null;
      setTaskPriority(ctx, task, priority).then((result) => {
        flushPendingUndo();
        if (result) {
          showUndoToast({
            text: `Приоритет: ${priority}`,
            onUndo: () => undoTaskPriority(ctx, result.task, result.prevPriority),
            isBusy: () => state.busy,
          });
        }
      });
    },
    onMenuTomorrow: (task) => {
      state.menuTask = null;
      state.cardError = null;
      rescheduleTomorrow(ctx, task).then((result) => {
        if (result) {
          showUndoToast({
            text: 'Перенесено на завтра',
            onUndo: async () => {
              // Undo — вернуть прежний срок (dueAt; сервер знает только его).
              if (result.prevDueAt !== null) {
                await ctx.client.patch(`/tasks/${result.task.id}`, { dueAt: result.prevDueAt });
                render();
              }
            },
          });
        }
      });
    },
    onMenuDone: (task) => {
      state.menuTask = null;
      state.cardError = null;
      doneTask(ctx, task).then((result) => {
        flushPendingUndo();
        if (result) {
          showUndoToast({
            text: 'Задача выполнена',
            onUndo: () => undoTaskStatus(ctx, result.task, result.prevStatus),
          });
        }
      });
    },
    onMenuDelete: (task) => {
      state.menuTask = null;
      state.cardError = null;
      removeTask(ctx, task);
    },
    onMenuClose: () => {
      if (state.menuTask) {
        state.menuTask = null;
        state.cardError = null;
        render();
      }
    },
    // ── 0.8.0: подзадачи открытой карточки ──────────────────────────────────
    // Мутации: онлайн — сразу в API и кэш; офлайн — в outbox (subtask_add/patch/delete).
    // `state.offline` переключается баннером и online/offline-событиями;
    // outbox-постановка идемпотентна (client id), поэтому при онлайне она
    // безвредна — но по умолчанию идём через API, как и было в 0.7.x.
    onSubtaskToggle: (sub, isDone) => {
      if (!state.selected || !Array.isArray(state.subtasks)) return;
      state.subtasks = state.subtasks.map((s) => (s.id === sub.id ? { ...s, isDone } : s));
      const taskId = state.selected.id;
      if (handlers.subtaskOffline()) {
        subtaskOutbox.patchSubtask(sub, { isDone })
          .then(() => dataLayer.putSubtasks(taskId, state.subtasks ?? []))
          .catch(() => {});
      } else {
        client.patch(`/tasks/${taskId}/subtasks/${sub.id}`, { isDone })
          .then(() => dataLayer.putSubtasks(taskId, state.subtasks ?? []))
          .catch(() => {});
      }
      render();
    },
    onSubtaskAdd: (title) => {
      if (!state.selected) return;
      const temp = { id: `tmp-${Date.now()}`, title, isDone: false, position: state.subtasks?.length ?? 0 };
      state.subtasks = [...(state.subtasks ?? []), temp];
      const taskId = state.selected.id;
      if (handlers.subtaskOffline()) {
        // Офлайн: клиентский id для идемпотентности, операция в outbox.
        const clientId = globalThis.crypto?.randomUUID?.() ?? `st-${Date.now().toString(36)}`;
        subtaskOutbox.addSubtask(taskId, title, { id: clientId, position: temp.position })
          .then((local) => {
            if (Array.isArray(state.subtasks)) {
              state.subtasks = state.subtasks.map((s) => (s.id === temp.id ? { ...s, id: local.id, clientId: local.clientId } : s));
              dataLayer.putSubtasks(taskId, state.subtasks);
            }
          })
          .catch(() => {});
      } else {
        client.post(`/tasks/${taskId}/subtasks`, { title })
          .then((created) => {
            if (created?.id && Array.isArray(state.subtasks)) {
              state.subtasks = state.subtasks.map((s) => (s.id === temp.id ? { ...s, id: created.id } : s));
              dataLayer.putSubtasks(taskId, state.subtasks);
            }
          })
          .catch(() => {});
      }
      render();
    },
    onSubtaskDelete: (sub) => {
      if (!state.selected || !Array.isArray(state.subtasks)) return;
      state.subtasks = state.subtasks.filter((s) => s.id !== sub.id);
      const taskId = state.selected.id;
      if (handlers.subtaskOffline()) {
        subtaskOutbox.deleteSubtask(sub)
          .then(() => dataLayer.putSubtasks(taskId, state.subtasks ?? []))
          .catch(() => {});
      } else {
        client.del(`/tasks/${taskId}/subtasks/${sub.id}`)
          .then(() => dataLayer.putSubtasks(taskId, state.subtasks ?? []))
          .catch(() => {});
      }
      render();
    },
    onSubtaskMove: (sub, dir) => {
      if (!state.selected || !Array.isArray(state.subtasks)) return;
      const index = state.subtasks.findIndex((s) => s.id === sub.id);
      const target = index + dir;
      if (index < 0 || target < 0 || target >= state.subtasks.length) return;
      const next = [...state.subtasks];
      [next[index], next[target]] = [next[target], next[index]];
      state.subtasks = next.map((s, i) => ({ ...s, position: i }));
      // Порядок — тоже правка: сохраняем в кэш и (онлайн) в API.
      const moved = state.subtasks.find((s) => s.id === sub.id);
      const taskId = state.selected.id;
      if (!moved || String(moved.id).startsWith('tmp-')) {
        render();
        return;
      }
      if (handlers.subtaskOffline()) {
        subtaskOutbox.patchSubtask(moved, { position: moved.position })
          .then(() => dataLayer.putSubtasks(taskId, state.subtasks ?? []))
          .catch(() => {});
      } else {
        client.patch(`/tasks/${taskId}/subtasks/${moved.id}`, { position: moved.position })
          .then(() => dataLayer.putSubtasks(taskId, state.subtasks ?? []))
          .catch(() => {});
      }
      render();
    },
    onSearchToggle: () => {
      state.searchOpen = !state.searchOpen;
      render();
      if (state.searchOpen) {
        focusSearchInput(container);
      }
    },
    onSearchInput: (q) => {
      state.filters = { ...state.filters, q };
      renderList();
    },
    onToggleSection: (id) => {
      state.collapsedSections = { ...(state.collapsedSections ?? {}), [id]: !state.collapsedSections?.[id] };
      renderList();
    },
    onFilters: (next) => {
      const prev = state.filters;
      state.filters = next;
      saveFilters(next);
      if (prev.filter !== next.filter) {
        // Фильтры-иконки — это перезагрузка списка с нового сырья.
        loadPage(ctx, { reset: true });
      } else {
        // Чипы/сортировка/тег: перерисовываем экран, чтобы обновилась и
        // строка фильтров (кнопка «Сбросить», выбранные значения).
        render();
      }
    },
    onSelectDay: (day) => {
      state.calDay = day;
      renderList();
    },
    onMonthChange: (delta) => {
      const next = shiftMonth(state.calYear, state.calMonth, delta);
      state.calYear = next.year;
      state.calMonth = next.month;
      const maxDay = daysInMonth(next.year, next.month);
      const currentDay = Number.parseInt(String(state.calDay).slice(8, 10), 10) || 1;
      const day = Math.min(currentDay, maxDay);
      state.calDay = `${next.year}-${String(next.month + 1).padStart(2, '0')}-${String(day).padStart(2, '0')}`;
      renderList();
    },
    // 0.7.11: сегментированный переключатель «Месяц / Неделя».
    onCalendarView: (view) => {
      state.calendarView = view;
      renderList();
    },
    // 0.7.11: шторка выбора месяца/года.
    onMonthPicker: () => {
      const returnFocus = typeof document !== 'undefined' ? document.activeElement : null;
      const sheet = createMonthPickerSheet({
        year: state.calYear,
        month: state.calMonth,
        returnFocus,
        onConfirm: (year, month) => {
          state.calYear = year;
          state.calMonth = month;
          // День мог не существовать в новом месяце (например 31 → февраль): клампим.
          const maxDay = daysInMonth(year, month);
          const currentDay = Number.parseInt(String(state.calDay).slice(8, 10), 10) || 1;
          const day = Math.min(currentDay, maxDay);
          state.calDay = `${year}-${String(month + 1).padStart(2, '0')}-${String(day).padStart(2, '0')}`;
          renderList();
        },
        onClose: () => { /* закрыть */ },
      });
      document.body?.append?.(sheet.root);
    },
  };

  let listEl = null;
  let ptr = null; // pull-to-refresh component

  /** Смена представления; неподдерживаемые id — список. */
  function setView(id) {
    const next = normalizeView(id);
    if (next === state.view) {
      return;
    }
    state.view = next;
    render();
  }

  function render() {
    if (state.selected) {
      listEl = null;
      const sheet = createTaskEditSheet({
        task: state.selected,
        draft: state.editDraft ?? draftFromTask(state.selected),
        priorities: prioritiesForMatrix(),
        categories: state.categories ?? [],
        saving: state.busy,
        errorMessage: state.cardError,
        fieldErrors: state.fieldErrors ?? {},
        onClose: () => {
          state.selected = null;
          state.editDraft = null;
          state.cardError = null;
          state.fieldErrors = {};
          state.menuTask = null;
          state.subtasks = null;
          state.subtasksLoading = false;
          render();
        },
        onSave: (draft) => editSelectedTask(ctx, draft),
        onStatus: (status) => setSelectedStatus(ctx, status),
        onDelete: () => removeSelectedTask(ctx),
        onDraftChange: (draft) => {
          state.editDraft = draft;
        },
        subtasks: state.subtasks,
        subtasksLoading: state.subtasksLoading,
        onSubtaskToggle: handlers.onSubtaskToggle,
        onSubtaskAdd: handlers.onSubtaskAdd,
        onSubtaskDelete: handlers.onSubtaskDelete,
        onSubtaskMove: handlers.onSubtaskMove,
      });
      mount(
        container,
        el('div', { className: 'screen', children: [sheet] }),
      );
      return;
    }
    const headerEl = headerView(state, handlers);
    const priorities = prioritiesForMatrix();
    const filtersEl = createFilterBar({
      value: state.filters,
      onChange: handlers.onFilters,
      // Цифры со сервера (0.3.0-2): агрегат по всем задачам, а не по странице.
      counts: toBarCounts(state.counts),
      priorities,
    });
    const chipsEl = createFilterChips({
      value: state.filters,
      onChange: handlers.onFilters,
      tags: uniqueTags(state.tasks),
    });
    listEl = listView(state, { ...handlers, now: now(), priorities });
    const screenChildren = [headerEl, filtersEl, chipsEl, listEl];
    if (state.menuTask) {
      const menuSheet = createTaskMenuSheet({
        task: state.menuTask,
        errorMessage: state.cardError,
        onEdit: handlers.onMenuEdit,
        onPriority: handlers.onMenuPriority,
        onTomorrow: handlers.onMenuTomorrow,
        onDone: handlers.onMenuDone,
        onDelete: handlers.onMenuDelete,
        onClose: handlers.onMenuClose,
        priorities,
      });
      screenChildren.push(menuSheet.root);
    } else if (state.cardError) {
      screenChildren.push(
        el('p', { className: 'list-error', text: state.cardError, attrs: { role: 'alert' } }),
      );
    }
    const screen = el('div', {
      className: 'screen',
      children: screenChildren,
    });
    mount(container, screen);
  }

  function renderList() {
    if (!listEl) {
      return;
    }
    const next = listView(state, { ...handlers, now: now(), priorities: prioritiesForMatrix() });
    const parent = listEl.parentNode;
    if (!parent) {
      return;
    }
    parent.replaceChild(next, listEl);
    listEl = next;
  }

  return {
    /** Переключить вид ('list' | 'gantt' | 'cal' | 'matrix'); неподдерживаемые значения — список. */
    setView,
    /** Показать экран и загрузить первую страницу. */
    async mount() {
      render();
      await loadPage(ctx, { reset: true });
      // Инициализировать pull-to-refresh после первого рендера.
      if (!ptr && typeof container !== 'undefined') {
        ptr = createPullToRefresh({
          container,
          onRefresh: async () => {
            await loadPage(ctx, { reset: true });
          },
          onSuccess: () => {
            // Успех — индикатор уже скрыт компонентом.
          },
          onError: (error) => {
            // Ошибка — показать уведомление (если нужно).
            console.error('Pull-to-refresh failed:', error);
          },
          isEmpty: () => state.tasks.length === 0,
        });
      }
    },
    /** Перезагрузить список с теми же фильтрами. */
    async reload() {
      await loadPage(ctx, { reset: true });
    },
    /** Текущий календарный отчёт (для тестов). */
    get view() { return state.view; },
  };
}
