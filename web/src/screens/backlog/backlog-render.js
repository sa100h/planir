//! Рендер экрана «Задачи» (0.6.6-5): mount/unmount, шапка, фильтры, список,
//! bottom-sheet редактирования и меню. Вынесено из `createBacklogScreen`.

import { el, mount } from '../../components/dom.js';
import { createFilterBar, toBarCounts } from '../../components/filters.js';
import { createTaskEditSheet, draftFromTask } from '../../components/task-edit.js';
import { createTaskMenuSheet } from '../../components/task-menu-sheet.js';
import { editSelectedTask, setSelectedStatus, removeSelectedTask } from './flow.js';

/**
 * Создать рендерер экрана.
 *
 * @param {object} deps
 * @param {HTMLElement} deps.container куда рисовать.
 * @param {object} deps.state состояние экрана.
 * @param {object} deps.handlers обработчики событий.
 * @param {Function} deps.headerView разметка шапки.
 * @param {Function} deps.listView разметка списка.
 * @param {Function} deps.now текущее время.
 * @param {object} deps.ctx контекст потока (client/data/outbox/render).
 */
export function createBacklogRenderer({ container, state, handlers, headerView, listView, now, ctx }) {
  let listEl = null;

  function render() {
    if (state.selected) {
      listEl = null;
      const sheet = createTaskEditSheet({
        task: state.selected,
        draft: state.editDraft ?? draftFromTask(state.selected),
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
          render();
        },
        onSave: (draft) => editSelectedTask(ctx, draft),
        onStatus: (status) => setSelectedStatus(ctx, status),
        onDelete: () => removeSelectedTask(ctx),
        onDraftChange: (draft) => {
          state.editDraft = draft;
        },
      });
      mount(
        container,
        el('div', { className: 'screen', children: [sheet] }),
      );
      return;
    }
    const headerEl = headerView(state, handlers);
    const filtersEl = createFilterBar({
      value: state.filters,
      onChange: handlers.onFilters,
      // Цифры со сервера (0.3.0-2): агрегат по всем задачам, а не по странице.
      counts: toBarCounts(state.counts),
    });
    listEl = listView(state, { ...handlers, now: now() });
    const screenChildren = [headerEl, filtersEl, listEl];
    if (state.menuTask) {
      const menuSheet = createTaskMenuSheet({
        task: state.menuTask,
        errorMessage: state.cardError,
        onEdit: handlers.onMenuEdit,
        onPriority: handlers.onMenuPriority,
        onDelete: handlers.onMenuDelete,
        onClose: handlers.onMenuClose,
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
    const next = listView(state, { ...handlers, now: now() });
    const parent = listEl.parentNode;
    if (!parent) {
      return;
    }
    parent.replaceChild(next, listEl);
    listEl = next;
  }

  return { render, renderList };
}
