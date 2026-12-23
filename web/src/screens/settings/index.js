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
  renderNotice,
  renderFeedbackSection,
  renderPrivacySection,
  renderDangerSection,
  installPrompt,
  errorText,
  saveReminders,
} from './profile-section.js';
import {
  renderDevicesSection,
  formatDeviceTime,
  loadDevicesList,
} from './devices-section.js';
import { renderPrioritiesSection } from './priorities-section.js';
import {
  saveUserPriorities,
  resetUserPriorities,
  resolvePriorities,
  STORAGE_KEY,
} from '../../lib/user-priorities.js';

export {
  STORAGE_KEY,
  OFFSET_MIN,
  OFFSET_MAX,
  isIOSUserAgent,
  shouldShowInstall,
  installActionLabel,
  installInstruction,
  parseReminderOffset,
  formatDeviceTime,
};

/** Текст ошибки для секций: userMessage если есть, иначе message, иначе заглушка. */
function message(error) {
  return error?.userMessage ?? error?.message ?? 'Неизвестная ошибка.';
}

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
    priorities: resolvePriorities(null),
    prioritiesDirty: false,
    prioritiesErrors: {},
    prioritiesSaving: false,
    prioritiesNotice: null,
  };

  function isIOS() {
    return isIOSUserAgent(typeof navigator === 'undefined' ? '' : navigator.userAgent);
  }

  async function loadBackendPriorities() {
    try {
      const result = await dataLayer.loadPriorities();
      const list = Array.isArray(result?.priorities) ? result.priorities : [];
      return list.length > 0 ? list : null;
    } catch {
      return null;
    }
  }

  async function load() {
    state.loading = true;
    state.error = null;
    render();
    const devicesPromise = loadDevices();
    const prioritiesPromise = loadBackendPriorities();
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
      const backendPriorities = await prioritiesPromise.catch(() => null);
      // Не затираем незавершённый ввод пользователя при фоновой перезагрузке.
      if (!state.prioritiesDirty) {
        state.priorities = resolvePriorities(backendPriorities);
      }
      render();
    }
  }

  function save() {
    return saveReminders({ state, client, render });
  }

  function priorityFieldChange(position, field, value) {
    // Не перерисовываем экран на каждом нажатии: полная пересборка секции
    // сносит инпут и убирает фокус/клавиатуру на iOS. Обновляем только состояние;
    // ошибки валидации показываются на сохранении.
    state.priorities = state.priorities.map((cat) => {
      if (cat.position !== position) return cat;
      return { ...cat, [field]: value };
    });
    state.prioritiesDirty = true;
  }

  function savePriorities() {
    const result = saveUserPriorities(state.priorities);
    if (!result.ok) {
      if (result.errors) {
        state.prioritiesErrors = result.errors;
        state.prioritiesNotice = null;
      } else {
        state.prioritiesNotice = { kind: 'error', text: result.message ?? 'Не удалось сохранить настройки.' };
      }
      render();
      return;
    }
    state.priorities = result.priorities;
    state.prioritiesDirty = false;
    state.prioritiesErrors = {};
    state.prioritiesNotice = { kind: 'success', text: 'Настройки приоритетов сохранены.' };
    render();
  }

  function resetPriorities() {
    const result = resetUserPriorities();
    if (!result.ok) {
      state.prioritiesNotice = { kind: 'error', text: result.message ?? 'Не удалось сбросить настройки.' };
      render();
      return;
    }
    state.priorities = result.priorities;
    state.prioritiesDirty = false;
    state.prioritiesErrors = {};
    state.prioritiesNotice = { kind: 'info', text: 'Восстановлены значения по умолчанию.' };
    render();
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
      state.notice = { kind: 'error', text: errorText(error) };
    } finally {
      state.deleting = false;
      render();
    }
  }

  function loadDevices() {
    return loadDevicesList({ state, client, standalone, render });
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
      state.devicesNotice = { kind: 'error', text: errorText(error) };
    }
    await loadDevices();
    render();
  }

  function handleInstall() {
    return installPrompt({ state, isIOS, getDeferredPrompt, render });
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
          renderNotice({ state }),
          renderPrioritiesSection({
            state: {
              priorities: state.priorities,
              errors: state.prioritiesErrors,
              saving: state.prioritiesSaving,
              notice: state.prioritiesNotice,
            },
            onFieldChange: (position, field, value) => priorityFieldChange(position, field, value),
            onSave: () => savePriorities(),
            onReset: () => resetPriorities(),
          }),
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
          renderFeedbackSection({ onFeedback }),
          renderPrivacySection(),
          renderDangerSection({ state, onDelete: () => removeAll() }),
        ],
      }),
    );
  }

  return {
    mount: () => load(),
    reload: () => load(),
  };
}
