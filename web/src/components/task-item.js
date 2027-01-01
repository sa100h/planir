//! Строка списка задач: дата, заголовок, теги, приоритет (P7-T2 / R3).
//!
//! Строка — кнопка с цветной подложкой приоритета (производный 0..3 из осей); выполненная задача
//! — серая с зачёркиванием. Текст задачи ставится через `textContent` (см.
//! `components/dom.js`), поэтому заголовок с `<script>` остаётся текстом.
//!
//! Свайпы (0.3.0-10): вправо ≥ порога → `onDone(task)` (галочка); влево ≥
//! порога → `onMenu(task)` (меню действий); иначе — обычный тап, `onOpen(task)`.
//! Движение по вертикали или сдвиг < порога — свайпом не считается и ничего
//! не запускает (вертикальный скролл списка не ломается).
//!
//! Индикаторы (0.7.2): на свободной стороне от карточки, против движения —
//! свайп влево → справа голубой квадрат со тремя полосками (меню); свайп вправо
//! → слева зелёный квадрат со стрелкой (выполнить). Индикатор обновляется в
//! реальном времени по прогрессу смещения, плавно появляется/исчезает и не
//! перекрывает карточку (она движется над ним, без layout shift).

import { el, formatDue, formatTime, isOverdue } from './dom.js';
import { renderIcon } from './icons.js';
import { STATUS_LABELS } from './statuses.js';
import { swipeAction, swipeCommitThreshold, swipeState } from './task-swipe.js';
import { attachTaskDrag } from './drag-overlay.js';
import { taskPriority, taskPriorityTitle } from '../screens/backlog/logic.js';

/** Порог сдвига для подавления клика: drag, не достигший порога свайпа,
 *  всё равно не должен раскрывать карточку (тап без сдвига — это `onOpen`). */
const DRAG_SUPPRESS_PX = 12;

const WEEKDAY_RU = { MO: 'пн', TU: 'вт', WE: 'ср', TH: 'чт', FR: 'пт', SA: 'сб', SU: 'вс' };

/** Подпись правила повтора для бейджа задачи (0.8.0). */
export function recurrenceLabel(rule) {
  if (!rule) return '';
  const value = String(rule).trim();
  if (value === 'daily') return 'каждый день';
  if (value === 'weekdays') return 'по будням';
  if (value === 'weekly') return 'каждую неделю';
  if (value === 'monthly') return 'каждый месяц';
  if (value === 'yearly') return 'каждый год';
  if (value.startsWith('weekly:')) {
    const days = value.slice(7).split(',').map((d) => WEEKDAY_RU[d] ?? d).filter(Boolean);
    return days.length ? `по ${days.join('/')}` : 'каждую неделю';
  }
  if (value.startsWith('monthly:')) {
    const day = value.slice(8);
    return day === 'last' ? 'в последний день' : `каждое ${day} число`;
  }
  if (value.startsWith('every:')) {
    const [, n, unit] = value.split(':');
    const label = unit === 'weeks' ? 'нед.' : 'дн.';
    return `каждые ${n} ${label}`;
  }
  return 'повтор';
}

/** Минимальный горизонтальный сдвиг, при котором показываем индикатор. */
const INDICATOR_MIN_PX = 4;

/**
 * Собрать строку списка.
 *
 * @param {object} task задача из API.
 * @param {object} options
 * @param {(task: object) => void} options.onOpen открыть карточку.
 * @param {(task: object) => void} [options.onDone] свайп вправо — выполнить.
 * @param {(task: object) => void} [options.onMenu] свайп влево — меню действий.
 * @param {(task: object, action: object) => void} [options.onDragAction]
 *   long-press drag: `{ type: 'priority', priority }` | `{ type: 'delete' }` | null (отмена).
 * @param {Date} [options.now] текущее время (для испытаний).
 * @param {Array} [options.priorities] две оси (position 0/1) — для заголовка бейджа.
 * @returns {HTMLElement}
 */
export function createTaskItem(task, { onOpen, onDone, onMenu, onDragAction, now = new Date(), priorities = null, timeRange = false }) {
  const done = task.status === 'done';
  const due = formatDue(task.dueAt, now, task.dueHasTime);
  const overdue = isOverdue(task, now);
  const derivedPriority = taskPriority(task, priorities);

  // 0.8.0: время начала — в календаре показываем интервал «10:00–18:00»,
  // если у задачи есть и время начала, и время срока в один день.
  const startTime = task.startHasTime ? formatTime(task.startAt) : '';
  const dueTime = task.dueHasTime ? formatTime(task.dueAt) : '';
  const sameDay = Boolean(task.startAt && task.dueAt) &&
    new Date(task.startAt).toDateString() === new Date(task.dueAt).toDateString();
  const dueText = timeRange && startTime && dueTime && sameDay
    ? `${startTime}–${dueTime}`
    : (due || 'без срока');

  const row = el('div', {
    className: 'task-item-row',
    children: [
      el('span', {
        className: `task-due${overdue ? ' task-due-overdue' : ''}${due ? '' : ' task-due-empty'}`,
        text: dueText,
      }),
      el('h3', { className: 'task-title', text: task.title ?? '' }),
    ],
  });

  const meta = el('div', {
    className: 'task-meta',
    children: [
      ...(task._pending ? [el('span', {
        className: 'chip chip-pending',
        text: 'Ожидание синхронизации',
      })] : []),
      el('span', {
        className: `chip chip-status chip-${task.status}`,
        text: STATUS_LABELS[task.status] ?? task.status,
      }),
      el('span', {
        className: `chip chip-priority chip-priority-${derivedPriority ?? 'none'}`,
        text: taskPriorityTitle(task, priorities),
      }),
      ...(task.recurrenceRule
        ? [el('span', {
            className: 'chip chip-recurrence',
            text: `↻ ${recurrenceLabel(task.recurrenceRule)}`,
          })]
        : []),
      ...(task.subtaskCounts && task.subtaskCounts.total > 0
        ? [el('span', {
            className: 'chip chip-subtasks',
            text: `☑ ${task.subtaskCounts.done}/${task.subtaskCounts.total}`,
          })]
        : []),
      ...(task.tags ?? []).map((tag) => el('span', { className: 'chip chip-tag', text: `#${tag}` })),
    ],
  });

  const priority = derivedPriority;
  const colorClass = done
    ? 'task-item-done'
    : /^[0-3]$/.test(String(priority))
      ? `task-item-p${priority}`
      : '';

  // Индикатор справа: голубой квадрат со тремя полосками (меню) — свайп влево.
  const indicatorRight = el('span', {
    className: 'task-swipe-indicator task-swipe-indicator-right',
    attrs: { 'aria-hidden': 'true' },
    children: [renderIcon('menu')],
  });
  // Индикатор слева: зелёный квадрат со стрелкой (выполнить) — свайп вправо.
  const indicatorLeft = el('span', {
    className: 'task-swipe-indicator task-swipe-indicator-left',
    attrs: { 'aria-hidden': 'true' },
    children: [renderIcon('arrow-right')],
  });

  // Внутренний карточный контейнер — именно он движется за пальцем,
  // поэтому индикаторы (абсолютные, на обёртке) остаются на свободной стороне.
  const card = el('div', {
    className: 'task-item-card',
    children: [row, meta],
  });

  let startX = null;
  let startY = null;
  let suppressClick = false;
  let drag = null;
  let tracking = false;

  const commitThreshold = () => swipeCommitThreshold(typeof item !== 'undefined' ? item.offsetWidth : 0);

  // Доступное состояние свайпа для UI: направление, прогресс, порог.
  let currentSwipe = { direction: null, progress: 0, thresholdMet: false, threshold: 0 };

  // Показать/скрыть индикатор по прогрессу смещения (0..1).
  const setIndicator = (node, progress) => {
    if (!node) return;
    const p = Number(progress);
    if (!Number.isFinite(p) || p <= 0) {
      node.style.opacity = '0';
      node.style.transform = 'translateY(-50%) scale(0.55)';
      return;
    }
    const clamped = Math.min(p, 1);
    node.style.opacity = String(Math.min(0.2 + clamped, 1).toFixed(3));
    node.style.transform = `translateY(-50%) scale(${(0.55 + 0.45 * clamped).toFixed(3)})`;
  };

  const setSwipeState = (state) => {
    currentSwipe = state;
    if (item && item.setAttribute) {
      item.setAttribute('data-swipe-direction', state.direction ?? '');
      item.setAttribute('data-swipe-progress', String(Number(state.progress.toFixed(3))));
      item.setAttribute('data-swipe-threshold-met', state.thresholdMet ? 'true' : 'false');
    }
    if (state.direction === 'right') {
      setIndicator(indicatorLeft, state.progress);
      setIndicator(indicatorRight, 0);
    } else if (state.direction === 'left') {
      setIndicator(indicatorRight, state.progress);
      setIndicator(indicatorLeft, 0);
    } else {
      setIndicator(indicatorLeft, 0);
      setIndicator(indicatorRight, 0);
    }
  };

  // Публичное состояние свайпа карточки (для UI/тестов).
  const getSwipeState = () => ({ ...currentSwipe });

  const setTransform = (dx) => {
    if (card && card.style) {
      card.style.transform = dx ? `translateX(${Math.round(dx)}px)` : '';
    }
  };

  const stopTracking = () => {
    if (tracking) {
      tracking = false;
      item.classList.remove('task-item-tracking');
    }
    setTransform(0);
  };

  const resetSwipe = () => {
    if (item) {
      item.classList.remove('task-item-swipe-right');
      item.classList.remove('task-item-swipe-left');
    }
  };

  const item = el('li', {
    className: `task-item${colorClass ? ' ' + colorClass : ''}`,
    attrs: {
      'data-task-id': task.id,
      tabindex: '0',
      role: 'button',
    },
    on: {
      click: () => {
        if (drag?.consumeSuppress() || suppressClick) {
          suppressClick = false;
          return;
        }
        onOpen(task);
      },
      keydown: (event) => {
        if (drag?.isDragging()) return;
        if (event.key === 'Enter' || event.key === ' ') {
          event.preventDefault();
          onOpen(task);
        }
      },
      pointerdown: (event) => {
        if (event.pointerType === 'mouse' && event.button !== 0) {
          return;
        }
        startX = event.clientX;
        startY = event.clientY;
        suppressClick = false;
      },
      pointermove: (event) => {
        if (drag?.isDragging()) {
          return;
        }
        if (startX === null || startY === null) {
          return;
        }
        const dx = event.clientX - startX;
        const dy = event.clientY - startY;
        // Горизонтальный жест: карточка следует за пальцем в реальном времени.
        if (Math.abs(dx) > INDICATOR_MIN_PX && Math.abs(dx) > Math.abs(dy)) {
          tracking = true;
          item.classList.add('task-item-tracking');
          setTransform(dx);
          resetSwipe();
          const state = swipeState(dx, typeof item !== 'undefined' ? item.offsetWidth : 0);
          setSwipeState(state);
          if (state.thresholdMet) {
            item.classList.add(dx > 0 ? 'task-item-swipe-right' : 'task-item-swipe-left');
          }
        }
      },
      pointerup: (event) => {
        if (drag?.wasDrag()) {
          // Drag-жест: свайп не использовать, карточка не откроется (click подавлен через consumeSuppress).
          stopTracking();
          resetSwipe();
          setSwipeState({ direction: null, progress: 0, thresholdMet: false, threshold: 0 });
          startX = null;
          startY = null;
          return;
        }
        if (startX === null || startY === null) {
          return;
        }
        const dx = (event.clientX ?? startX) - startX;
        const dy = (event.clientY ?? startY) - startY;
        const action = swipeAction(dx, dy, commitThreshold());
        stopTracking();
        resetSwipe();
        setSwipeState({ direction: null, progress: 0, thresholdMet: false, threshold: 0 });
        startX = null;
        startY = null;
        const dragged = Math.abs(dx) > DRAG_SUPPRESS_PX || Math.abs(dy) > DRAG_SUPPRESS_PX;
        if (dragged || action !== 'none') {
          suppressClick = true;
        }
        if (action === 'done') {
          // 0.7.11: анимация схлопывания должна успеть проиграть до re-render.
          const reduceMotion = globalThis.matchMedia?.('(prefers-reduced-motion: reduce)')?.matches;
          // В stub-DOM (юнит-тесты) нет раскладки: анимировать нечего — вызываем сразу.
          const canAnimate = item.isConnected === true && typeof item.scrollHeight === 'number' && item.scrollHeight > 0;
          if (reduceMotion || !canAnimate || typeof globalThis.setTimeout !== 'function') {
            onDone?.(task);
          } else {
            item.style.maxHeight = `${item.scrollHeight}px`;
            // Принудительный reflow, чтобы transition увидел стартовое значение.
            void item.getBoundingClientRect?.();
            item.classList.add('task-item-collapsing');
            globalThis.setTimeout(() => onDone?.(task), 240);
          }
        } else if (action === 'menu') {
          onMenu?.(task);
        }
      },
      pointercancel: () => {
        stopTracking();
        resetSwipe();
        setSwipeState({ direction: null, progress: 0, thresholdMet: false, threshold: 0 });
        startX = null;
        startY = null;
        suppressClick = false;
      },
      pointerleave: () => {
        stopTracking();
        resetSwipe();
        setSwipeState({ direction: null, progress: 0, thresholdMet: false, threshold: 0 });
        startX = null;
        startY = null;
      },
    },
    children: [indicatorRight, indicatorLeft, card],
  });

  if (overdue) {
    item.classList.add('task-item-overdue');
  }

  // Вертикальная прокрутка списка не должна заблокироваться горизонтальным
  // свайпом: вертикальный скролл — браузеру, горизонтальный жест — нам.
  // touch-action — CSS-only; HTML-атрибут setAttribute мёртв, выставляем inline.
  item.style.touchAction = 'pan-y';

  // Long-press drag (0.4.5): оверлей с зонами квадрантов + «Удалить».
  drag = attachTaskDrag(item, task, { onAction: onDragAction, draggingClass: 'task-item-dragging', priorities });

  item.swipeState = getSwipeState;

  return item;
}