//! Pull-to-refresh с прогресс-баром (t_6e79df6b).
//!
//! Компонент добавляет свайп-обновление к скроллящемуся контейнеру.
//! Во время обновления показывается круглый прогресс-бар.
//! После завершения вызываются callbacks success/error/empty.

import { el } from './dom.js';
import { isSwipeDown, swipeProgress, REFRESH_THRESHOLD } from './swipe-refresh-detect.js';

/**
 * Создать pull-to-refresh компонент для контейнера.
 *
 * @param {object} options
 * @param {HTMLElement} options.container скроллящийся контейнер.
 * @param {() => Promise<void>} options.onRefresh функция обновления данных.
 * @param {() => void} [options.onSuccess] вызывается после успешного обновления.
 * @param {(error: Error) => void} [options.onError] вызывается при ошибке обновления.
 * @param {() => boolean} [options.isEmpty] определяет, пусто ли состояние.
 * @returns {{root: HTMLElement, start: () => void, stop: () => void}}
 */
export function createPullToRefresh({ container, onRefresh, onSuccess, onError, isEmpty }) {
  let isRefreshing = false;
  let startY = 0;
  let isDragging = false;
  let progressEl = null;
  let indicatorEl = null;

  // Индикатор прогресса (появляется только во время обновления).
  function createIndicator() {
    const wrapper = el('div', {
      className: 'ptr-indicator',
      attrs: { style: 'position: sticky; top: 0; height: 0; z-index: 10; pointer-events: none;' },
    });

    const circle = el('div', {
      className: 'ptr-circle',
      attrs: {
        style: `
          width: 40px;
          height: 40px;
          border: 3px solid var(--border);
          border-top-color: var(--accent);
          border-radius: 50%;
          margin: 0 auto;
          animation: ptr-spin 1s linear infinite;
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
      .ptr-dragging .ptr-progress {
        transition: none;
      }
      .ptr-refreshing .ptr-circle {
        display: block !important;
      }
      .ptr-refreshing .ptr-progress {
        display: none !important;
      }
    `;
    document.head.append(style);
  }

  // Показать прогресс во время перетаскивания.
  function showProgress(deltaY) {
    if (!progressEl) return;
    const progress = swipeProgress(deltaY);
    const percent = Math.min(progress * 100, 100);
    progressEl.style.width = `${percent}%`;
    indicatorEl.style.height = `${Math.min(progress * 60, 60)}px`;
  }

  // Скрыть прогресс.
  function hideProgress() {
    if (!progressEl || !indicatorEl) return;
    progressEl.style.width = '0%';
    indicatorEl.style.height = '0';
  }

  // Начать обновление.
  async function startRefresh() {
    if (isRefreshing) return;

    isRefreshing = true;
    ensureStyles();

    const indicator = createIndicator();
    progressEl = indicator.progress;
    indicatorEl = indicator.wrapper;

    // Вставляем индикатор в начало контейнера.
    container.insertBefore(indicator.wrapper, container.firstChild);
    container.classList.add('ptr-refreshing');

    try {
      await onRefresh();

      // Успех.
      indicator.wrapper.classList.add('ptr-success');
      setTimeout(() => {
        if (indicator.wrapper.parentNode) {
          container.removeChild(indicator.wrapper);
        }
        container.classList.remove('ptr-refreshing');
        isRefreshing = false;
        onSuccess?.();
      }, 300);
    } catch (error) {
      // Ошибка.
      indicator.wrapper.classList.add('ptr-error');
      setTimeout(() => {
        if (indicator.wrapper.parentNode) {
          container.removeChild(indicator.wrapper);
        }
        container.classList.remove('ptr-refreshing');
        isRefreshing = false;
        onError?.(error);
      }, 2000);
    }
  }

  // Обработчики касаний (pointer events для кроссплатформенности).
  function handlePointerDown(event) {
    if (isRefreshing) return;
    if (container.scrollTop > 0) return;

    isDragging = true;
    startY = event.clientY;
    container.classList.add('ptr-dragging');
  }

  function handlePointerMove(event) {
    if (!isDragging || isRefreshing) return;

    const deltaY = event.clientY - startY;
    if (deltaY <= 0) {
      isDragging = false;
      container.classList.remove('ptr-dragging');
      hideProgress();
      return;
    }

    event.preventDefault();
    showProgress(deltaY);

    // Проверка срабатывания порога.
    if (isSwipeDown(deltaY, container.scrollTop)) {
      startRefresh();
      isDragging = false;
    }
  }

  function handlePointerUp(event) {
    if (!isDragging || isRefreshing) return;

    const deltaY = event.clientY - startY;
    isDragging = false;
    container.classList.remove('ptr-dragging');

    if (isSwipeDown(deltaY, container.scrollTop)) {
      startRefresh();
    } else {
      hideProgress();
    }
  }

  // Привязка обработчиков.
  ensureStyles();
  container.addEventListener('pointerdown', handlePointerDown);
  container.addEventListener('pointermove', handlePointerMove, { passive: false });
  container.addEventListener('pointerup', handlePointerUp);
  container.addEventListener('pointercancel', handlePointerUp);

  return {
    root: container,
    start: startRefresh,
    stop: () => {
      isRefreshing = false;
      isDragging = false;
      container.classList.remove('ptr-dragging', 'ptr-refreshing');
      if (progressEl && progressEl.parentNode) {
        progressEl.parentNode.removeChild(progressEl);
      }
      hideProgress();
    },
  };
}