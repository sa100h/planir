//! Экран «Обратная связь» (0.5.0-2) — контроллер.
//!
//! Состояние формы живёт здесь; views.js — рендер, logic.js — решения.
//! Входы: «Обратная связь» в меню-шторке и кнопка в настройках (tma.js).
//!
//! 0.6.6-4: рендер формы, валидация и прикрепление скриншота вынесены в
//! feedback/form.js — здесь только контроллер: состояние, действия, отправка.

import {
  buildContext,
  serializeContext,
  createActionBuffer,
  createApiErrorLog,
  detectPlatform,
} from './logic.js';
import {
  isSubmittable,
  attachScreenshot,
  syncSubmitButton,
  renderFeedbackForm,
  safeCall,
  applySubmitError,
  buildFormHandlers,
} from './form.js';

export const FEEDBACK_SCREEN_ID = 'feedback';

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
  getPlatform,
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
    return isSubmittable(state);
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
    const platform = safeCall(getPlatform) || detectPlatform();
    return buildContext({
      screen: screenId,
      route: currentRoute || screenId,
      platform,
      tgVersion: safeCall(getTgVersion),
      theme,
      viewport,
      recent: safeCall(() => actionLog.list()) ?? [],
      apiErrors: apiErrors(),
    });
  }

  function syncSubmitUI() {
    syncSubmitButton({ mountNode, state });
  }

  function render() {
    renderFeedbackForm({
      mountNode,
      state,
      handlers: buildFormHandlers({
        state,
        render,
        syncSubmitUI,
        logAction,
        handleScreenshotFile,
        handleSubmit,
        onBack,
        onShowList,
      }),
    });
  }

  async function handleScreenshotFile(file) {
    state.screenshotError = null;
    state.screenshot = null;
    if (!file) {
      return;
    }

    await attachScreenshot(file, state);
    if (state.screenshot) {
      logAction('screenshot:attached');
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
      const id = created?.id ?? created?.data?.id ?? null;
      state.sending = false;
      state.sent = true;
      state.shortId = id ? String(id).slice(0, 8) : '—';
      logAction('feedback:sent');
      render();
    } catch (error) {
      state.sending = false;
      applySubmitError(state, error);
      render();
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
