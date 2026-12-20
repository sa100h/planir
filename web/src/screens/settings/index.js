//! Экран «Настройки» Mini App — P7-T4b.
//!
//! Экран владеет только своим состоянием: сдвиг напоминания, тумблер уведомлений,
//! ссылка на политику и удаление данных. В API ходит **именованными** методами
//! клиента — `getMe`, `updateMe`, `deleteMe` (их добавила карта P7-T4a), а не
//! низкоуровневым `request`: тогда пути и HTTP-методы остаются в одном месте,
//! `web/src/api.js`.
//!
//! 0.6.6-4: секции «Напоминания»/«Установка» и «Устройства» вынесены в
//! profile-section.js и devices-section.js — здесь только контроллер:
//! состояние, действия и render().
//!
//! Удаление — два действия. Первая кнопка только открывает подтверждение с прямым
//! текстом о необратимости (`components/confirm.js`), и лишь подтверждение
//! вызывает `deleteMe`. Одно нажатие не удаляет ничего; после успеха экран
//! переходит в состояние «данных нет».
//!
//! Ответ 422 показывается текстом, а введённые значения остаются на месте: человек
//! правит число, а не набирает всё заново.

import { el, mount } from '../../components/dom.js';
import { confirmAction } from '../../components/confirm.js';
import { emptyBlock, errorBlock, loadingBlock } from '../../components/states.js';
import { createDataLayer } from '../../offline/data.js';
import {
  OFFSET_MIN,
  OFFSET_MAX,
  isIOSUserAgent,
  shouldShowInstall,
  installActionLabel,
  installInstruction,
  parseReminderOffset,
  renderInstallSection,
  renderRemindersSection,
} from './profile-section.js';
import { renderDevicesSection, formatDeviceTime } from './devices-section.js';

export {
  OFFSET_MIN,
  OFFSET_MAX,
  isIOSUserAgent,
  shouldShowInstall,
  installActionLabel,
  installInstruction,
  parseReminderOffset,
  formatDeviceTime,
};

/** Ссылка на политику: публичный URL статики, а не текст внутри экрана. */
const PRIVACY_URL = './privacy.html';

/**
 * Создать экран настроек.
 *
 * @param {object} options
 * @param {{getMe: Function, updateMe: Function, deleteMe: Function}} options.client клиент API.
 * @param {HTMLElement} options.container узел, куда рисуется экран.
 * @param {() => void} [options.onFeedback] вызов для «Обратная связь» (0.5.0-2).
 * @param {boolean} [options.standalone] standalone (PWA) — показывать «Устройства».
 * @param {() => void|Promise<void>} [options.onLogout] вызывается после «Выйти»:
 *   очистить токен + кэш и перейти на экран входа.
 * @param {() => object|null} [options.getDeferredPrompt] отдать задержанное
 *   событие `beforeinstallprompt` (Chromium/Android) или null.
 * @returns {{mount: () => Promise<void>, reload: () => Promise<void>}}
 */
export function createSettingsScreen({
  client,
  container,
  onFeedback,
  data = null,
  standalone = false,
  onLogout = null,
  getDeferredPrompt = null,
}) {
  // Офлайн-слой данных (ТЗ §5.3): кэш профиля → сеть; при ошибке сети — кэш.
  const dataLayer = data ?? createDataLayer({ api: client });
  const state = {
    loading: false,
    error: null,
    offline: false,
    offset: String(OFFSET_MIN),
    notify: true,
    saving: false,
    deleting: false,
    deleted: false,
    notice: null,
    devicesLoading: false,
    devicesError: null,
    devices: [],
    devicesNotice: null,
    installOpen: false,
  };

  function message(error) {
    return error?.userMessage ?? error?.message ?? 'Неизвестная ошибка.';
  }

  function isIOS() {
    return isIOSUserAgent(typeof navigator === 'undefined' ? '' : navigator.userAgent);
  }

  async function load() {
    state.loading = true;
    state.error = null;
    render();
    const devicesPromise = loadDevices();
    try {
      const { profile, offline, error } = await dataLayer.loadProfile();
      state.offline = Boolean(offline);
      const me = profile;
      if (me) {
        state.offset = String(me?.reminderOffsetMin ?? OFFSET_MIN);
        state.notify = me?.notifyEnabled !== false;
        state.deleted = false;
      } else if (error) {
        state.error = error;
      }
    } catch (error) {
      state.error = error;
    } finally {
      state.loading = false;
      await devicesPromise.catch(() => {});
      render();
    }
  }

  async function save() {
    if (state.saving) {
      return;
    }
    const parsed = parseReminderOffset(state.offset);
    if (!parsed.ok) {
      // Значения на месте: правим то, что введено, ничего не сбрасывая.
      state.notice = { kind: 'error', text: parsed.message };
      render();
      return;
    }
    state.saving = true;
    state.notice = null;
    render();
    try {
      await client.updateMe({ reminderOffsetMin: parsed.value, notifyEnabled: state.notify });
      state.notice = { kind: 'ok', text: 'Настройки сохранены.' };
    } catch (error) {
      // 422 и прочие отказы показываем текстом; введённое не трогаем.
      state.notice = { kind: 'error', text: message(error) };
    } finally {
      state.saving = false;
      render();
    }
  }

  async function removeAll() {
    if (state.deleting) {
      return;
    }
    const confirmed = await confirmAction({
      title: 'Удалить все данные?',
      text: 'Профиль, задачи и подключённые календари будут стёрты. Это необратимо: восстановить их не получится.',
      confirmLabel: 'Удалить навсегда',
    });
    if (!confirmed) {
      return;
    }
    state.deleting = true;
    state.notice = null;
    render();
    try {
      await client.deleteMe();
      state.deleted = true;
    } catch (error) {
      state.notice = { kind: 'error', text: message(error) };
    } finally {
      state.deleting = false;
      render();
    }
  }

  async function loadDevices() {
    if (!standalone) {
      state.devices = [];
      return;
    }
    state.devicesLoading = true;
    state.devicesError = null;
    render();
    try {
      const data = await client.listDevices();
      state.devices = Array.isArray(data?.devices) ? data.devices : [];
    } catch (error) {
      state.devicesError = error;
      state.devices = [];
    } finally {
      state.devicesLoading = false;
    }
  }

  async function logoutCurrent() {
    if (state.devicesNotice?.kind === 'info') return;
    const confirmed = await confirmAction({
      title: 'Выйти из приложения?',
      text: 'Токен устройства будет отозван: придётся войти снова.',
      confirmLabel: 'Выйти',
    });
    if (!confirmed) return;
    state.devicesNotice = { kind: 'info', text: 'Выходим…' };
    render();
    try {
      await client.logoutPwa();
    } catch {
      // Даже при сбое сервера токен убираем локально — иначе пользователь
      // застрянет на экране входа.
    }
    try {
      await onLogout?.();
    } catch {
      // Очистка/перезагрузка — best effort.
    }
  }

  async function revokeDevice(id) {
    const confirmed = await confirmAction({
      title: 'Отозвать устройство?',
      text: 'Устройство потеряет доступ к данным. Оно вернётся после нового входа.',
      confirmLabel: 'Отозвать',
    });
    if (!confirmed) return;
    try {
      await client.deleteDevice(id);
      state.devicesNotice = { kind: 'ok', text: 'Устройство отозвано.' };
    } catch (error) {
      state.devicesNotice = { kind: 'error', text: message(error) };
    }
    await loadDevices();
    render();
  }

  async function handleInstall() {
    const ios = isIOS();
    const deferred = getDeferredPrompt?.() ?? null;
    if (deferred && typeof deferred.prompt === 'function') {
      // Chromium/Android: нативный диалог установки.
      try {
        deferred.prompt();
        await deferred.userChoice?.catch?.(() => {});
      } catch {
        // best effort — ниже покажем инструкцию
      }
    } else if (typeof navigator !== 'undefined' && typeof navigator.share === 'function') {
      // iOS / Safari: share sheet best effort, затем инструкция (не блокируем).
      try {
        await navigator.share({
          title: 'Планир',
          text: 'Установите «Планир» на экран «Домой»',
          url: typeof window !== 'undefined' ? window.location.href : undefined,
        });
      } catch {
        // best effort — показываем инструкцию независимо
      }
    }
    state.installOpen = true;
    render();
  }

  function noticeBlock() {
    if (!state.notice) {
      return null;
    }
    const failed = state.notice.kind === 'error';
    return el('p', {
      className: failed ? 'state state-error' : 'state state-loading',
      text: state.notice.text,
      attrs: { role: failed ? 'alert' : 'status' },
    });
  }

  function feedbackSection() {
    return el('section', {
      className: 'section',
      children: [
        el('h3', { text: 'Обратная связь' }),
        el('p', {
          className: 'state-hint',
          text: 'Сообщить о проблеме или предложить идею — это займёт минуту.',
        }),
        el('button', {
          className: 'button',
          text: 'Написать мне',
          attrs: { type: 'button', 'data-role': 'feedback' },
          on: { click: () => onFeedback?.() },
        }),
      ],
    });
  }

  function privacySection() {
    return el('section', {
      className: 'section',
      children: [
        el('h3', { text: 'Политика' }),
        el('a', {
          text: 'Политика конфиденциальности',
          attrs: { href: PRIVACY_URL, rel: 'noopener noreferrer', target: '_blank' },
        }),
      ],
    });
  }

  function dangerSection() {
    return el('section', {
      className: 'section',
      children: [
        el('h3', { text: 'Удаление данных' }),
        el('p', {
          className: 'state-hint',
          text: 'Удаляются профиль, задачи и подключённые календари. Действие необратимо.',
        }),
        el('button', {
          className: 'button button-danger',
          text: state.deleting ? 'Удаляем…' : 'Удалить все данные',
          attrs: { type: 'button', 'data-role': 'delete' },
          on: { click: () => removeAll() },
        }),
      ],
    });
  }

  function render() {
    if (state.loading) {
      mount(container, loadingBlock('Загружаем настройки…'));
      return;
    }
    if (state.error) {
      mount(
        container,
        errorBlock(state.error, { onRetry: () => load(), title: 'Не удалось показать настройки' }),
      );
      return;
    }
    if (state.deleted) {
      mount(
        container,
        emptyBlock({
          title: 'Данных нет',
          hint: 'Профиль и задачи удалены. Заведение новых начнёт всё заново.',
        }),
      );
      return;
    }
    mount(
      container,
      el('div', {
        className: 'screen screen-settings',
        children: [
          el('h2', { text: 'Настройки' }),
          state.offline
            ? el('p', { className: 'state-hint offline-hint', text: 'Офлайн — показан кэш настроек' })
            : null,
          renderRemindersSection({
            state,
            onOffsetChange: (value) => { state.offset = value; },
            onNotifyChange: (checked) => { state.notify = checked; },
            onSave: () => save(),
          }),
          noticeBlock(),
          renderInstallSection({
            state,
            standalone,
            isIOS: isIOS(),
            onInstall: () => handleInstall(),
          }),
          renderDevicesSection({
            state,
            standalone,
            message,
            onLogout: () => logoutCurrent(),
            onRevoke: (id) => revokeDevice(id),
          }),
          feedbackSection(),
          privacySection(),
          dangerSection(),
        ],
      }),
    );
  }

  return {
    mount: () => load(),
    reload: () => load(),
  };
}
