// Чистая логика экрана «Задачи» (вынесена из конструктора — карта t_5c4354b1).
//
// Решения без DOM и без клиента: как собрать запрос страницы, как склеить
// страницы, что показать вместо списка. Проверяется юнит-тестами в Node.

import { buildQuery, defaultFilters, hasActiveFilters, filterTasks } from '../../components/filters.js';

/** Размер страницы списка задач. */
export const PAGE_LIMIT = 50;

/** Начальное состояние экрана. */
export function initialState() {
  return {
    filters: defaultFilters(),
    searchOpen: false,
    tasks: [],
    cursor: null,
    hasMore: false,
    loading: false,
    error: null,
    selected: null,
    busy: false,
    cardError: null,
  };
}

/**
 * Параметры запроса страницы: фильтры + предел + курсор, если он есть.
 *
 * @param {object} filters фильтры экрана.
 * @param {string|null} cursor курсор предыдущей страницы.
 * @returns {object} `query` для `client.get('/tasks', { query })`.
 */
export function pageQuery(filters, cursor = null) {
  const query = { ...buildQuery(filters), limit: PAGE_LIMIT };
  if (cursor) {
    query.cursor = cursor;
  }
  return query;
}

/**
 * Применить ответ страницы к состоянию списка.
 *
 * @param {object} current текущее состояние.
 * @param {object|null} page ответ `GET /tasks`.
 * @param {boolean} reset это первая страница (заменить, а не дописать)?
 * @returns {object} новое состояние списка.
 */
export function applyPage(current, page, reset) {
  const tasks = page?.tasks ?? [];
  const merged = reset ? tasks : [...current.tasks, ...tasks];
  return {
    ...current,
    tasks: merged,
    hasMore: Boolean(page?.hasMore),
    cursor: page?.cursor ?? (tasks.length ? tasks[tasks.length - 1].id : null),
  };
}

/** Состояние после отказа загрузки. */
export function applyLoadError(current, error, reset) {
  if (!reset) {
    return { ...current, error };
  }
  return { ...current, error, tasks: [], hasMore: false };
}

/**
 * Что показать вместо списка, пока задач нет.
 *
 * @param {{loading: boolean, error: object|null, tasks: Array, filters: object}} state
 * @returns {'loading'|'error'|'empty'|null} `null` — список можно рисовать.
 */
export function listPlaceholder(state) {
  const visible = visibleTasks(state);
  if (state.loading && visible.length === 0 && state.tasks.length === 0) {
    return 'loading';
  }
  if (state.error && visible.length === 0 && state.tasks.length === 0) {
    return 'error';
  }
  if (visible.length === 0) {
    return 'empty';
  }
  return null;
}

/** Подсказка пустого списка: под фильтрами, все выполнено или совсем пусто. */
export function emptyHint(filters, tasks = []) {
  if (hasActiveFilters(filters)) {
    return 'Под фильтры ничего не подошло — сбросьте их или измените поиск.';
  }
  if (tasks.length > 0) {
    return 'Нет невыполненных задач — всё выполнено.';
  }
  return 'Список пуст. Новые задачи появляются из бота и (следующая карта) из Mini App.';
}

/** Подпись хвоста списка: «Показано задач: N». */
export function tailHint(count) {
  return `Показано задач: ${count}`;
}

/**
 * Задачи для показа: фильтр + поиск применяются на клиенте поверх сырых задач.
 *
 * @param {object} state
 * @returns {Array}
 */
export function visibleTasks(state) {
  return filterTasks(state.tasks, state.filters);
}

/**
 * Квадранты матрицы Эйзенхауэра (R4, ТЗ §3.3): раскладка строится по
 * приоритетам P0..P3. Порядок и подписи — эталон `007-final-hybrid`.
 */
export const MATRIX_QUADRANTS = [
  { id: '0', icon: '🔥', title: 'Срочно + Важно' },
  { id: '1', icon: '⚡', title: 'Важно, не срочно' },
  { id: '2', icon: '↑', title: 'Срочно, менее' },
  { id: '3', icon: '⏳', title: 'Позже / Делег.' },
];

/**
 * Собрать задачи в квадранты матрицы по приоритету (P0..P3).
 *
 * Задачи с приоритетом вне 0..3 (или без приоритета) попадают в `other` —
 * рендер матрицы их не показывает (список при этом их покажет).
 *
 * @param {Array} tasks задачи (обычно `visibleTasks(state)`).
 * @returns {{'0': Array, '1': Array, '2': Array, '3': Array, other: Array}}
 */
export function groupMatrix(tasks) {
  const groups = { '0': [], '1': [], '2': [], '3': [], other: [] };
  for (const task of tasks ?? []) {
    const priority = String(task?.priority ?? '');
    if (MATRIX_QUADRANTS.some((quad) => quad.id === priority)) {
      groups[priority].push(task);
    } else {
      groups.other.push(task);
    }
  }
  return groups;
}
