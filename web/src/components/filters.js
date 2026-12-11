//! Шапка + панель фильтров-иконок (R3, ТЗ §2 и §3.2).
//!
//! Шапка: заголовок «Планир» слева, кнопка «🔍» справа; по тапу раскрывается
//! строка поиска (кнопка — SVG 24×24 из icons.js, 0.3.0-6). Ниже — 6 кнопок-
//! фильтров без текста с счётчиком в правом верхнем углу: список все (по
//! умолчанию), пламя P0, молния P1, зелёная стрелка вверх P2, песочные часы
//! P3, галочка выполненные. Счётчики приходят с сервера (0.3.0-2) — агрегат
//! по всем задачам; перерасчёт на клиенте убран.

import { el } from './dom.js';
import { renderIcon } from './icons.js';

/** Определения 6 фильтров-иконок в порядке отображения (иконки — SVG из icons.js). */
export const FILTERS = [
  { id: 'all', icon: 'list', label: 'Все задачи' },
  { id: '0', icon: 'flame', label: 'P0 · Срочно' },
  { id: '1', icon: 'bolt', label: 'P1 · Обычно' },
  { id: '2', icon: 'arrow-up', label: 'P2 · Позже', green: true },
  { id: '3', icon: 'hourglass', label: 'P3 · Низкий' },
  { id: 'done', icon: 'check', label: 'Выполненные' },
];

/** Значения фильтров по умолчанию — 📋 «невыполненные». */
export function defaultFilters() {
  return { filter: 'all', q: '' };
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
  return value.filter !== 'all' || (value.q ?? '').trim() !== '';
}

/**
 * Отбор задач по фильтру: выполненные скрыты при всех фильтрах кроме `✓`,
 * поиск — по заголовку и тегам.
 *
 * @param {Array} tasks сырые задачи из API.
 * @param {{filter: string, q: string}} value фильтры интерфейса.
 * @returns {Array} задачи для показа.
 */
export function filterTasks(tasks, value) {
  const search = (value.q ?? '').trim().toLowerCase();
  return tasks.filter((task) => {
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
 * @returns {HTMLElement}
 */
export function createFilterBar({ value, onChange, counts = null }) {
  const resolved = counts ?? { all: 0, done: 0, '0': 0, '1': 0, '2': 0, '3': 0 };
  const buttons = FILTERS.map((def) => {
    const counter = el('span', { className: 'b', text: String(resolved[def.id] ?? 0) });
    const icon = el('span', { className: 'i', children: [renderIcon(def.icon)] });
    const btn = el('button', {
      className: `chip-ico${def.green ? ' chip-ico-green' : ''}${value.filter === def.id ? ' active' : ''}`,
      attrs: {
        type: 'button',
        'data-f': def.id,
        title: def.label,
        'aria-label': def.label,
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
