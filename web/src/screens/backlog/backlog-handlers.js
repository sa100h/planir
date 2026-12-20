//! Обработчики экрана «Задачи» (0.6.6-5): поиск, фильтры, выбор дня,
//! выбор представления и действия по задачам. Вынесено из `createBacklogScreen`.

import { draftFromTask } from '../../components/task-edit.js';
import {
  doneTask,
  editSelectedTask,
  loadPage,
  removeSelectedTask,
  removeTask,
  setSelectedStatus,
  setTaskPriority,
} from './flow.js';
import { daysInMonth, shiftMonth } from './logic.js';

/** Сдвиг календарного месяца и при необходимости — дня. */
export function createBacklogHandlers({ state, ctx, container, loadCategories, render, renderList }) {
  // Stub-DOM в испытаниях не предоставляет focus — реальный DOM делает фокус.
  function focusSearchInput(container) {
    const input = container.querySelector?.('input.search-input');
    input?.focus?.();
  }

  return {
    onOpen: (opened) => {
      state.selected = opened;
      state.editDraft = draftFromTask(opened);
      state.cardError = null;
      state.fieldErrors = {};
      render();
      loadCategories().then(() => {
        if (state.selected) render();
      });
    },
    onMore: () => loadPage(ctx, { reset: false }),
    onRetry: () => loadPage(ctx, { reset: true }),
    onRefresh: () => loadPage(ctx, { reset: true }),
    onStatus: (status) => setSelectedStatus(ctx, status),
    onDelete: () => removeSelectedTask(ctx),
    onDone: (task) => doneTask(ctx, task),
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
        setTaskPriority(ctx, task, action.priority);
      } else if (action.type === 'delete') {
        removeTask(ctx, task);
      }
    },
    onMenuEdit: (task) => {
      state.menuTask = null;
      state.cardError = null;
      state.selected = task;
      state.editDraft = draftFromTask(task);
      render();
      loadCategories().then(() => {
        if (state.selected) render();
      });
    },
    onMenuPriority: (task, priority) => {
      state.menuTask = null;
      state.cardError = null;
      setTaskPriority(ctx, task, priority);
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
    onFilters: (next) => {
      const prev = state.filters;
      state.filters = next;
      if (prev.filter !== next.filter) {
        // Фильтры-иконки — это перезагрузка списка с нового сырья.
        loadPage(ctx, { reset: true });
      } else {
        renderList();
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
  };
}
