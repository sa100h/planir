//! Обнаружение свайпа вниз для pull-to-refresh (t_6e79df6b).
//!
//! Чистый модуль без DOM: решает, начался ли свайп вниз на скроллящемся
//! контейнере. Используется компонентом pull-to-refresh.js.

/** Минимальная дистанция свайпа вниз для срабатывания refresh. */
export const REFRESH_THRESHOLD = 60;

/**
 * Проверить, started ли свайп вниз (пользователь скроллит от самого верха).
 *
 * @param {number} deltaY вертикальное смещение, px (вниз → положительное).
 * @param {number} containerScrollTop текущая позиция скролла контейнера.
 * @param {number} threshold порог срабатывания (по умолчанию REFRESH_THRESHOLD).
 * @returns {boolean} true, если свайп вниз на самом верху списка.
 */
export function isSwipeDown(deltaY, containerScrollTop, threshold = REFRESH_THRESHOLD) {
  if (!Number.isFinite(deltaY) || !Number.isFinite(containerScrollTop)) {
    return false;
  }
  if (containerScrollTop > 0) return false;
  return deltaY >= threshold;
}

/**
 * Вычислить прогресс свайпа (0..1) для анимации pull-to-refresh.
 *
 * @param {number} deltaY вертикальное смещение, px (вниз → положительное).
 * @param {number} threshold порог срабатывания.
 * @returns {number} прогресс 0..1.
 */
export function swipeProgress(deltaY, threshold = REFRESH_THRESHOLD) {
  if (!Number.isFinite(deltaY) || deltaY <= 0) return 0;
  return Math.min(deltaY / threshold, 1);
}