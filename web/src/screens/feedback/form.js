// web/src/screens/feedback/form.js — форма «Обратная связь» (0.6.6-4).
//
// Вынесено из index.js (0.6.6-4): рендер формы, валидация и прикрепление скриншота.
// index.js остаётся контроллером: состояние, действия, отправка.
//
// Все эффекты — через инъекцию handlers (состояние живёт в index.js), чтобы
// тесты гоняли на моках и чтобы поведение формы не менялось.

import { formView, confirmationView } from './views.js';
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
