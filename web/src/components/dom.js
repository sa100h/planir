//! Мелкие помощники DOM для экранов Mini App (P7-T2).
//!
//! Правило репозитория и ТЗ: внешние данные попадают в разметку **только** через
//! `textContent`/`setAttribute`; `innerHTML` не используется нигде — иначе
//! заголовок задачи вида `<script>…</script>` стал бы исполняемым кодом (AC
//! карты P7-T2 про XSS).

/**
 * Создать элемент.
 *
 * @param {string} tag имя тега.
 * @param {object} [options]
 * @param {string} [options.className] классы через пробел.
 * @param {string|number|null} [options.text] текст (ставится `textContent`).
 * @param {object} [options.attrs] атрибуты; `null`/`undefined`/`false` пропускаются.
 * @param {object} [options.on] обработчики `{ событие: функция }`.
 * @param {Array<Node|null>} [options.children] дочерние узлы.
 * @returns {HTMLElement}
 */
export function el(tag, { className = '', text = null, attrs = {}, on = {}, children = [] } = {}) {
  const node = document.createElement(tag);
  if (className) {
    node.className = className;
  }
  if (text !== null) {
    node.textContent = String(text);
  }
  for (const [name, value] of Object.entries(attrs)) {
    if (value !== null && value !== undefined && value !== false) {
      node.setAttribute(name, String(value));
    }
  }
  for (const [type, handler] of Object.entries(on)) {
    node.addEventListener(type, handler);
  }
  for (const child of children) {
    if (child) {
      node.append(child);
    }
  }
  return node;
}

/** Убрать всё содержимое узла. */
export function clear(node) {
  while (node.firstChild) {
    node.removeChild(node.firstChild);
  }
}

/** Заменить содержимое узла набором элементов. */
export function mount(container, ...nodes) {
  clear(container);
  container.append(...nodes.filter(Boolean));
}

const dateFormatter = new Intl.DateTimeFormat('ru-RU', { day: 'numeric', month: 'short' });
const timeFormatter = new Intl.DateTimeFormat('ru-RU', { hour: '2-digit', minute: '2-digit', hour12: false });
const weekdayFormatter = new Intl.DateTimeFormat('ru-RU', { weekday: 'short' });
const fullFormatter = new Intl.DateTimeFormat('ru-RU', { day: '2-digit', month: '2-digit', year: 'numeric' });

/**
 * Срок задачи человеческим языком (R3, ТЗ §3.2):
 *   сегодня  → «14:30 сегодня»
 *   не сегодня, с временем → «10 дек., 11:00»
 *   не сегодня, полночь → «10 дек., чт» (без времени — только день недели)
 *
 * @param {string|null} iso метка ISO-8601 из API.
 * @param {Date} [now] текущая дата (для испытаний).
 * @returns {string} пустая строка, если срока нет или он не разобран.
 */
export function formatDue(iso, now = new Date()) {
  if (!iso) {
    return '';
  }
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return '';
  }
  const sameDay =
    date.getFullYear() === now.getFullYear() &&
    date.getMonth() === now.getMonth() &&
    date.getDate() === now.getDate();
  if (sameDay) {
    return `${timeFormatter.format(date)} сегодня`;
  }
  const day = dateFormatter.format(date);
  const sameMidnight = date.getHours() === 0 && date.getMinutes() === 0;
  return sameMidnight
    ? `${day}, ${weekdayFormatter.format(date)}`
    : `${day}, ${timeFormatter.format(date)}`;
}

/** Полная дата (для карточки задачи). */
export function formatFull(iso) {
  if (!iso) {
    return '';
  }
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? '' : `${fullFormatter.format(date)} ${timeFormatter.format(date)}`;
}

/**
 * Срок в прошлом и задача не закрыта?
 *
 * @param {{dueAt?: string|null, status?: string}} task задача из API.
 * @param {Date} [now] текущее время (для испытаний).
 * @returns {boolean}
 */
export function isOverdue(task, now = new Date()) {
  if (!task?.dueAt || task.status === 'done' || task.status === 'canceled') {
    return false;
  }
  const due = new Date(task.dueAt);
  return !Number.isNaN(due.getTime()) && due.getTime() < now.getTime();
}
