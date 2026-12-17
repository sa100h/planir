//! Экран «Обратная связь» (0.5.0-2) — контроллер.
//!
//! Состояние формы живёт здесь; views.js — рендер, logic.js — решения.
//! Входы: «Обратная связь» в меню-шторке и кнопка в настройках (tma.js).

import { mount as mountInto } from '../../components/dom.js';
import {
  KINDS,
  SCREENS,
  ALLOWED_IMAGE_TYPES,
  MAX_SCREENSHOT_BYTES,
  TITLE_MAX,
  BODY_MAX,
  validateForm,
  buildContext,
  serializeContext,
  compressScreenshot,
  createActionBuffer,
  createApiErrorLog,
  detectPlatform,
} from './logic.js';
import { formView, confirmationView, BODY_PLACEHOLDERS } from './views.js';

export const FEEDBACK_SCREEN_ID = 'feedback';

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

function setText(node, text) {
  if (!node) {
    return;
  }
  node.textContent = text;
}

export function createFeedbackScreen({
  client,
  mountNode,
  onBack,
  onShowList,
  currentScreen,
  getCurrentScreen,
  currentRoute,
  getTheme,
  getViewport,
  getTgVersion,
  recentActions,
  recentApiErrors,
}) {
  if (!client || typeof client.postFeedback !== 'function') {
    throw new Error('createFeedbackScreen: нужен client с postFeedback (web/src/api.js)');
  }
  if (!mountNode) {
    throw new Error('createFeedbackScreen: mountNode обязателен');
  }

  function freshState() {
    return {
      kind: null,
      screen: (typeof getCurrentScreen === 'function' ? getCurrentScreen() : currentScreen) || 'backlog',
      title: '',
      body: '',
      importance: 'sometimes',
      screenshot: null, // {blob, url, name, size}
      bodyPlaceholderIndex: 0,
      screenPickerOpen: false,
      sending: false,
      sent: false,
      errors: {},
      status: null,
      screenshotError: null,
      shortId: null,
    };
  }

  let state = freshState();

  const actionLog = recentActions ?? createActionBuffer(5);
  const apiErrorLog = recentApiErrors ?? (client.recentErrors ? null : createApiErrorLog(3));

  // Буфер действий обновляется при структурных изменениях (тип/экран);
  // последние 5 — в контекст §4.
  function logAction(action) {
    try {
      actionLog.push(action);
    } catch {
      // буфер опционален — ошибка его не отменяет
    }
  }

  function submittable() {
    return !state.sending && !state.sent && validateForm(state).ok;
  }

  function apiErrors() {
    if (client && typeof client.recentErrors === 'function') {
      return client.recentErrors();
    }
    return apiErrorLog ? apiErrorLog.list() : [];
  }

  function buildFormContext() {
    const screenId = state.screen || (typeof getCurrentScreen === 'function' ? getCurrentScreen() : currentScreen) || 'feedback';
    const theme = safeCall(getTheme);
    const viewport = safeCall(getViewport) ?? (typeof window !== 'undefined'
      ? { w: window.innerWidth, h: window.innerHeight, dpr: window.devicePixelRatio || 1 }
      : { w: 0, h: 0, dpr: 1 });
    // currentRoute — функция-провайдер (tma.js) или строка; берём значение.
    const route = typeof currentRoute === 'function' ? currentRoute() : (currentRoute || screenId);
    const platform = detectPlatform();
    return buildContext({
      screen: screenId,
      route,
      platform,
      tgVersion: safeCall(getTgVersion),
      theme,
      viewport,
      recent: safeCall(() => actionLog.list()) ?? [],
      apiErrors: apiErrors(),
    });
  }

  function safeCall(fn, fallback = null) {
    try {
      const value = fn?.();
      return value === undefined || value === null ? fallback : value;
    } catch {
      return fallback;
    }
  }

  function syncSubmitUI() {
    const root = mountNode.querySelector ? mountNode.querySelector('.screen') : null;
    // Фолбэк без querySelector (тестовые ноды): обновим по событию — там
    // достаточно пересборки раскладки. Если root не найден (тесты), пропускаем.
    if (!root) {
      return;
    }
    const btn = findByRole(root, 'submit');
    const disabled = !submittable();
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
      titleHint.textContent = `${state.title.length}/${TITLE_MAX}`;
    }
    if (bodyHint) {
      bodyHint.textContent = `${state.body.length}/${BODY_MAX}`;
    }
  }

  function render() {
    state.submittable = submittable();
    const view = state.sent
      ? confirmationView(
        { shortId: state.shortId, listHint: null },
        { onBack: () => onBack?.(), onShowList: () => onShowList?.() },
      )
      : formView(state, {
        onBack: () => onBack?.(),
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
      });
    mountInto(mountNode, view);
  }

  async function handleScreenshotFile(file) {
    state.screenshotError = null;
    state.screenshot = null;
    if (!file) {
      return;
    }

    if (typeof file.type === 'string' && !ALLOWED_IMAGE_TYPES.includes(file.type)) {
      state.screenshotError = 'JPEG, PNG или WebP — другие форматы не поддерживаются.';
      render();
      return;
    }

    try {
      const compressed = await compressScreenshot(file);
      if (compressed.size > MAX_SCREENSHOT_BYTES) {
        state.screenshotError = 'Скриншот слишком большой (больше 5 МБ).';
        render();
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
      logAction('screenshot:attached');
    } catch (error) {
      state.screenshotError = error instanceof Error ? error.message : 'Не удалось сжать скриншот.';
    }
    render();
  }

  async function handleSubmit() {
    if (!submittable()) {
      syncSubmitUI();
      return;
    }

    state.sending = true;
    state.status = null;
    state.errors = {};
    render();

    const context = buildFormContext();
    const serialized = serializeContext(context);
    if (!serialized.ok) {
      state.sending = false;
      state.status = serialized.message;
      render();
      return;
    }

    const payload = {
      kind: state.kind,
      screen: state.screen,
      title: state.title.trim(),
      body: state.body.trim(),
      importance: state.importance,
      context: serialized.value,
    };
    if (state.screenshot) {
      payload.file = state.screenshot.blob;
    }

    try {
      const created = await client.postFeedback(payload);
      const id = created?.id ?? null;
      state.sending = false;
      state.sent = true;
      state.shortId = id ? String(id).slice(0, 8) : '—';
      logAction('feedback:sent');
      render();
    } catch (error) {
      state.sending = false;
      handleSubmitError(error);
      render();
    }
  }

  function handleSubmitError(error) {
    const status = error?.status ?? 0;
    const code = error?.code ?? '';
    if (status === 400 || status === 422) {
      // Поля с ошибкой пришли в error.fields — покажем на месте.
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

  function mount() {
    state = freshState();
    render();
  }

  return {
    mount,
    getState: () => ({ ...state }),
    rerender: render,
  };
}
