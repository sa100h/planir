//! Таблица переходов горизонтальных свайпов карточки задачи (0.3.0-10).
//!
//! Чистый модуль без DOM: решает, что сделать со сдвигом пальца, — не трогать
//! вертикальный скролл списка (доминирует ось X), порог 48 px.
//!
//! Свайп вправо ≥ порога → `done` (выполнить); влево ≥ порога → `menu` (меню действий);
//! иначе → `none` (тап/скролл — не запускать ничего).

/** Порог свайпа в пикселях — как в ТЗ карты. */
export const SWIPE_THRESHOLD = 48;

/**
 * Решённое действие по сдвигу (dx, dy) от старта касания.
 *
 * @param {number} dx горизонтальный сдвиг, px (вправо → положительный).
 * @param {number} dy вертикальный сдвиг, px (вниз → положительный).
 * @param {number} [threshold=SWIPE_THRESHOLD]
 * @returns {'done'|'menu'|'none'}
 */
export function swipeAction(dx, dy, threshold = SWIPE_THRESHOLD) {
  if (!Number.isFinite(dx) || !Number.isFinite(dy)) {
    return 'none';
  }
  const absX = Math.abs(dx);
  const absY = Math.abs(dy);
  if (absX < threshold) {
    return 'none';
  }
  if (absX <= absY) {
    return 'none';
  }
  return dx > 0 ? 'done' : 'menu';
}
