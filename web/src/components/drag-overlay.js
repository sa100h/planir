//! Перетаскивание задачи по зонам (0.4.5).
//!
//! Долгое нажатие (порог LONG_PRESS_MS 350 мс; движение > MOVE_CANCEL_PX 12 отменяет)
//! поднимает задачу и открывает оверлей с зонами: 4 квадранта приоритета + «Удалить». Подписи и aria — заголовки квадрантов из осей (пользовательские названия).
//! Отпускание над зоной выполняет действие: `priority` (переназначить приоритет) или
//! `delete`. Отпускание вне зон / Escape / отмена жеста → `null` (отмена).
//!
//! Без анимации физики — только простая легенда состояния (CSS .drag-overlay).
//! DOM-свободный (кроме document/body): тесты стыкуют его через stub.

import { el } from './dom.js';
import { renderIcon } from './icons.js';
import { matrixQuadrants } from '../screens/backlog/logic.js';

export const LONG_PRESS_MS = 350;
export const MOVE_CANCEL_PX = 12;

function vibrateOnce(ms = 10) {
  if (typeof navigator !== 'undefined' && typeof navigator.vibrate === 'function') {
    try { navigator.vibrate(ms); } catch { /* best-effort */ }
  }
}

/**
 * Привязать long-press drag к узлу задачи (task-item, q-item).
 *
 * @returns {{ isDragging: () => boolean, wasDrag: () => boolean,
 *   consumeSuppress: () => boolean, cancel: () => void }}
 */
export function attachTaskDrag(item, task, { onAction, draggingClass = 'task-item-dragging', priorities = null } = {}) {
  let timer = null;
  let gestureActive = false;
  let pendingSuppress = false;
  let drag = null;
  let removeGestureMove = null;

  const clearTimer = () => {
    if (timer !== null) { clearTimeout(timer); timer = null; }
  };

  const cleanupGesture = () => {
    clearTimer();
    if (removeGestureMove) { removeGestureMove(); removeGestureMove = null; }
    gestureActive = false;
  };

  const cancelAll = () => {
    cleanupGesture();
    if (drag) { drag.cancel(); drag = null; }
  };

  const onPointerDown = (event) => {
    if (gestureActive) return;
    if (event.pointerType === 'mouse' && event.button !== 0) return;
    if (typeof event.isPrimary === 'boolean' && event.isPrimary === false) return;
    gestureActive = true;
    pendingSuppress = false;
    const startX = event.clientX ?? 0;
    const startY = event.clientY ?? 0;
    timer = setTimeout(() => activate(), LONG_PRESS_MS);
    const onMove = (moveEvent) => {
      if (!gestureActive || drag) return;
      const dx = (moveEvent.clientX ?? 0) - startX;
      const dy = (moveEvent.clientY ?? 0) - startY;
      if (Math.abs(dx) > MOVE_CANCEL_PX || Math.abs(dy) > MOVE_CANCEL_PX) clearTimer();
    };
    item.addEventListener?.('pointermove', onMove);
    removeGestureMove = () => item.removeEventListener?.('pointermove', onMove);
  };

  const onPointerUp = () => {
    cleanupGesture();
    if (drag) { drag.cancel(); drag = null; }
  };

  const onPointerCancel = () => {
    cleanupGesture();
    if (drag) { drag.cancel(); drag = null; }
  };

  const activate = () => {
    timer = null;
    if (!gestureActive) return;
    drag = beginDrag();
  };

  const beginDrag = () => {
    vibrateOnce();
    // Блокируем прокрутку на время drag: иначе жест уходит в нативный скролл
    // (контейнер .q-list / .task-list скроллится, браузер срабатывает pointercancel).
    const prevTouchAction = item.style?.touchAction;
    if (item.style) item.style.touchAction = 'none';
    document.body?.classList?.add('drag-active');
    const stopScroll = (event) => { if (!event.cancelable) return; event.preventDefault(); };
    document.addEventListener?.('touchmove', stopScroll, { passive: false });
    // 0.7.2: не дать WebKit начать выделение текста поверх overlay/ghost во время drag
    const stopSelect = (event) => { if (!event.cancelable) return; event.preventDefault(); };
    document.addEventListener?.('selectstart', stopSelect, { capture: true, passive: false });

    const overlay = buildOverlay(priorities);
    document.body?.append?.(overlay.root);
    item.classList.add(draggingClass);

    let activeZone = null;
    let cleanedUp = false;
    const ghost = overlay.ghost;

    const setZone = (entry) => {
      if (activeZone === entry) return;
      if (activeZone) activeZone.node.classList.remove('drag-zone-active');
      activeZone = entry;
      if (activeZone) activeZone.node.classList.add('drag-zone-active');
      // 0.7.11: подсветить квадрант-цель в матрице (data-drop-target на .quad).
      const quadId = entry?.action?.priority;
      document.querySelectorAll?.('.quad[data-quad]').forEach((q) => {
        if (q.getAttribute('data-quad') === String(quadId)) {
          q.setAttribute('data-drop-target', 'true');
        } else {
          q.removeAttribute('data-drop-target');
        }
      });
    };

    for (const entry of overlay.entries) {
      entry.node.addEventListener('pointerenter', () => setZone(entry));
      entry.node.addEventListener('pointermove', () => setZone(entry));
      entry.node.addEventListener('pointerleave', () => { if (activeZone === entry) setZone(null); });
    }

    const setGhostPosition = (node, x, y) => {
      if (node && node.style) {
        node.style.transform = `translate(${Math.round(x)}px, ${Math.round(y)}px) translate(-50%, -50%)`;
      }
    };

    const rect = typeof item.getBoundingClientRect === 'function' ? item.getBoundingClientRect() : null;
    if (rect && (rect.width || rect.height)) {
      setGhostPosition(ghost, rect.left + rect.width / 2, rect.top + rect.height / 2);
    }

    const zoneAtPoint = (x, y) => {
      if (typeof x !== 'number' || typeof y !== 'number') return null;
      for (const entry of overlay.entries) {
        if (typeof entry.node.getBoundingClientRect !== 'function') continue;
        const r = entry.node.getBoundingClientRect();
        if (r && (r.width || r.height) && x >= r.left && x <= r.right && y >= r.top && y <= r.bottom) {
          return entry;
        }
      }
      return null;
    };

    const onMove = (event) => {
      const x = event.clientX ?? 0;
      const y = event.clientY ?? 0;
      setGhostPosition(ghost, x, y);
      // На тач-устройствах implicit pointer capture оставляет события на исходной карточке,
      // поэтому pointerenter/pointermove на .drag-zone могут не приходить — проверяем координаты.
      if (overlay.entries.some((e) => typeof e.node.getBoundingClientRect === 'function')) {
        setZone(zoneAtPoint(x, y));
      }
    };

    const cleanup = () => {
      if (cleanedUp) return;
      cleanedUp = true;
      document.removeEventListener?.('pointermove', onMove, true);
      document.removeEventListener?.('pointerup', onUp, true);
      document.removeEventListener?.('pointercancel', onCancel, true);
      document.removeEventListener?.('keydown', onKey, true);
      document.removeEventListener?.('touchmove', stopScroll);
      document.removeEventListener?.('selectstart', stopSelect, { capture: true });
      document.body?.classList?.remove('drag-active');
      if (item.style) item.style.touchAction = prevTouchAction || '';
      overlay.root.remove?.();
      item.classList.remove(draggingClass);
      // 0.7.11: снять подсветку квадрантов.
      document.querySelectorAll?.('.quad[data-drop-target]').forEach((q) => q.removeAttribute('data-drop-target'));
    };

    const done = (zone) => {
      cleanup();
      cleanupGesture();
      gestureActive = false;
      pendingSuppress = true;
      drag = null;
      onAction?.(task, zone ? zone.action : null);
    };

    const onUp = () => done(activeZone);
    const onKey = (event) => { if (event.key === 'Escape') done(null); };
    const onCancel = () => done(null);

    document.addEventListener?.('pointermove', onMove, true);
    document.addEventListener?.('pointerup', onUp, true);
    document.addEventListener?.('pointercancel', onCancel, true);
    document.addEventListener?.('keydown', onKey, true);

    return {
      cancel() { cleanup(); gestureActive = false; drag = null; },
    };
  };

  function buildOverlay(priorities) {
    const quadrants = matrixQuadrants(priorities);
    const root = el('div', {
      className: 'drag-overlay',
      attrs: { role: 'dialog', 'aria-modal': 'true', 'aria-label': 'Перемещение задачи' },
    });

    const grid = el('div', { className: 'drag-zones', attrs: { role: 'group', 'aria-label': 'Зоны приоритета' } });
    const entries = [];
    for (const quad of quadrants) {
      const zone = el('button', {
        className: 'drag-zone drag-zone-p' + quad.id,
        attrs: {
          type: 'button',
          'data-priority': String(quad.id),
          'aria-label': quad.title,
        },
      });
      zone.append(renderIcon(quad.icon));
      zone.append(el('span', { className: 'drag-zone-label', text: quad.title }));
      const entry = { node: zone, action: { type: 'priority', priority: Number(quad.id) } };
      entries.push(entry);
      grid.append(zone);
    }

    const deleteZone = el('button', {
      className: 'drag-zone drag-zone-delete',
      attrs: { type: 'button', 'data-delete': 'true', 'aria-label': 'Удалить задачу' },
    });
    deleteZone.append(renderIcon('trash'));
    deleteZone.append(el('span', { className: 'drag-zone-label', text: 'Удалить' }));
    entries.push({ node: deleteZone, action: { type: 'delete' } });

    const ghost = el('div', {
      className: 'drag-ghost',
      attrs: { 'aria-hidden': 'true' },
      text: task.title,
    });

    root.append(grid);
    root.append(deleteZone);
    root.append(ghost);

    return { root, ghost, entries };
  }

  item.addEventListener('pointerdown', onPointerDown);
  item.addEventListener('pointerup', onPointerUp);
  item.addEventListener('pointercancel', onPointerCancel);
  item.addEventListener?.('contextmenu', (event) => event.preventDefault());

  return {
    isDragging: () => drag !== null,
    wasDrag: () => pendingSuppress,
    consumeSuppress: () => {
      const value = pendingSuppress;
      pendingSuppress = false;
      return value;
    },
    cancel: () => cancelAll(),
  };
}
