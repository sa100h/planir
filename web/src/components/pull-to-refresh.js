//! Pull-to-refresh с прогресс-баром (t_6e79df6b).
//!
//! Компонент добавляет свайп-обновление к скроллящемуся контейнеру.
//! Во время обновления показывается круглый прогресс-бар.
//! После завершения вызываются callbacks success/error/empty.

import { el } from './dom.js';
import { isSwipeDown, swipeProgress, documentScrollTop, REFRESH_THRESHOLD } from './swipe-refresh-detect.js';

/**
 * Создать pull-to-refresh компонент для контейнера.
 *
 * @param {object} options
 * @param {HTMLElement} options.container скроллящийся контейнер.
 * @param {() => Promise<void>} options.onRefresh функция обновления данных.
 * @param {() => void} [options.onSuccess] вызывается после успешного обновления.
 * @param {(error: Error) => void} [options.onError] вызывается при ошибке обновления.
 * @param {() => boolean} [options.isEmpty] определяет, пусто ли состояние.
 * @param {object} [options.window] окно для чтения фактического скролла документа
 *   (window / globalThis; test seam). «Наверху» = documentScrollTop(view) ≤ 0.
 * @returns {{root: HTMLElement, start: () => void, stop: () => void}}
 */
export function createPullToRefresh({ container, onRefresh, onSuccess, onError, isEmpty, window: view = globalThis }) {
  let isRefreshing = false;
  let startY = 0;
  let isDragging = false;
  let progressEl = null;
  let circleEl = null;
  let indicatorEl = null;

  // Индикатор прогресса (появляется при свайпе вниз и во время обновления).
  function ensureIndicator() {
    if (indicatorEl && indicatorEl.parentNode === container) {
      return { wrapper: indicatorEl, circle: circleEl, progress: progressEl };
    }
    const wrapper = el('div', {
      className: 'ptr-indicator',
      attrs: { style: 'position: sticky; top: 0; height: 0; z-index: 10; pointer-events: none; display: flex; flex-direction: column; align-items: center; justify-content: center;' },
    });

    const circle = el('div', {
      className: 'ptr-circle',
      attrs: {
        style: `
          width: 32px;
          height: 32px;
          border: 3px solid var(--border);
          border-top-color: var(--accent);
          border-radius: 50%;
          margin: 0 auto;
          box-sizing: border-box;
          display: none;
        `,
      },
    });

    const progress = el('div', {
      className: 'ptr-progress',
      attrs: {
        style: `
          width: 0%;
          height: 3px;
          background: var(--accent);
          transition: width 0.1s ease;
          position: absolute;
          top: 0;
          left: 0;
        `,
      },
    });

    wrapper.append(circle, progress);
    container.insertBefore(wrapper, container.firstChild);
    indicatorEl = wrapper;
    circleEl = circle;
    progressEl = progress;
    return { wrapper, circle, progress };
  }

  // Стили для анимации (добавляются один раз).
  function ensureStyles() {
    // Stub-DOM в испытаниях не предоставляет полноценный document — пропускаем.
    if (typeof document === 'undefined' || typeof document.getElementById !== 'function' || typeof document.head?.append !== 'function') return;
    if (document.getElementById('ptr-styles')) return;

    const style = document.createElement('style');
    style.id = 'ptr-styles';
    style.textContent = `
      @keyframes ptr-spin {
        from { transform: rotate(0deg); }
        to { transform: rotate(360deg); }
      }
      .ptr-indicator {
        overflow: hidden;
        transition: height 0.2s ease;
      }
      .ptr-dragging .ptr-indicator {
        transition: none;
      }
      .ptr-dragging .ptr-progress {
        transition: none;
      }
      .ptr-dragging .ptr-circle {
        display: block !important;
      }
      .ptr-refreshing .ptr-indicator {
        height: 48px !important;
      }
      .ptr-refreshing .ptr-circle {
        display: block !important;
        animation: ptr-spin 0.8s linear infinite;
      }
      .ptr-refreshing .ptr-progress {
        display: none !important;
      }
    `;
    document.head.append(style);
  }

  // Показать кружок и прогресс во время перетаскивания.
  function showProgress(deltaY) {
    ensureStyles();
    const { wrapper, circle, progress } = ensureIndicator();
    const p = swipeProgress(deltaY);
    const percent = Math.min(p * 100, 100);
    progress.style.width = `${percent}%`;
    wrapper.style.height = `${Math.round(Math.min(p * 52, 52))}px`;
    const scale = (0.65 + 0.35 * p).toFixed(2);
    circle.style.display = 'block';
    circle.style.opacity = `${Math.min(0.35 + 0.65 * p, 1).toFixed(2)}`;
    circle.style.transform = `scale(${scale}) rotate(${Math.round(p * 270)}deg)`;
  }

  // Скрыть индикатор.
  function hideProgress() {
    if (!indicatorEl) return;
    if (progressEl) progressEl.style.width = '0%';
    indicatorEl.style.height = '0';
    if (circleEl) {
      circleEl.style.display = 'none';
      circleEl.style.transform = '';
      circleEl.style.opacity = '';
    }
    if (indicatorEl.parentNode) {
      indicatorEl.parentNode.removeChild(indicatorEl);
    }
    indicatorEl = null;
    circleEl = null;
    progressEl = null;
  }

  // Начать обновление.
  async function startRefresh() {
    if (isRefreshing) return;

    isRefreshing = true;
    ensureStyles();

    const indicator = ensureIndicator();
    indicator.circle.style.transform = '';
    indicator.circle.style.opacity = '1';
    indicator.circle.style.display = 'block';
    indicator.wrapper.style.height = '48px';

    container.classList.remove('ptr-dragging');
    container.classList.add('ptr-refreshing');

    try {
      await onRefresh();

      // Успех.
      indicator.wrapper.classList.add('ptr-success');
      setTimeout(() => {
        container.classList.remove('ptr-refreshing');
        hideProgress();
        isRefreshing = false;
        onSuccess?.();
      }, 300);
    } catch (error) {
      // Ошибка.
      indicator.wrapper.classList.add('ptr-error');
      setTimeout(() => {
        container.classList.remove('ptr-refreshing');
        hideProgress();
        isRefreshing = false;
        onError?.(error);
      }, 2000);
    }
  }

  // Обработчики касаний (touch-события с passive:false, 0.7.16 / t_17255aae):
  // pointer-путь в Chromium (hasTouch: true) получает pointercancel —
  // вертикальный жест забирает браузер (touch-action: pan-y), а
  // preventDefault в pointermove уже не помогает. Touchmove с preventDefault
  // отменяет нативный скролл, пока жест идёт на самом верху документа.
  function handleTouchStart(event) {
    if (isRefreshing) return;
    // «Наверху» — фактический скролл документа, а не container.scrollTop:
    // в приложении скроллится документ (.shell-body статичен).
    if (documentScrollTop(view) > 0) return;
    const touch = event.touches?.[0] || event.changedTouches?.[0];
    if (!touch) return;
    isDragging = true;
    startY = touch.clientY;
    container.classList.add('ptr-dragging');
  }

  function handleTouchMove(event) {
    if (!isDragging || isRefreshing) return;
    const touch = event.touches?.[0] || event.changedTouches?.[0];
    if (!touch) return;

    const deltaY = touch.clientY - startY;
    if (deltaY <= 0) {
      isDragging = false;
      container.classList.remove('ptr-dragging');
      hideProgress();
      return;
    }

    // Пока наверху и тянем вниз — перехватываем жест: браузер не скроллит
    // документ и не выдаёт pointercancel.
    event.preventDefault();
    showProgress(deltaY);

    // Проверка срабатывания порога.
    if (isSwipeDown(deltaY, documentScrollTop(view))) {
      startRefresh();
      isDragging = false;
    }
  }

  function handleTouchEnd(event) {
    if (!isDragging || isRefreshing) return;

    const touch = event.changedTouches?.[0] || event.touches?.[0];
    if (!touch) return;
    const deltaY = touch.clientY - startY;
    isDragging = false;
    container.classList.remove('ptr-dragging');

    if (isSwipeDown(deltaY, documentScrollTop(view))) {
      startRefresh();
    } else {
      hideProgress();
    }
  }

  // Привязка обработчиков.
  ensureStyles();
  container.addEventListener('touchstart', handleTouchStart, { passive: true });
  container.addEventListener('touchmove', handleTouchMove, { passive: false });
  container.addEventListener('touchend', handleTouchEnd, { passive: true });
  container.addEventListener('touchcancel', handleTouchEnd, { passive: true });

  return {
    root: container,
    start: startRefresh,
    stop: () => {
      isRefreshing = false;
      isDragging = false;
      container.classList.remove('ptr-dragging', 'ptr-refreshing');
      container.removeEventListener('touchstart', handleTouchStart);
      container.removeEventListener('touchmove', handleTouchMove);
      container.removeEventListener('touchend', handleTouchEnd);
      container.removeEventListener('touchcancel', handleTouchEnd);
      if (progressEl && progressEl.parentNode) {
        progressEl.parentNode.removeChild(progressEl);
      }
      hideProgress();
    },
  };
}