// Чистая логика экрана «Задачи» (вынесена из конструктора — карта t_5c4354b1).
//
// Решения без DOM и без клиента: как собрать запрос страницы, как склеить
// страницы, что показать вместо списка. Проверяется юнит-тестами в Node.

import { buildQuery, defaultFilters, hasActiveFilters, filterTasks } from '../../components/filters.js';
import { DEFAULT_PRIORITIES, priorityFromAxes } from '../../lib/user-priorities.js';
import { priorityLabel } from '../../components/statuses.js';

/** Размер страницы списка задач. */
export const PAGE_LIMIT = 50;

/** Начальное состояние экрана. */
export function initialState() {
  return {
    filters: defaultFilters(),
    searchOpen: false,
    tasks: [],
    counts: null,
    cursor: null,
    hasMore: false,
    loading: false,
    error: null,
    selected: null,
    busy: false,
    cardError: null,
    menuTask: null,
    // Категории справочника для формы редактирования (0.4.1).
    categories: [],
    // Свёрнутые секции списка по датам (0.7.10): {sectionId: true}.
    collapsedSections: {},
    // Занятость из внешних календарей (0.8.0): [{id, startsAt, endsAt, isAllDay, summary}].
    busySlots: [],
    // Подзадачи открытой карточки (0.8.0): null — ещё не загружены.
    subtasks: null,
    subtasksLoading: false,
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

/** Порядок и подписи секций списка по датам (0.7.10). */
export const DATE_SECTIONS = [
  { id: 'overdue', title: 'Просрочено' },
  { id: 'today', title: 'Сегодня' },
  { id: 'tomorrow', title: 'Завтра' },
  { id: 'week', title: 'На этой неделе' },
  { id: 'later', title: 'Позже' },
  { id: 'nodate', title: 'Без даты' },
];

/** Начало локального календарного дня. */
export function localDayStart(date) {
  const d = date instanceof Date ? date : new Date(date);
  if (Number.isNaN(d.getTime())) return null;
  return new Date(d.getFullYear(), d.getMonth(), d.getDate(), 0, 0, 0, 0);
}

/**
 * Разложить задачи по секциям дат: Просрочено → Сегодня → Завтра →
 * На этой неделе (послезавтра..+7 дней) → Позже → Без даты.
 *
 * Границы — по локальному календарному дню. Пустые секции не возвращаются.
 * Порядок внутри секции — по выбранной сортировке (ревью 0.7.10, п.3):
 *   'due' (дефолт) — по возрастанию срока, как раньше;
 *   'priority' — по приоритету 0→3, затем по сроку; без приоритета — в конце;
 *   'created' — новые сверху; без `createdAt` — в конце.
 * Задачи без срока (секция «Без даты») — в исходном порядке.
 *
 * @param {Array} tasks
 * @param {Date} [now]
 * @param {'due'|'priority'|'created'} [sort='due'] сортировка внутри секций.
 * @returns {Array<{id: string, title: string, tasks: Array}>}
 */
export function groupTasksByDate(tasks = [], now = new Date(), sort = 'due') {
  const today = localDayStart(now);
  const dayMs = 86_400_000;
  const buckets = { overdue: [], today: [], tomorrow: [], week: [], later: [], nodate: [] };
  for (const task of tasks) {
    const due = task?.dueAt ? new Date(task.dueAt) : null;
    if (!due || Number.isNaN(due.getTime())) {
      buckets.nodate.push(task);
      continue;
    }
    const dueStart = localDayStart(due);
    const diffDays = Math.round((dueStart.getTime() - today.getTime()) / dayMs);
    if (diffDays < 0) buckets.overdue.push(task);
    else if (diffDays === 0) buckets.today.push(task);
    else if (diffDays === 1) buckets.tomorrow.push(task);
    else if (diffDays <= 7) buckets.week.push(task);
    else buckets.later.push(task);
  }
  const time = (raw) => {
    const d = raw ? new Date(raw) : null;
    return d && !Number.isNaN(d.getTime()) ? d.getTime() : Number.POSITIVE_INFINITY;
  };
  const byDue = (a, b) => time(a.dueAt) - time(b.dueAt);
  const priorityRank = (t) => {
    const n = Number(t?.priority);
    return Number.isInteger(n) && n >= 0 && n <= 3 ? n : 99;
  };
  const comparators = {
    due: byDue,
    priority: (a, b) => priorityRank(a) - priorityRank(b) || byDue(a, b),
    // Новые сверху; без createdAt — в конец (как Infinity-время в filterTasks).
    created: (a, b) => {
      const at = time(a?.createdAt);
      const bt = time(b?.createdAt);
      if (at === bt) return 0;
      if (at === Number.POSITIVE_INFINITY) return 1;
      if (bt === Number.POSITIVE_INFINITY) return -1;
      return bt - at;
    },
  };
  const compare = comparators[sort] ?? byDue;
  for (const key of ['overdue', 'today', 'tomorrow', 'week', 'later']) {
    buckets[key].sort(compare);
  }
  return DATE_SECTIONS.map((section) => ({ ...section, tasks: buckets[section.id] })).filter(
    (section) => section.tasks.length > 0,
  );
}

/** Уникальные теги задач (встречающиеся в загруженных задачах), по алфавиту. */
export function uniqueTags(tasks = []) {
  const set = new Set();
  for (const task of tasks) {
    for (const tag of task?.tags ?? []) {
      const name = String(tag ?? '').trim();
      if (name) set.add(name);
    }
  }
  return [...set].sort((a, b) => a.localeCompare(b, 'ru'));
}

/**
 * Квадранты матрицы Эйзенхауэра (R4, ТЗ §3.3): раскладка строится по
 * приоритетам P0..P3. Порядок и подписи — эталон `007-final-hybrid`.
 */
export const MATRIX_QUADRANTS = [
  { id: '0', icon: 'flame', title: 'Срочно + Важно' },
  { id: '1', icon: 'bolt', title: 'Важно, не срочно' },
  { id: '2', icon: 'arrow-up', title: 'Срочно, менее' },
  { id: '3', icon: 'hourglass', title: 'Позже / Делег.' },
];

/**
 * Старый маппинг приоритета 0..3 → значения осей (позиция 0 = A, позиция 1 = B).
 * Совпадает с миграцией 0.7.3 (priority 0→t/t, 1→f/t, 2→t/f, 3→f/f).
 */
const LEGACY_AXIS = {
  0: { a: true, b: true },
  1: { a: false, b: true },
  2: { a: true, b: false },
  3: { a: false, b: false },
};

/**
 * Маппинг старого целого приоритета (0..3) → значения осей. Неизвестное
 * значение — null (задача уйдёт в `other` и не попадёт в матрицу).
 */
export function priorityToAxis(priority) {
  if (priority === null || priority === undefined) {
    return null;
  }
  if (typeof priority === 'string' && !priority.trim()) {
    return null;
  }
  const p = Number(priority);
  if (!Number.isInteger(p)) {
    return null;
  }
  return LEGACY_AXIS[p] ?? null;
}

/**
 * Значения осей задачи: {a, b} по двум пользовательским категориям.
 *
 * Если у задачи есть `priorities` (массив `{position, isSet}` либо
 * `{categoryId, isSet}` — формат API 0.7.3), они читаются приоритетом;
 * иначе — по старому полю `priority`. Отсутствующие строки читаются как
 * `false` (в четвёртый квадрант).
 *
 * @param {object} task
 * @param {Array|null} [priorities] две категории (для разрешения categoryId).
 * @returns {{a: boolean, b: boolean}|null}
 */
export function taskAxisValues(task, priorities = null) {
  const raw = task?.priorities;
  if (Array.isArray(raw) && raw.length > 0) {
    const byPosition = new Map();
    for (const item of raw) {
      if (!item || typeof item !== 'object') {
        continue;
      }
      if (typeof item.position === 'number') {
        byPosition.set(item.position, Boolean(item.isSet));
        continue;
      }
      if (typeof item.categoryId === 'string' && Array.isArray(priorities)) {
        const cat = priorities.find((c) => c?.id === item.categoryId);
        if (cat && typeof cat.position === 'number') {
          byPosition.set(cat.position, Boolean(item.isSet));
        }
      }
    }
    if (byPosition.size > 0) {
      return { a: byPosition.get(0) === true, b: byPosition.get(1) === true };
    }
  }
  return priorityToAxis(task?.priority);
}

/**
 * Готовность матрицы к показу: ровно две активные категории с заполненными
 * названиями и отрицательными названиями. Иначе — CTA вместо сетки.
 *
 * @param {Array|null} priorities две категории.
 * @returns {{ok: boolean, reason: string|null}}
 */
export function matrixReadiness(priorities) {
  if (!Array.isArray(priorities) || priorities.length !== 2) {
    return { ok: false, reason: 'missing' };
  }
  const cat0 = priorities.find((c) => c?.position === 0);
  const cat1 = priorities.find((c) => c?.position === 1);
  if (!cat0 || !cat1) {
    return { ok: false, reason: 'missing' };
  }
  for (const cat of [cat0, cat1]) {
    if (cat.isActive === false) {
      return { ok: false, reason: 'inactive' };
    }
    if (!String(cat.name ?? '').trim() || !String(cat.negativeName ?? '').trim()) {
      return { ok: false, reason: 'invalid' };
    }
  }
  return { ok: true, reason: null };
}

/**
 * Заголовки квадрантов матрицы с учётом пользовательских категорий.
 *
 * Если категории не заданы или равны дефолтам — возвращает эталонные подписи
 * `MATRIX_QUADRANTS` (как раньше). Иначе — заголовки из двух категорий:
 *   0 = A + B, 1 = ¬A + B, 2 = A + ¬B, 3 = ¬A + ¬B.
 *
 * @param {Array|null} priorities две категории [{name, negativeName}] или null.
 * @returns {Array<{id: string, icon: string, title: string}>}
 */
export function matrixQuadrants(priorities = null) {
  if (!Array.isArray(priorities) || priorities.length !== 2) {
    return MATRIX_QUADRANTS;
  }
  const cat0 = priorities.find((c) => c?.position === 0);
  const cat1 = priorities.find((c) => c?.position === 1);
  if (!cat0 || !cat1) {
    return MATRIX_QUADRANTS;
  }
  const isDefault =
    cat0.name === DEFAULT_PRIORITIES[0].name &&
    cat0.negativeName === DEFAULT_PRIORITIES[0].negativeName &&
    cat1.name === DEFAULT_PRIORITIES[1].name &&
    cat1.negativeName === DEFAULT_PRIORITIES[1].negativeName;
  if (isDefault) {
    return MATRIX_QUADRANTS;
  }
  return [
    { id: '0', icon: 'flame', title: `${cat0.name} + ${cat1.name}` },
    { id: '1', icon: 'bolt', title: `${cat1.name}, ${cat0.negativeName}` },
    { id: '2', icon: 'arrow-up', title: `${cat0.name}, ${cat1.negativeName}` },
    { id: '3', icon: 'hourglass', title: `${cat0.negativeName} + ${cat1.negativeName}` },
  ];
}

/**
 * Приоритет задачи 0..3 из значений осей. Legacy `task.priority` — только
 * фолбэк, когда осей нет. Неизвестное значение — `task.priority`, если он валиден, иначе null.
 *
 * @param {object} task
 * @param {Array|null} [priorities] две категории (для разрешения categoryId).
 * @returns {number|null}
 */
export function taskPriority(task, priorities = null) {
  const values = taskAxisValues(task, priorities);
  if (values) {
    const p = priorityFromAxes(values);
    if (p !== null) {
      return p;
    }
  }
  const legacy = Number(task?.priority);
  return Number.isInteger(legacy) && legacy >= 0 && legacy <= 3 ? legacy : null;
}

/**
 * Заголовок квадранта задачи из `matrixQuadrants(priorities)`. Фолбэк —
 * `priorityLabel(taskPriority(task, priorities))`.
 *
 * @param {object} task
 * @param {Array|null} [priorities]
 * @returns {string}
 */
export function taskPriorityTitle(task, priorities = null) {
  const priority = taskPriority(task, priorities);
  if (priority === null) {
    return priorityLabel(task?.priority);
  }
  const quadrants = matrixQuadrants(priorities);
  const quadrant = quadrants.find((q) => q.id === String(priority));
  return quadrant?.title ?? priorityLabel(priority);
}

/**
 * Собрать задачи в квадранты матрицы по значениям осей пользовательских
 * категорий (позиция 0 = A, позиция 1 = B). Квадранты:
 *   0 = A + B, 1 = ¬A + B, 2 = A + ¬B, 3 = ¬A + ¬B.
 *
 * Задачи, у которых нет ни значений осей, ни старого приоритета, попадают в
 * `other` — рендер матрицы их не показывает (список при этом их покажет).
 *
 * @param {Array} tasks задачи (обычно `visibleTasks(state)`).
 * @param {Array|null} [priorities] две пользовательские категории (для
 *   разрешения `categoryId` в `task.priorities`).
 * @returns {{'0': Array, '1': Array, '2': Array, '3': Array, other: Array}}
 */
export function groupMatrix(tasks, priorities = null) {
  const groups = { '0': [], '1': [], '2': [], '3': [], other: [] };
  for (const task of tasks ?? []) {
    const values = taskAxisValues(task, priorities);
    if (!values) {
      groups.other.push(task);
      continue;
    }
    const quadrant = values.a ? (values.b ? '0' : '2') : (values.b ? '1' : '3');
    groups[quadrant].push(task);
  }
  return groups;
}

const MONTHS_RU = [
  'Январь', 'Февраль', 'Март', 'Апрель', 'Май', 'Июнь',
  'Июль', 'Август', 'Сентябрь', 'Октябрь', 'Ноябрь', 'Декабрь',
];

const WEEKDAY_HEADERS_RU = ['Пн', 'Вт', 'Ср', 'Чт', 'Пт', 'Сб', 'Вс'];

function pad2(n) {
  return String(n).padStart(2, '0');
}

function dateParts(d) {
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}`;
}

/** Местная дата значения ISO → 'YYYY-MM-DD' (null — недопустимое/пустое значение). */
export function toLocalDay(iso) {
  if (!iso) {
    return null;
  }
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return null;
  }
  return dateParts(date);
}

/** Разделить задачи на срочные (есть валидный dueAt) и без даты. */
export function splitByDue(tasks = []) {
  const dated = [];
  const noDate = [];
  for (const task of tasks ?? []) {
    const due = task?.dueAt ? new Date(task.dueAt) : null;
    if (task && due && !Number.isNaN(due.getTime())) {
      dated.push(task);
    } else {
      noDate.push(task);
    }
  }
  return { dated, noDate };
}

/** Сгруппировать задачи по дням месяца (ключ — 'YYYY-MM-DD'). Без даты — пропускаются. */
export function groupByDay(tasks = []) {
  const groups = {};
  for (const task of tasks ?? []) {
    const day = toLocalDay(task?.dueAt);
    if (!day) {
      continue;
    }
    if (!groups[day]) {
      groups[day] = [];
    }
    groups[day].push(task);
  }
  return groups;
}

/**
 * Полоса Ганта для задачи: диапазон startAt..dueAt.
 *
 * Если startAt отсутствует (или не разбирается, или позже срока) — полоса
 * в день dueAt. Без dueAt — null (задача без даты).
 *
 * @param {object} task
 * @returns {{start: Date, end: Date, day: string}|null}
 */
export function ganttBar(task) {
  if (!task) {
    return null;
  }
  const due = task.dueAt ? new Date(task.dueAt) : null;
  if (!due || Number.isNaN(due.getTime())) {
    return null;
  }
  const raw = task.startAt ? new Date(task.startAt) : null;
  let start = null;
  if (raw && !Number.isNaN(raw.getTime()) && raw.getTime() <= due.getTime()) {
    start = raw;
  }
  if (!start) {
    start = due;
  }
  return { start, end: due, day: toLocalDay(task.dueAt) };
}

/**
 * Ось Ганта: все дни от самой ранней полосы до самого позднего срока.
 *
 * @returns {{days: string[], minDay: string, maxDay: string}|null} null — задач без даты нет.
 */
export function ganttDays(tasks = []) {
  let minDay = null;
  let maxDay = null;
  for (const task of tasks ?? []) {
    const bar = ganttBar(task);
    if (!bar) {
      continue;
    }
    const startDay = dateParts(bar.start);
    const endDay = dateParts(bar.end);
    if (!minDay || startDay < minDay) {
      minDay = startDay;
    }
    if (!maxDay || endDay > maxDay) {
      maxDay = endDay;
    }
  }
  if (!minDay) {
    return null;
  }
  const days = [];
  const cursor = new Date(`${minDay}T00:00:00`);
  const end = new Date(`${maxDay}T00:00:00`);
  while (cursor <= end) {
    days.push(dateParts(cursor));
    cursor.setDate(cursor.getDate() + 1);
  }
  return { days, minDay, maxDay };
}

/** Сколько дней в месяце (month — 0-индексированный). */
export function daysInMonth(year, month) {
  return new Date(year, month + 1, 0).getDate();
}

/** Заголовок месяца: «Декабрь 2026». */
export function monthLabel(year, month) {
  return `${MONTHS_RU[month] ?? ''} ${year}`.trim();
}

/** Названия дней недели для шапки календаря (Пн..Вс). */
export function weekdayHeaders() {
  return [...WEEKDAY_HEADERS_RU];
}

/**
 * Ячейки сетки календаря: 42 дня, начиная с понедельника недели, содержащей
 * 1 число месяца. Ячейки вне месяца помечены inMonth=false (показаны бледно).
 *
 * @returns {Array<{iso: string, day: number, inMonth: boolean}>}
 */
export function calendarCells(year, month) {
  const first = new Date(year, month, 1);
  const offset = (first.getDay() + 6) % 7;
  const start = new Date(year, month, 1 - offset);
  const cells = [];
  for (let i = 0; i < 42; i += 1) {
    const d = new Date(start.getFullYear(), start.getMonth(), start.getDate() + i);
    cells.push({
      iso: dateParts(d),
      day: d.getDate(),
      inMonth: d.getMonth() === month && d.getFullYear() === year,
    });
  }
  return cells;
}

/** Сдвинуть месяц на delta (отрицательно — назад). */
export function shiftMonth(year, month, delta) {
  const d = new Date(year, month + delta, 1);
  return { year: d.getFullYear(), month: d.getMonth() };
}

const WEEKDAYS_RU = ['Вс', 'Пн', 'Вт', 'Ср', 'Чт', 'Пт', 'Сб'];

/** Подпись дня для заголовка списка дня: «Пн, 8 дек». */
export function dayLabelRu(iso) {
  if (!iso) {
    return '';
  }
  const d = new Date(`${iso}T12:00:00`);
  if (Number.isNaN(d.getTime())) {
    return '';
  }
  const weekday = WEEKDAYS_RU[d.getDay()];
  const month = MONTHS_RU[d.getMonth()].slice(0, 3).toLowerCase();
  return `${weekday}, ${d.getDate()} ${month}`;
}
