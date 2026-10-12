//! Панель фильтров и поиск по backlog (P7-T2).
//!
//! Значения фильтров один-в-один ложатся на параметры `GET /api/v1/tasks`
//! (`src/http/routes/tasks.rs`): `status`, `priority`, `q`, `dueFrom`, `dueTo`.
//! Период разворачивается в границы срока в [`buildQuery`] — это единственное
//! место, где интерфейс решает, что значит «сегодня» или «7 дней».

import { el } from './dom.js';
import { STATUS_LABELS, STATUS_ORDER } from './statuses.js';

/** Варианты периода. */
export const PERIODS = [
  { id: 'all', label: 'Все сроки' },
  { id: 'today', label: 'Сегодня' },
  { id: 'week', label: 'Ближайшие 7 дней' },
  { id: 'overdue', label: 'Срок прошёл' },
];

/** Значения фильтров по умолчанию. */
export function defaultFilters() {
  return { status: '', period: 'all', priority: '', q: '' };
}

const DAY_MS = 24 * 60 * 60 * 1000;

/**
 * Превратить фильтры интерфейса в параметры запроса к API.
 *
 * Пустые значения не попадают в запрос — сервер считает их отсутствующими.
 * «Срок прошёл» — это `dueTo = сейчас`; отбор по «не выполнено» серверная сторона
 * не умеет (в `status` одно значение), поэтому закрытые задачи со старым сроком в
 * этот фильтр попадают — их видно по статусу в строке.
 *
 * @param {{status: string, period: string, priority: string, q: string}} value
 * @param {Date} [now] текущее время (для испытаний).
 * @returns {Record<string, string|number>}
 */
export function buildQuery(value, now = new Date()) {
  const query = {};
  if (value.status) {
    query.status = value.status;
  }
  if (value.priority !== '' && value.priority !== null && value.priority !== undefined) {
    query.priority = String(value.priority);
  }
  const search = (value.q ?? '').trim();
  if (search) {
    query.q = search;
  }
  if (value.period === 'today') {
    const start = new Date(now.getFullYear(), now.getMonth(), now.getDate());
    query.dueFrom = start.toISOString();
    query.dueTo = new Date(start.getTime() + DAY_MS - 1).toISOString();
  } else if (value.period === 'week') {
    query.dueFrom = now.toISOString();
    query.dueTo = new Date(now.getTime() + 7 * DAY_MS).toISOString();
  } else if (value.period === 'overdue') {
    query.dueTo = now.toISOString();
  }
  return query;
}

/** Активны ли фильтры (кроме значений по умолчанию). */
export function hasActiveFilters(value) {
  return Boolean(value.status || value.priority !== '' || value.period !== 'all' || value.q.trim());
}

/**
 * Собрать панель фильтров.
 *
 * @param {object} options
 * @param {{status: string, period: string, priority: string, q: string}} options.value текущие значения.
 * @param {(next: object) => void} options.onChange изменение фильтра (список
 *   перерисовывается целиком — экран сам решает, что перезагрузить).
 * @returns {HTMLElement}
 */
export function createFilterBar({ value, onChange }) {
  const statusSelect = el('select', {
    className: 'control',
    attrs: { name: 'status', 'aria-label': 'Статус' },
    children: [
      el('option', { text: 'Все статусы', attrs: { value: '' } }),
      ...STATUS_ORDER.map((status) =>
        el('option', { text: STATUS_LABELS[status], attrs: { value: status } }),
      ),
    ],
  });
  statusSelect.value = value.status;
  statusSelect.addEventListener('change', () => onChange({ ...value, status: statusSelect.value }));

  const periodSelect = el('select', {
    className: 'control',
    attrs: { name: 'period', 'aria-label': 'Период' },
    children: PERIODS.map((period) =>
      el('option', { text: period.label, attrs: { value: period.id } }),
    ),
  });
  periodSelect.value = value.period;
  periodSelect.addEventListener('change', () => onChange({ ...value, period: periodSelect.value }));

  const prioritySelect = el('select', {
    className: 'control',
    attrs: { name: 'priority', 'aria-label': 'Приоритет' },
    children: [
      el('option', { text: 'Любой приоритет', attrs: { value: '' } }),
      ...[0, 1, 2, 3].map((priority) =>
        el('option', { text: `${priority} — ${['срочный', 'обычный', 'ниже обычного', 'низкий'][priority]}`, attrs: { value: String(priority) } }),
      ),
    ],
  });
  prioritySelect.value = value.priority === '' ? '' : String(value.priority);
  prioritySelect.addEventListener('change', () =>
    onChange({ ...value, priority: prioritySelect.value === '' ? '' : Number(prioritySelect.value) }),
  );

  const searchInput = el('input', {
    className: 'control control-search',
    attrs: {
      name: 'q',
      type: 'search',
      placeholder: 'Поиск по заголовку и описанию',
      'aria-label': 'Поиск',
      autocomplete: 'off',
    },
  });
  searchInput.value = value.q;

  // Поиск шлём не на каждый символ: 300 мс после последнего нажатия. Наружу
  // уходит полный набор фильтров (как и у остальных полей) — иначе экран получал
  // бы строку вместо состояния (ошибка, найденная проверкой в браузере на P7-T2).
  let timer = null;
  searchInput.addEventListener('input', () => {
    if (timer) {
      clearTimeout(timer);
    }
    timer = setTimeout(() => {
      timer = null;
      onChange({ ...value, q: searchInput.value });
    }, 300);
  });

  const reset = el('button', {
    className: 'button button-ghost',
    text: 'Сбросить',
    attrs: { type: 'button' },
    on: {
      click: () => {
        if (timer) {
          clearTimeout(timer);
          timer = null;
        }
        searchInput.value = '';
        onChange(defaultFilters());
      },
    },
  });

  return el('div', {
    className: 'filters',
    children: [
      el('div', { className: 'filters-row', children: [statusSelect, periodSelect, prioritySelect] }),
      el('div', { className: 'filters-row', children: [searchInput, reset] }),
    ],
  });
}
