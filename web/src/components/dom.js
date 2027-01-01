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
 *   сегодня  → «14:30 сегодня» (или «сегодня» — без времени)
 *   не сегодня, с временем → «10 дек., 11:00»
 *   не сегодня, без времени → «10 дек., чт» (только день недели)
 *
 * @param {string|null} iso метка ISO-8601 из API.
 * @param {Date} [now] текущая дата (для испытаний).
 * @param {boolean} [hasTime=true] есть ли явное время (0.3.0-1).
 * @returns {string} пустая строка, если срока нет или он не разобран.
 */
export function formatDue(iso, now = new Date(), hasTime = true) {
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
    return hasTime ? `${timeFormatter.format(date)} сегодня` : 'сегодня';
  }
  const day = dateFormatter.format(date);
  if (!hasTime) {
    return `${day}, ${weekdayFormatter.format(date)}`;
  }
  return `${day}, ${timeFormatter.format(date)}`;
}

/**
 * Время из ISO-метки «HH:MM» (локально); пустая строка — если метки нет.
 *
 * @param {string|null} iso метка ISO-8601 из API.
 * @returns {string}
 */
export function formatTime(iso) {
  if (!iso) return '';
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return '';
  return timeFormatter.format(date);
}

/**
 * Полная дата (для карточки задачи).
 *
 * @param {string|null} iso метка ISO-8601 из API.
 * @param {boolean} [hasTime=true] есть ли явное время (0.3.0-1).
 * @returns {string} пустая строка, если срока нет или он не разобран.
 */
export function formatFull(iso, hasTime = true) {
  if (!iso) {
    return '';
  }
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return '';
  }
  const datePart = fullFormatter.format(date);
  return hasTime ? `${datePart} ${timeFormatter.format(date)}` : datePart;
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
