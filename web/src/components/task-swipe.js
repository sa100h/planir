//! Таблица переходов горизонтальных свайпов карточки задачи (0.3.0-10, обновлено
//! под порог 1/3 ширины карточки).
//!
//! Чистый модуль без DOM: решает, что сделать со сдвигом пальца, — не трогать
//! вертикальный скролл списка (доминирует ось X), порог по доле ширины карточки.
//!
//! Свайп вправо ≥ порога → `done` (выполнить); влево ≥ порога → `menu` (меню действий);
//! иначе → `none` (тап/скролл — не запускать ничего).

/** Минимальный порог свайпа в пикселях (задел на узкие карточки). */
export const SWIPE_THRESHOLD = 48;

/** Доля ширины карточки, достигнув которой жест считается свайпом (треть). */
export const SWIPE_COMMIT_RATIO = 0.33;

/**
 * Порог фиксации свайпа: треть ширины карточки (≥ 33%), но не
 * меньше SWIPE_THRESHOLD. Без известной ширины — SWIPE_THRESHOLD.
 *
 * @param {number} cardWidth ширина карточки в пикселях.
 * @returns {number} порог в пикселях (целое число).
 */
export function swipeCommitThreshold(cardWidth) {
  const w = Number(cardWidth);
  if (!Number.isFinite(w) || w <= 0) return SWIPE_THRESHOLD;
  return Math.max(SWIPE_THRESHOLD, Math.ceil(w * SWIPE_COMMIT_RATIO));
}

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

/**
 * Доступное состояние свайпа для UI: направление, прогресс смещения
 * (0..1 относительно порога) и достигнут ли порог.
 *
 * @param {number} dx горизонтальный сдвиг, px (вправо → положительный).
 * @param {number} [cardWidth=0] ширина карточки в пикселях.
 * @returns {{ direction: 'left'|'right'|null, progress: number, thresholdMet: boolean, threshold: number }}
 */
export function swipeState(dx, cardWidth = 0) {
  const absX = Math.abs(Number(dx) || 0);
  const threshold = swipeCommitThreshold(cardWidth);
  const direction = absX > 0 ? (dx > 0 ? 'right' : 'left') : null;
  const progress = threshold > 0 ? Math.min(absX / threshold, 1) : 0;
  return {
    direction,
    progress,
    thresholdMet: absX >= threshold,
    threshold,
  };
}
