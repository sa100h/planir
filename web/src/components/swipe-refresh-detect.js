//! Обнаружение свайпа вниз для pull-to-refresh (t_6e79df6b, исправление t_17255aae).
//!
//! Чистый модуль без DOM: решает, начался ли свайп вниз на скроллящемся
//! контейнере. Используется компонентом pull-to-refresh.js.
//!
//! 0.7.16: «наверху» определяется по фактическому скроллу документа
//! (window.scrollY / document.scrollingElement.scrollTop), а не по
//! container.scrollTop — в приложении скроллится документ, а .shell-body
//! статичен, старая проверка давала ложное «наверху» при прокрученном списке.

/** Минимальная дистанция свайпа вниз для срабатывания refresh. */
export const REFRESH_THRESHOLD = 60;

/**
 * Фактическая позиция скролла документа/окна, px (0 — наверху).
 *
 * @param {object} [view] окно (window / globalThis): нужны scrollY (или
 *   visualViewport.pageOffset) и scrollingElement. Отсутствующие поля
 *   считаются нулём.
 * @returns {number} px от верха; нечисловые значения → 0.
 */
export function documentScrollTop(view) {
  if (!view || typeof view !== 'object') return 0;
  const vv = view.visualViewport;
  if (vv && Number.isFinite(vv.pageOffset)) return Math.max(0, vv.pageOffset);
  const se = view.document?.scrollingElement;
  if (se && Number.isFinite(se.scrollTop)) return Math.max(0, se.scrollTop);
  if (Number.isFinite(view.scrollY)) return Math.max(0, view.scrollY);
  return 0;
}

/**
 * Проверить, начался ли свайп вниз (пользователь тянет от самого верха).
 *
 * @param {number} deltaY вертикальное смещение, px (вниз → положительное).
 * @param {number} scrollTop фактический скролл на момент жеста, px
 *   (documentScrollTop(); ≤ 0 означает «наверху»).
 * @param {number} [threshold] порог срабатывания (по умолчанию REFRESH_THRESHOLD).
 * @returns {boolean} true, если свайп вниз на самом верху списка.
 */
export function isSwipeDown(deltaY, scrollTop, threshold = REFRESH_THRESHOLD) {
  if (!Number.isFinite(deltaY) || !Number.isFinite(scrollTop)) {
    return false;
  }
  if (scrollTop > 0) return false;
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