// web/src/screens/feedback/form.js — форма «Обратная связь» (0.6.6-4).
//
// Вынесено из index.js (0.6.6-4): рендер формы, валидация и прикрепление скриншота.
// index.js остаётся контроллером: состояние, действия, отправка.
//
// Все эффекты — через инъекцию handlers (состояние живёт в index.js), чтобы
// тесты гоняли на моках и чтобы поведение формы не менялось.

import { formView, confirmationView, BODY_PLACEHOLDERS } from './views.js';
import { mount as mountInto } from '../../components/dom.js';
import {
  validateForm,
  ALLOWED_IMAGE_TYPES,
  MAX_SCREENSHOT_BYTES,
  compressScreenshot,
} from './logic.js';

function findByRole(node, role) {
  if (!node) {
    return null;
  }
  if (node.attributes?.get?.('data-role') === role) {
    return node;
  }
  for (const child of node.childNodes ?? []) {
    const found = findByRole(child, role);
    if (found) {
      return found;
    }
  }
  return null;
}

/** Валидация формы — вынесена из контроллера (задача P-05). */
export function isSubmittable(state) {
  return !state.sending && !state.sent && validateForm(state).ok;
}

/** Прикрепление скриншота: проверка типа/размера, сжатие, создание blob. */
export async function attachScreenshot(file, state) {
  if (typeof file.type === 'string' && !ALLOWED_IMAGE_TYPES.includes(file.type)) {
    state.screenshotError = 'JPEG, PNG или WebP — другие форматы не поддерживаются.';
    return;
  }

  try {
    const compressed = await compressScreenshot(file);
    if (compressed.size > MAX_SCREENSHOT_BYTES) {
      state.screenshotError = 'Скриншот слишком большой (больше 5 МБ).';
      return;
    }
    const url = typeof URL.createObjectURL === 'function' ? URL.createObjectURL(compressed) : null;
    state.screenshot = {
      blob: compressed,
      url,
      name: file.name || 'screenshot.jpg',
      size: compressed.size,
    };
    state.errors = {};
  } catch (error) {
    state.screenshotError = error instanceof Error ? error.message : 'Не удалось сжать скриншот.';
  }
}

/** Обновить состояние кнопки «Отправить» и подсказок длины — без полной перерисовки. */
export function syncSubmitButton({ mountNode, state }) {
  const root = mountNode.querySelector ? mountNode.querySelector('.screen') : null;
  // Фолбэк без querySelector (тестовые ноды): обновим по событию — там
  // достаточно пересборки раскладки. Если root не найден (тесты), пропускаем.
  if (!root) {
    return;
  }
  const btn = findByRole(root, 'submit');
  const disabled = !isSubmittable(state);
  if (btn) {
    const classValue = String(btn.className || '');
    btn.className = disabled
      ? (classValue.includes('is-disabled') ? classValue : `${classValue} is-disabled`)
      : classValue.replace(/\s*is-disabled\s*/g, ' ').trim();
    if (typeof btn.setAttribute === 'function') {
      btn.setAttribute('aria-disabled', disabled ? 'true' : 'false');
    }
  }
  const titleHint = findByRole(root, 'title-hint');
  const bodyHint = findByRole(root, 'body-hint');
  if (titleHint) {
    titleHint.textContent = `${state.title.length}/${120}`;
  }
  if (bodyHint) {
    bodyHint.textContent = `${state.body.length}/${2000}`;
  }
}

/**
 * Построить и смонтировать форму либо подтверждение отправки.
 *
 * handlers: {
 *   isSubmittable: () => boolean,
 *   onBack, onShowList, onKind, onScreenToggle, onScreen, onTitle, onBody,
 *   onBodyFocus, onBodyBlur, onImportance, onScreenshotPick, onScreenshotRemove, onSubmit
 * }
 */
export function renderFeedbackForm({ mountNode, state, handlers }) {
  state.submittable = handlers.isSubmittable();
  const view = state.sent
    ? confirmationView(
        { shortId: state.shortId, listHint: null },
        { onBack: () => handlers.onBack?.(), onShowList: () => handlers.onShowList?.() },
      )
    : formView(state, {
        onBack: () => handlers.onBack?.(),
        onKind: (id) => handlers.onKind(id),
        onScreenToggle: () => handlers.onScreenToggle(),
        onScreen: (id) => handlers.onScreen(id),
        onTitle: (value) => handlers.onTitle(value),
        onBody: (value, el) => handlers.onBody(value, el),
        onBodyFocus: (el) => handlers.onBodyFocus(el),
        onBodyBlur: (el) => handlers.onBodyBlur(el),
        onImportance: (id) => handlers.onImportance(id),
        onScreenshotPick: (file) => handlers.onScreenshotPick(file),
        onScreenshotRemove: () => handlers.onScreenshotRemove(),
        onSubmit: () => handlers.onSubmit(),
      });
  mountInto(mountNode, view);
}

/** Обёртка над колбэком: не бросаем, возвращаем fallback. */
export function safeCall(fn, fallback = null) {
  try {
    const value = fn?.();
    return value === undefined || value === null ? fallback : value;
  } catch {
    return fallback;
  }
}

/**
 * Применить ошибку отправки к состоянию формы (поля 400/422 на месте, прочие —
 * статус-текст). Только состояние и ошибка — ничего не рендерит.
 */
export function applySubmitError(state, error) {
  const status = error?.status ?? 0;
  if (status === 400 || status === 422) {
    const fields = error?.fields;
    if (fields && typeof fields === 'object') {
      state.errors = { ...state.errors };
      for (const [key, message] of Object.entries(fields)) {
        if (state.kind !== undefined && key === 'kind') {
          state.errors.kind = message;
        } else if (key === 'title') {
          state.errors.title = message;
        } else if (key === 'body') {
          state.errors.body = message;
        } else if (key === 'screen') {
          state.errors.screen = message;
        }
      }
    }
    state.status = error?.message || 'Проверьте заполнение.';
  } else if (status === 403) {
    state.status = 'Нужно согласие на обработку данных. Проверьте настройки.';
  } else if (status === 413) {
    state.status = 'Скриншот слишком большой. Приложите изображение меньше 5 МБ.';
  } else if (status === 429) {
    state.status = 'Слишком много заявок за сегодня, попробуйте завтра.';
  } else if (status === 0) {
    state.status = 'Нет связи, попробуйте ещё раз.';
  } else {
    state.status = error?.message || 'Не удалось отправить заявку. Попробуйте ещё раз.';
  }
}

/**
 * Построить набор handlers формы — вынесено из контроллера (задача P-05).
 *
 * handlers: {
 *   state, render, syncSubmitUI, logAction, handleScreenshotFile, handleSubmit,
 *   onBack, onShowList
 * }
 */
export function buildFormHandlers({ state, render, syncSubmitUI, logAction, handleScreenshotFile, handleSubmit, onBack, onShowList }) {
  return {
    isSubmittable: () => isSubmittable(state),
    onBack: () => onBack?.(),
    onShowList: () => onShowList?.(),
    onKind: (id) => {
      state.kind = id;
      state.errors = {};
      logAction(`kind:${id}`);
      render();
    },
    onScreenToggle: () => {
      state.screenPickerOpen = !state.screenPickerOpen;
      render();
    },
    onScreen: (id) => {
      state.screen = id;
      state.screenPickerOpen = false;
      state.errors = {};
      logAction(`screen:${id}`);
      render();
    },
    onTitle: (value) => {
      state.title = value;
      logAction('field:title');
      syncSubmitUI();
    },
    onBody: (value, el) => {
      state.body = value;
      logAction('field:body');
      if (el) {
        el.classList?.add('is-focused');
      }
      syncSubmitUI();
    },
    onBodyFocus: (el) => {
      state.bodyPlaceholderIndex = 1;
      if (el?.setAttribute) {
        el.setAttribute('placeholder', BODY_PLACEHOLDERS[1]);
      }
    },
    onBodyBlur: (el) => {
      state.bodyPlaceholderIndex = 0;
      if (el?.setAttribute) {
        el.setAttribute('placeholder', BODY_PLACEHOLDERS[0]);
      }
    },
    onImportance: (id) => {
      state.importance = id;
      logAction(`importance:${id}`);
      render();
    },
    onScreenshotPick: (file) => handleScreenshotFile(file),
    onScreenshotRemove: () => {
      if (state.screenshot?.url && typeof URL.revokeObjectURL === 'function') {
        try {
          URL.revokeObjectURL(state.screenshot.url);
        } catch {
          // revoke — best-effort
        }
      }
      state.screenshot = null;
      state.screenshotError = null;
      logAction('screenshot:removed');
      render();
    },
    onSubmit: () => handleSubmit(),
  };
}
