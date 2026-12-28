//! Лист быстрого создания задачи (0.7.10): заголовок + срок одной кнопкой.
//!
//! Открывается по «+» в нижнем доке вместо полноэкранной формы. Всё через
//! `el()`/textContent. «Подробнее…» отдаёт черновик в полную форму создания.

import { el } from './dom.js';

/** Варианты срока в листе. */
export const QUICK_DUE = [
  { id: 'today', label: 'Сегодня' },
  { id: 'tomorrow', label: 'Завтра' },
  { id: 'none', label: 'Без даты' },
];

/** Локальная дата «YYYY-MM-DD». */
export function localDateString(date) {
  const y = date.getFullYear();
  const m = String(date.getMonth() + 1).padStart(2, '0');
  const d = String(date.getDate()).padStart(2, '0');
  return `${y}-${m}-${d}`;
}

/** Дата для выбранного чипа срока ('' — без даты). */
export function dateForChip(chip, now = new Date()) {
  if (chip === 'none' || !chip) return '';
  const date = new Date(now.getFullYear(), now.getMonth(), now.getDate(), 0, 0, 0, 0);
  if (chip === 'tomorrow') date.setDate(date.getDate() + 1);
  return localDateString(date);
}

/**
 * Собрать тело `POST /tasks` из черновика листа.
 *
 * @param {{title?: string, due?: 'today'|'tomorrow'|'none'}} draft
 * @param {Date} [now]
 * @returns {{valid: boolean, error: string|null, payload: object|null, dueDate: string}}
 */
export function quickAddPayload(draft, now = new Date()) {
  const title = String(draft?.title ?? '').trim();
  if (title.length < 3) {
    return { valid: false, error: 'Заголовок короче 3 символов.', payload: null, dueDate: '' };
  }
  if (title.length > 512) {
    return { valid: false, error: 'Заголовок длиннее 512 символов.', payload: null, dueDate: '' };
  }
  const dueDate = dateForChip(draft?.due, now);
  const payload = { title };
  if (dueDate) {
    const [y, m, d] = dueDate.split('-').map(Number);
    payload.dueAt = new Date(y, m - 1, d, 0, 0, 0, 0).toISOString();
    payload.dueHasTime = false;
  }
  return { valid: true, error: null, payload, dueDate };
}

/**
 * Лист быстрого создания.
 *
 * @param {object} options
 * @param {(payload: object) => Promise<void>|void} options.onCreate создать задачу.
 * @param {(draft: {title: string, dueDate: string}) => void} [options.onMore]
 *   перейти в полную форму с перенесёнными заголовком и датой.
 * @param {() => void} [options.onClose] закрыть без создания.
 * @param {() => Date} [options.now] источник времени (испытания).
 * @param {HTMLElement|null} [options.returnFocus] элемент, на который вернуть
 *   фокус при закрытии (кнопка «+»); если не задан — `document.activeElement`
 *   на момент создания листа (ревью 0.7.10, п.1: фокус не уходил в `body`).
 * @returns {{root: HTMLElement, close: () => void, focus: () => void}}
 */
export function createQuickAddSheet({ onCreate, onMore, onClose, now = () => new Date(), returnFocus = null } = {}) {
  const draft = { title: '', due: 'none' };
  let busy = false;
  let closed = false;
  // Элемент, с которого открыли лист: возвращаем на него фокус при закрытии
  // любым способом (×, маска, Escape, успешное создание — ревью 0.7.10, п.1).
  const opener =
    returnFocus ?? (typeof document !== 'undefined' ? document.activeElement ?? null : null);

  const input = el('input', {
    className: 'quick-title',
    attrs: {
      type: 'text',
      name: 'title',
      placeholder: 'Что сделать',
      autocomplete: 'off',
      'aria-label': 'Что сделать',
    },
  });

  const errorEl = el('p', { className: 'quick-error', attrs: { role: 'alert' } });
  errorEl.style ??= {};
  errorEl.style.display = 'none';

  const submitBtn = el('button', {
    className: 'button button-primary quick-submit',
    text: 'Создать',
    attrs: { type: 'button', 'data-role': 'quick-submit' },
  });
  const moreBtn = el('button', {
    className: 'button button-ghost quick-more',
    text: 'Подробнее…',
    attrs: { type: 'button', 'data-role': 'quick-more' },
  });
  const closeBtn = el('button', {
    className: 'quick-close',
    attrs: { type: 'button', 'aria-label': 'Закрыть', 'data-role': 'quick-close' },
    children: [el('span', { text: '×' })],
  });

  const dueButtons = new Map();
  function refreshDue() {
    for (const [id, btn] of dueButtons) {
      const active = draft.due === id;
      btn.className = `quick-chip${active ? ' active' : ''}`;
      btn.setAttribute?.('aria-pressed', active ? 'true' : 'false');
    }
  }
  const chipsRow = el('div', {
    className: 'quick-chips',
    attrs: { role: 'group', 'aria-label': 'Срок' },
    children: QUICK_DUE.map((chip) => {
      const btn = el('button', {
        className: 'quick-chip',
        text: chip.label,
        attrs: { type: 'button', 'data-quick-due': chip.id, 'aria-pressed': 'false' },
        on: {
          click: () => {
            draft.due = chip.id;
            refreshDue();
          },
        },
      });
      dueButtons.set(chip.id, btn);
      return btn;
    }),
  });
  refreshDue();

  function showError(message) {
    if (message) {
      errorEl.textContent = message;
      errorEl.style.display = '';
    } else {
      errorEl.textContent = '';
      errorEl.style.display = 'none';
    }
  }

  async function submit() {
    if (busy || closed) return;
    showError(null);
    draft.title = input.value ?? '';
    const checked = quickAddPayload(draft, now());
    if (!checked.valid) {
      showError(checked.error);
      return;
    }
    busy = true;
    // Пока идёт POST, обе кнопки недоступны: повторный тап/Enter не создаёт
    // дубль и не уводит в форму (ревью 0.7.10, п.5).
    submitBtn.disabled = true;
    moreBtn.disabled = true;
    submitBtn.textContent = 'Создаю…';
    try {
      await onCreate?.(checked.payload);
      close();
    } catch (error) {
      // Ошибка: кнопки возвращаются в рабочее состояние, ввод не теряется.
      busy = false;
      submitBtn.disabled = false;
      moreBtn.disabled = false;
      submitBtn.textContent = 'Создать';
      showError(error?.message ? String(error.message) : 'Не удалось создать задачу.');
    }
  }

  input.addEventListener('input', () => {
    if (errorEl.style.display !== 'none') showError(null);
  });
  input.addEventListener('keydown', (event) => {
    if (event.key === 'Enter') {
      event.preventDefault();
      submit();
    }
  });

  submitBtn.addEventListener('click', submit);
  moreBtn.addEventListener('click', () => {
    // Во время отправки «Подробнее…» недоступен (disabled), но слушатель
    // мог остаться от прежнего рендера — двойной тап не должен уводить в
    // форму при незавершённом POST (ревью 0.7.10, п.5).
    if (busy || closed) return;
    draft.title = input.value ?? '';
    const date = dateForChip(draft.due, now());
    onMore?.({ title: draft.title.trim(), dueDate: date });
  });
  closeBtn.addEventListener('click', () => {
    close();
    onClose?.();
  });

  const sheet = el('div', {
    className: 'sheet quick-add-sheet',
    attrs: { role: 'dialog', 'aria-modal': 'true', 'aria-label': 'Быстрое создание' },
    children: [
      el('div', { className: 'sheet-bar' }),
      el('div', {
        className: 'quick-head',
        children: [
          el('div', { className: 'sheet-title', text: 'Новая задача' }),
          closeBtn,
        ],
      }),
      input,
      chipsRow,
      errorEl,
      el('div', { className: 'quick-actions', children: [submitBtn, moreBtn] }),
    ],
  });

  let mask;
  function close() {
    if (closed) return;
    closed = true;
    mask.remove?.();
    // Фокус — на элемент, с которого открыли лист («+» в доке), а не в `body`
    // (ревью 0.7.10, п.1). Если opener больше не в документе (перерисовка),
    // тихо пропускаем. `contains` проверяется только у реального DOM;
    // stub-узлы испытаний focus не имеют, и до этого строки не доходят.
    try {
      if (opener?.focus && typeof document?.contains === 'function' && document.contains(opener)) {
        opener.focus();
      }
    } catch {
      // Открытый документ уже мог смениться — не роняем закрытие.
    }
  }

  mask = el('div', {
    className: 'sheet-mask open',
    on: {
      click: (event) => {
        if (event.target === mask) {
          close();
          onClose?.();
        }
      },
    },
    children: [sheet],
  });

  // Escape — закрыть; слушатель живёт на маске, пока она в документе.
  mask.addEventListener?.('keydown', (event) => {
    if (event.key === 'Escape') {
      event.preventDefault();
      close();
      onClose?.();
    }
  });

  return { root: mask, close, focus: () => input.focus?.() };
}
