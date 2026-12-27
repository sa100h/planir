//! Шапка + панель фильтров-иконок (R3, ТЗ §2 и §3.2).
//!
//! Шапка: заголовок «Планир» слева, кнопка «🔍» справа; по тапу раскрывается
//! строка поиска (кнопка — SVG 24×24 из icons.js, 0.3.0-6). Ниже — 6 кнопок-
//! фильтров без текста с счётчиком в правом верхнем углу: список все (по
//! умолчанию), пламя (квадрант 0), молния (квадрант 1), синяя стрелка вверх
//! (квадрант 2), песочные часы (квадрант 3), галочка выполненные. Подписи
//! кнопок 0..3 — заголовки квадрантов из осей (пользовательские названия).
//! Счётчики приходят с сервера (0.3.0-2) — агрегат по всем задачам;
//! перерасчёт на клиенте убран.

import { el } from './dom.js';
import { renderIcon } from './icons.js';
import { matrixQuadrants } from '../screens/backlog/logic.js';

/**
 * Определения 6 фильтров-иконок в порядке отображения (иконки — SVG из icons.js).
 * Подписи 0..3 — заголовки квадрантов из осей (`matrixQuadrants`), не «P0 · …».
 */
export const FILTERS = [
  { id: 'all', icon: 'list', label: 'Все задачи' },
  { id: '0', icon: 'flame', label: null },
  { id: '1', icon: 'bolt', label: null },
  { id: '2', icon: 'arrow-up', label: null, blue: true },
  { id: '3', icon: 'hourglass', label: null },
  { id: 'done', icon: 'check', label: 'Выполненные' },
];

/** Значения фильтров по умолчанию — 📋 «невыполненные». */
export function defaultFilters() {
  return { filter: 'all', q: '', due: '', tag: '', sort: 'due' };
}

/** Чипы быстрых фильтров по сроку (0.7.10). */
export const DUE_CHIPS = [
  { id: 'overdue', label: 'Просрочено' },
  { id: 'today', label: 'Сегодня' },
  { id: 'nodate', label: 'Без даты' },
];

/** Варианты сортировки списка. */
export const SORT_OPTIONS = [
  { id: 'due', label: 'По сроку' },
  { id: 'priority', label: 'По приоритету' },
  { id: 'created', label: 'По созданию' },
];

/** Ключ localStorage с выбранными фильтрами (0.7.10). */
export const FILTERS_KEY = 'plannir.filters';

/** Поднять сохранённые фильтры (при недоступном хранилище — дефолты). */
export function loadSavedFilters() {
  try {
    const raw = globalThis.localStorage?.getItem(FILTERS_KEY);
    if (!raw) return defaultFilters();
    const parsed = JSON.parse(raw);
    const base = defaultFilters();
    if (!parsed || typeof parsed !== 'object') return base;
    const next = { ...base };
    if (['all', '0', '1', '2', '3', 'done'].includes(parsed.filter)) next.filter = parsed.filter;
    if (['', 'overdue', 'today', 'nodate'].includes(parsed.due)) next.due = parsed.due;
    if (['due', 'priority', 'created'].includes(parsed.sort)) next.sort = parsed.sort;
    if (typeof parsed.tag === 'string') next.tag = parsed.tag;
    return next;
  } catch {
    return defaultFilters();
  }
}

/** Запомнить фильтры (ошибки хранилища не ломают экран). */
export function saveFilters(value) {
  try {
    globalThis.localStorage?.setItem(
      FILTERS_KEY,
      JSON.stringify({ filter: value.filter, due: value.due ?? '', tag: value.tag ?? '', sort: value.sort ?? 'due' }),
    );
  } catch {
    // Хранилище недоступно — просто не запоминаем.
  }
}

/**
 * Превратить фильтр интерфейса в параметры запроса к API.
 *
 * Поиск (`q`) и отбор «не выполнено» делаются на клиенте (`filterTasks`),
 * чтобы список и счётчики не зависели от пагинации. На сервер уходит только
 * точное совпадение статуса (`done`) или приоритета.
 *
 * @param {{filter: string, q: string}} value фильтры интерфейса.
 * @returns {Record<string, string>}
 */
export function buildQuery(value) {
  const query = {};
  if (value.filter === 'done') {
    query.status = 'done';
  } else if (value.filter && value.filter !== 'all') {
    query.priority = String(value.filter);
  }
  return query;
}

/** Активны ли фильтры (кроме значений по умолчанию). */
export function hasActiveFilters(value) {
  return (
    value.filter !== 'all' ||
    (value.q ?? '').trim() !== '' ||
    Boolean(value.due) ||
    Boolean(value.tag) ||
    (value.sort ?? 'due') !== 'due'
  );
}

/**
 * Отбор задач по фильтру: выполненные скрыты при всех фильтрах кроме `✓`,
 * поиск — по заголовку и тегам, плюс чипы срока, тег и сортировка (0.7.10).
 *
 * @param {Array} tasks сырые задачи из API.
 * @param {{filter: string, q: string, due?: string, tag?: string, sort?: string}} value фильтры.
 * @returns {Array} задачи для показа (новый массив, исходный не мутируется).
 */
export function filterTasks(tasks, value) {
  const search = (value.q ?? '').trim().toLowerCase();
  const todayStart = (() => {
    const d = new Date();
    return new Date(d.getFullYear(), d.getMonth(), d.getDate(), 0, 0, 0, 0).getTime();
  })();
  const filtered = tasks.filter((task) => {
    if (value.filter === 'done') {
      if (task.status !== 'done') {
        return false;
      }
    } else {
      if (task.status === 'done') {
        return false;
      }
      if (value.filter !== 'all' && String(task.priority) !== String(value.filter)) {
        return false;
      }
    }
    if (value.due) {
      const due = task.dueAt ? new Date(task.dueAt) : null;
      const valid = due && !Number.isNaN(due.getTime());
      if (value.due === 'nodate') {
        if (valid) return false;
      } else {
        if (!valid) return false;
        const dueStart = new Date(due.getFullYear(), due.getMonth(), due.getDate(), 0, 0, 0, 0).getTime();
        if (value.due === 'overdue' && !(dueStart < todayStart)) return false;
        if (value.due === 'today' && dueStart !== todayStart) return false;
      }
    }
    if (value.tag && !(task.tags ?? []).some((tag) => String(tag) === String(value.tag))) {
      return false;
    }
    if (search) {
      const hay = [
        task.title ?? '',
        ...(task.tags ?? []).map((tag) => `#${tag}`),
        ...(task.tags ?? []),
      ].join(' ').toLowerCase();
      if (!hay.includes(search)) {
        return false;
      }
    }
    return true;
  });

  const sort = value.sort ?? 'due';
  const time = (raw) => {
    const d = raw ? new Date(raw) : null;
    return d && !Number.isNaN(d.getTime()) ? d.getTime() : Number.POSITIVE_INFINITY;
  };
  const copy = [...filtered];
  if (sort === 'priority') {
    const rank = (t) => {
      const n = Number(t.priority);
      return Number.isInteger(n) && n >= 0 && n <= 3 ? n : 99;
    };
    copy.sort((a, b) => rank(a) - rank(b) || time(a.dueAt) - time(b.dueAt));
  } else if (sort === 'created') {
    copy.sort((a, b) => {
      const at = time(a.createdAt);
      const bt = time(b.createdAt);
      if (at === bt) return 0;
      if (at === Number.POSITIVE_INFINITY) return 1;
      if (bt === Number.POSITIVE_INFINITY) return -1;
      return bt - at; // новые сверху
    });
  } else {
    copy.sort((a, b) => time(a.dueAt) - time(b.dueAt));
  }
  return copy;
}

/**
 * Свести ответ эндпоинта счётчиков (0.3.0-2: `{all, done, p0..p3}` — по всем
 * задачам пользователя) к формату кнопок панели (`all`/`done`/`'0'`..`'3'`).
 *
 * @param {object|null} apiCounts ответ `/tasks/counts`.
 * @returns {Record<string, number>|null}
 */
export function toBarCounts(apiCounts) {
  if (!apiCounts) {
    return null;
  }
  return {
    all: apiCounts.all ?? 0,
    done: apiCounts.done ?? 0,
    '0': apiCounts.p0 ?? 0,
    '1': apiCounts.p1 ?? 0,
    '2': apiCounts.p2 ?? 0,
    '3': apiCounts.p3 ?? 0,
  };
}

/**
 * Собрать панель иконок-фильтров (без текста, с счётчиком в правом
 * верхнем углу).
 *
 * @param {object} options
 * @param {{filter: string, q: string}} options.value текущие значения.
 * @param {(next: object) => void} options.onChange передано полное состояние.
 * @param {Record<string, number>} [options.counts] счётчики для иконок (по умолчанию 0).
 * @param {Array} [options.priorities] две пользовательские оси — подписи/aria
 *   кнопок 0..3 из заголовков квадрантов (`matrixQuadrants`); без них — дефолтные.
 * @returns {HTMLElement}
 */
export function createFilterBar({ value, onChange, counts = null, priorities = null }) {
  const resolved = counts ?? { all: 0, done: 0, '0': 0, '1': 0, '2': 0, '3': 0 };
  const quadrants = matrixQuadrants(priorities);
  const labelFor = (def) => {
    if (def.label) return def.label;
    const quad = quadrants.find((q) => q.id === def.id);
    return quad?.title ?? def.id;
  };
  const buttons = FILTERS.map((def) => {
    const label = labelFor(def);
    const counter = el('span', { className: 'b', text: String(resolved[def.id] ?? 0) });
    const icon = el('span', { className: 'i', children: [renderIcon(def.icon)] });
    const btn = el('button', {
      className: `chip-ico${def.blue ? ' chip-ico-blue' : ''}${value.filter === def.id ? ' active' : ''}`,
      attrs: {
        type: 'button',
        'data-f': def.id,
        title: label,
        'aria-label': label,
        'aria-pressed': value.filter === def.id ? 'true' : 'false',
      },
      on: {
        click: () => onChange({ ...value, filter: def.id }),
      },
      children: [icon, counter],
    });
    return btn;
  });

  return el('div', { className: 'chip-bar', children: buttons });
}

/**
 * Строка быстрых фильтров-чипсов: срок, тег, сортировка и «Сбросить» (0.7.10).
 *
 * @param {object} options
 * @param {object} options.value текущие фильтры.
 * @param {(next: object) => void} options.onChange полное новое состояние.
 * @param {string[]} [options.tags] уникальные теги загруженных задач.
 * @returns {HTMLElement}
 */
export function createFilterChips({ value, onChange, tags = [] } = {}) {
  const safe = { ...defaultFilters(), ...(value ?? {}) };

  const chipButtons = DUE_CHIPS.map((chip) => {
    const active = safe.due === chip.id;
    return el('button', {
      className: `filter-chip${active ? ' active' : ''}`,
      text: chip.label,
      attrs: {
        type: 'button',
        'data-due': chip.id,
        'aria-pressed': active ? 'true' : 'false',
      },
      on: {
        click: () => onChange({ ...safe, due: active ? '' : chip.id }),
      },
    });
  });

  const sortSelect = el('select', {
    className: 'filter-select',
    attrs: { name: 'sort', 'aria-label': 'Сортировка' },
    on: {
      change: (event) => onChange({ ...safe, sort: event.target.value }),
    },
    children: SORT_OPTIONS.map((option) =>
      el('option', {
        text: option.label,
        attrs: { value: option.id, selected: safe.sort === option.id ? 'selected' : null },
      }),
    ),
  });

  const tagSelect = el('select', {
    className: 'filter-select',
    attrs: { name: 'tag', 'aria-label': 'Тег' },
    on: {
      change: (event) => onChange({ ...safe, tag: event.target.value }),
    },
    children: [
      el('option', { text: 'Все теги', attrs: { value: '', selected: !safe.tag ? 'selected' : null } }),
      ...tags.map((tag) =>
        el('option', {
          text: `#${tag}`,
          attrs: { value: tag, selected: safe.tag === tag ? 'selected' : null },
        }),
      ),
    ],
  });

  const children = [...chipButtons, tagSelect, sortSelect];
  if (hasActiveFilters({ ...safe, filter: 'all', q: '' })) {
    children.push(
      el('button', {
        className: 'filter-chip filter-chip-reset',
        text: 'Сбросить',
        attrs: { type: 'button', 'data-role': 'filters-reset' },
        on: { click: () => onChange({ ...defaultFilters(), filter: safe.filter, q: safe.q }) },
      }),
    );
  }

  return el('div', {
    className: 'filter-chips',
    attrs: { role: 'group', 'aria-label': 'Быстрые фильтры' },
    children,
  });
}
