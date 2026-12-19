//! Экран «Мои заявки» (0.5.0-3) — список заявок пользователя (§3 ТЗ).
//!
//! Раскрытие строки: описание + (если есть) миниатюра скриншота через
//! `client.getMyFeedbackScreenshot(id)` — тот же клиент, что и остальные экраны
//! (заголовок `x-telegram-init-data`). Только el()/textContent; никакого
//! innerHTML с пользовательским текстом (§2.4).

import { el, mount as mountInto } from '../../components/dom.js';
import { emptyBlock, errorBlock } from '../../components/states.js';

export const FEEDBACK_LIST_SCREEN_ID = 'feedback-list';

/** Подписи типов для бейджа (§3 ТЗ). */
const KIND_LABELS = { bug: 'Не работает', ux: 'Неудобно', feature: 'Функция' };

/** Подписи статусов (§3 ТЗ). */
const STATUS_LABELS = {
  new: 'Новая',
  triaged: 'В работе',
  planned: 'Запланирована',
  done: 'Готово',
  rejected: 'Отклонена',
};

/** Статусы, которые рисуются акцентом (§3 ТЗ). */
const ACCENT_STATUSES = new Set(['new', 'triaged', 'planned']);

function kindLabel(id) {
  return KIND_LABELS[id] ?? String(id ?? '');
}

function statusLabel(id) {
  return STATUS_LABELS[id] ?? String(id ?? '');
}

function statusClass(status) {
  if (status === 'done') return 'fb-status fb-status-done';
  if (status === 'rejected') return 'fb-status fb-status-muted';
  return 'fb-status fb-status-accent'; // new/triaged/planned
}

/** Дата dd.mm (§3 ТЗ). */
export function formatDayMonth(iso) {
  if (!iso) {
    return '';
  }
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return '';
  }
  const day = String(date.getDate()).padStart(2, '0');
  const month = String(date.getMonth() + 1).padStart(2, '0');
  return `${day}.${month}`;
}

function skeletonView() {
  return el('div', {
    className: 'screen screen-feedback fb-list',
    attrs: { role: 'status' },
    children: [
      el('header', { className: 'fb-header', children: [el('h1', { className: 'fb-title', text: 'Мои заявки' })] }),
      el('div', { className: 'fb-list-skeleton', children: [0, 1, 2].map(() => el('div', { className: 'fb-list-skeleton-row', attrs: { 'aria-hidden': 'true' } })) }),
    ],
  });
}

/** Маленькая миниатюра скриншота (грузится по клику на строку). */
function screenshotNode(id, state) {
  const url = state.thumbUrls.get(id);
  const failed = state.thumbErrors.has(id);
  const loading = state.loadingThumbs.has(id);
  if (failed) {
    return el('p', { className: 'fb-list-thumb-failed', text: 'Скриншот не загружается.', attrs: { role: 'alert' } });
  }
  if (loading || !url) {
    return el('div', { className: 'fb-list-thumb-loading', attrs: { 'aria-hidden': 'true' } });
  }
  return el('img', {
    className: 'fb-list-thumb',
    attrs: { src: url, alt: 'Скриншот заявки', 'data-role': 'thumb', loading: 'lazy' },
  });
}

function rowView(item, state, toggle) {
  const expanded = state.expandedId === item.id;
  const head = el('button', {
    className: 'fb-list-row',
    attrs: {
      type: 'button',
      'data-role': 'row',
      'data-id': item.id,
      'aria-expanded': expanded ? 'true' : 'false',
    },
    on: { click: () => toggle(item) },
    children: [
      el('span', { className: 'fb-list-date', text: formatDayMonth(item.created_at) }),
      el('span', { className: 'fb-list-body', children: [
        el('span', { className: 'fb-list-title', text: item.title ?? '' }),
        el('span', { className: 'fb-list-badges', children: [
          el('span', { className: 'fb-kind', text: kindLabel(item.kind), attrs: { 'data-role': 'kind-badge' } }),
        ] }),
      ] }),
      el('span', { className: statusClass(item.status), text: statusLabel(item.status), attrs: { 'data-role': 'status-badge' } }),
    ],
  });

  const details = expanded
    ? el('div', {
        className: 'fb-list-details',
        attrs: { 'data-role': 'details' },
        children: [
          el('p', { className: 'fb-list-body-text', text: item.body ?? '' }),
          item.has_screenshot ? screenshotNode(item.id, state) : null,
        ],
      })
    : null;

  return el('section', { className: 'fb-list-item', children: [head, details] });
}

function headerView(onBack, onNew) {
  return el('header', {
    className: 'fb-header',
    children: [
      el('button', {
        className: 'fb-back',
        attrs: { type: 'button', 'data-role': 'back', 'aria-label': 'Назад' },
        on: { click: () => onBack?.() },
      }),
      el('h1', { className: 'fb-title', text: 'Мои заявки' }),
      el('button', {
        className: 'fb-new',
        attrs: { type: 'button', 'data-role': 'new-ticket' },
        on: { click: () => onNew?.() },
        text: 'Новая заявка',
      }),
    ],
  });
}

/**
 * Создать экран «Мои заявки».
 *
 * @param {object} options
 * @param {{getMyFeedback: Function, getMyFeedbackScreenshot: Function}} options.client
 * @param {HTMLElement} options.mountNode
 * @param {() => void} [options.onBack]
 * @param {() => void} [options.onNew] переход к форме создания новой заявки
 * @param {number} [options.limit]
 * @returns {{mount: () => Promise<void>, reload: () => Promise<void>, getState: () => object}}
 */
export function createFeedbackListScreen({ client, mountNode, onBack, onNew, limit = 50 }) {
  if (!client || typeof client.getMyFeedback !== 'function') {
    throw new Error('createFeedbackListScreen: нужен client с getMyFeedback (web/src/api.js)');
  }
  if (!mountNode) {
    throw new Error('createFeedbackListScreen: mountNode обязателен');
  }

  const state = {
    status: 'loading', // loading | ready | error
    items: [],
    total: 0,
    error: null,
    expandedId: null,
    thumbUrls: new Map(),
    thumbErrors: new Set(),
    loadingThumbs: new Set(),
  };

  function revokeThumbUrls() {
    for (const url of state.thumbUrls.values()) {
      if (typeof URL !== 'undefined' && typeof URL.revokeObjectURL === 'function') {
        try { URL.revokeObjectURL(url); } catch { /* noop */ }
      }
    }
    state.thumbUrls = new Map();
  }

  function load() {
    state.status = 'loading';
    state.error = null;
    state.expandedId = null;
    revokeThumbUrls();
    state.thumbErrors = new Set();
    state.loadingThumbs = new Set();
    render();
    return client.getMyFeedback({ limit, offset: 0 })
      .then((res) => {
        const data = res?.data ?? res;
        state.items = Array.isArray(data?.items) ? data.items : [];
        state.total = typeof data?.total === 'number' ? data.total : state.items.length;
        state.status = 'ready';
      })
      .catch((error) => {
        state.error = error;
        state.status = 'error';
      })
      .then(() => render());
  }

  function render() {
    if (state.status === 'loading') {
      mountInto(mountNode, skeletonView());
      return;
    }
    if (state.status === 'error') {
      mountInto(mountNode, errorBlock(state.error ?? {}, {
        title: 'Не удалось показать заявки',
        onRetry: () => load(),
      }));
      return;
    }
    if (state.items.length === 0) {
      mountInto(mountNode, el('div', {
        className: 'screen screen-feedback fb-list',
        children: [
          headerView(onBack, onNew),
          emptyBlock({ title: 'Вы ещё не отправляли заявок' }),
        ],
      }));
      return;
    }
    mountInto(mountNode, el('div', {
      className: 'screen screen-feedback fb-list',
      children: [
        headerView(onBack, onNew),
        el('div', {
          className: 'fb-list-rows',
          children: state.items.map((item) => rowView(item, state, toggle)),
        }),
        el('p', { className: 'fb-list-hint', text: 'Статус обновляется, когда мы берём заявку в работу' }),
      ],
    }));
  }

  function toggle(item) {
    if (!item) {
      return;
    }
    const wasExpanded = state.expandedId === item.id;
    state.expandedId = wasExpanded ? null : item.id;
    if (wasExpanded) {
      const url = state.thumbUrls.get(item.id);
      if (url && typeof URL !== 'undefined' && typeof URL.revokeObjectURL === 'function') {
        try { URL.revokeObjectURL(url); } catch { /* noop */ }
      }
      state.thumbUrls.delete(item.id);
    } else if (item.has_screenshot) {
      ensureThumb(item.id);
    }
    render();
  }

  function ensureThumb(id) {
    if (state.thumbUrls.has(id) || state.thumbErrors.has(id) || state.loadingThumbs.has(id)) {
      return;
    }
    if (typeof client.getMyFeedbackScreenshot !== 'function') {
      return;
    }
    state.loadingThumbs.add(id);
    Promise.resolve(client.getMyFeedbackScreenshot(id))
      .then((blob) => {
        let url = null;
        if (typeof URL !== 'undefined' && typeof URL.createObjectURL === 'function' && blob) {
          try {
            url = URL.createObjectURL(blob);
          } catch {
            url = null;
          }
        }
        if (url && state.expandedId === id) {
          state.thumbUrls.set(id, url);
        } else {
          if (url) {
            try { URL.revokeObjectURL(url); } catch { /* noop */ }
          }
          if (state.expandedId === id) {
            state.thumbErrors.add(id);
          }
        }
      })
      .catch(() => {
        if (state.expandedId === id) {
          state.thumbErrors.add(id);
        }
      })
      .finally(() => {
        state.loadingThumbs.delete(id);
        render();
      });
  }

  return {
    mount: () => load(),
    reload: () => load(),
    getState: () => ({
      status: state.status,
      items: state.items.slice(),
      total: state.total,
      expandedId: state.expandedId,
    }),
  };
}
