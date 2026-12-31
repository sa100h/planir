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
  //
  // 0.7.19 (t_f7fa2423): индикатор живёт на РОДИТЕЛЕ контейнера, вне
  // перезаписываемого subtree. container (body-узел .shell-body) каждый
  // render()/show() экрана очищается целиком (clear() + mount() /
  // replaceChildren), и индикатор внутри него сносился: во время
  // .ptr-refreshing в DOM не оставалось ни .ptr-indicator, ни .ptr-circle
  // (ревью t_45a8e0d6: 40/40 семплов без кружка). Свайп обрабатывается на
  // документе и не зависит от того, где физически стоит индикатор, а
  // .ptr-dragging/.ptr-refreshing остаются на container — селекторы CSS
  // (.ptr-dragging .ptr-indicator) по-прежнему матчатся.
  // anchor(): индикатор вставляется ПЕРЕД container ( visually — сверху
  // списка); если родителя нет (одиночный тестовый контейнер) — внутрь
  // container, старый путь.
  function anchor() {
    const parent = container.parentNode;
    return (parent && typeof parent.insertBefore === 'function') ? parent : container;
  }

  function ensureIndicator() {
    // Дедупликация: не более одного .ptr-indicator в DOM (критерий 0.7.19).
    // Чужие дубликаты убираем из container и из его родителя; свой узел не
    // трогаем.
    const scopes = [container, container.parentNode].filter((s) => s && typeof s.querySelectorAll === 'function');
    for (const scope of scopes) {
      for (const stale of scope.querySelectorAll('.ptr-indicator')) {
        if (stale !== indicatorEl && stale.parentNode) stale.parentNode.removeChild(stale);
      }
    }
    if (indicatorEl && indicatorEl.parentNode === anchor()) {
      return { wrapper: indicatorEl, circle: circleEl, progress: progressEl };
    }
    if (!indicatorEl) {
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
      indicatorEl = wrapper;
      circleEl = circle;
      progressEl = progress;
    }
    // Вставка без исключения: чужой DOM (stub-контейнеры) не должен ронять
    // создание индикатора.
    try {
      insertIndicator();
    } catch { /* индикатор уже существует; guardIndicator пере-вставит */ }
    return { wrapper: indicatorEl, circle: circleEl, progress: progressEl };
  }

  // Вставить индикатор: перед container на его родителе; если родителя нет
  // (одиночный тестовый контейнер) — первым ребёнком внутрь container, иначе
  // insertBefore(container, container) бросил бы HierarchyRequestError.
  function insertIndicator() {
    const host = anchor();
    if (host === container) {
      container.insertBefore(indicatorEl, container.firstChild);
    } else {
      host.insertBefore(indicatorEl, container);
    }
  }

  // Пере-вставка индикатора, если внешний код снёс его из DOM (защита от
  // повторного удара). Ничего не делает, если индикатор не создавался или
  // уже на месте.
  function guardIndicator() {
    if (!indicatorEl) return;
    if (indicatorEl.parentNode === anchor()) return;
    try {
      insertIndicator();
    } catch { /* контейнер недоступен — индикатор переживёт до следующего guard */ }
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
      /* 0.7.19 (t_f7fa2423): индикатор — СОСЕД container (вставляется перед
         ним на родителе), а не его потомок: container целиком перерисовывается
         (clear()+mount()) и сносил индикатор внутри себя. Классы состояния
         (.ptr-dragging/.ptr-refreshing) дублируются НА САМОМ индикаторе
         (см. syncStateClasses()), поэтому фазы задаём descendant-селекторами
         .ptr-dragging .ptr-circle / .ptr-refreshing .ptr-circle — они матчатся
         независимо от позиции индикатора. !important перебивает инлайновый
         transform фазы перетаскивания — во время свайпа кружок вращается
         непрерывно (опц. пункт карты 0.7.19). */
      .ptr-indicator.ptr-dragging,
      .ptr-indicator.ptr-refreshing {
        transition: none;
      }
      .ptr-indicator.ptr-dragging .ptr-progress,
      .ptr-indicator.ptr-refreshing .ptr-progress {
        transition: none;
      }
      .ptr-indicator.ptr-dragging .ptr-circle,
      .ptr-indicator.ptr-refreshing .ptr-circle {
        display: block !important;
        animation: ptr-spin 0.8s linear infinite !important;
      }
      .ptr-indicator.ptr-refreshing {
        height: 48px !important;
      }
      .ptr-indicator.ptr-refreshing .ptr-progress {
        display: none !important;
      }
    `;
    document.head.append(style);
  }

  // 0.7.19: фазы (.ptr-dragging/.ptr-refreshing) дублируются на самом
  // индикаторе — CSS-селекторы .ptr-refreshing .ptr-circle / .ptr-dragging
  // .ptr-circle матчатся независимо от позиции индикатора (индикатор — сосед
  // container, а не его потомок, поэтому descendant-селекторы от container
  // не срабатывают). Вызывается при каждом переключении фазы на container.
  function syncStateClasses() {
    if (!indicatorEl?.classList) return;
    const dragging = container.classList?.contains?.('ptr-dragging') === true;
    const refreshing = container.classList?.contains?.('ptr-refreshing') === true;
    if (typeof indicatorEl.classList.toggle === 'function') {
      indicatorEl.classList.toggle('ptr-dragging', dragging);
      indicatorEl.classList.toggle('ptr-refreshing', refreshing);
    } else {
      // Stub-DOM без toggle: fallback через add/remove.
      if (dragging) indicatorEl.classList.add('ptr-dragging'); else indicatorEl.classList.remove('ptr-dragging');
      if (refreshing) indicatorEl.classList.add('ptr-refreshing'); else indicatorEl.classList.remove('ptr-refreshing');
    }
  }

  // Показать кружок и прогресс во время перетаскивания.
  function showProgress(deltaY) {
    ensureStyles();
    const { wrapper, circle, progress } = ensureIndicator();
    // 0.7.19 (ревью t_667515db): индикатор мог быть только что создан в
    // ensureIndicator(); handleTouchStart вызывал syncStateClasses() раньше,
    // когда indicatorEl ещё null, поэтому фаза ptr-dragging на индикатор не
    // попадала и кружок при перетаскивании не вращался. Синхронизируем здесь.
    syncStateClasses();
    const p = swipeProgress(deltaY);
    const percent = Math.min(p * 100, 100);
    progress.style.width = `${percent}%`;
    wrapper.style.height = `${Math.round(Math.min(p * 52, 52))}px`;
    const scale = (0.65 + 0.35 * p).toFixed(2);
    circle.style.display = 'block';
    circle.style.opacity = `${Math.min(0.35 + 0.65 * p, 1).toFixed(2)}`;
    // 0.7.19: scale сохранён как тактильный отклик фазы перетаскивания;
    // непрерывное вращение даёт CSS-анимация (.ptr-dragging ~ .ptr-indicator
    // .ptr-circle, !important) — она перебивает инлайновый rotate(p*270deg),
    // поэтому rotate из инлайна убран (опц. пункт карты 0.7.19).
    circle.style.transform = `scale(${scale})`;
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
    // Индикатор — соседу container; перерендер экрана его не трогает, но
    // если внешний код сместил/снёс его — возвращаем на место (0.7.19).
    guardIndicator();
    // Фазы дублируются на индикаторе: CSS-селекторы .ptr-refreshing .ptr-circle
    // матчатся независимо от позиции индикатора (0.7.19).
    syncStateClasses();

    try {
      await onRefresh();

      // Успех.
      indicator.wrapper.classList.add('ptr-success');
      setTimeout(() => {
        guardIndicator();
        container.classList.remove('ptr-refreshing');
        hideProgress();
        isRefreshing = false;
        onSuccess?.();
      }, 300);
    } catch (error) {
      // Ошибка.
      indicator.wrapper.classList.add('ptr-error');
      setTimeout(() => {
        guardIndicator();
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
    syncStateClasses();
  }

  function handleTouchMove(event) {
    if (!isDragging || isRefreshing) return;
    const touch = event.touches?.[0] || event.changedTouches?.[0];
    if (!touch) return;

    const deltaY = touch.clientY - startY;
    if (deltaY <= 0) {
      isDragging = false;
      container.classList.remove('ptr-dragging');
      syncStateClasses();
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
    syncStateClasses();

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