//! Экран «Настройки» Mini App — P7-T4b.
//!
//! Экран владеет только своим состоянием: сдвиг напоминания, тумблер уведомлений,
//! ссылка на политику и удаление данных. В API ходит **именованными** методами
//! клиента — `getMe`, `updateMe`, `deleteMe` (их добавила карта P7-T4a), а не
//! низкоуровневым `request`: тогда пути и HTTP-методы остаются в одном месте,
//! `web/src/api.js`.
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

/** Границы сдвига напоминания: 0 минут … неделя (те же, что проверяет API). */
export const OFFSET_MIN = 0;
export const OFFSET_MAX = 10080;

/** Ссылка на политику: публичный URL статики, а не текст внутри экрана. */
const PRIVACY_URL = './privacy.html';

/** iOS: iPhone/iPad/iPod — нативной кнопки установки нет, нужен Share → Add to Home Screen. */
export function isIOSUserAgent(ua) {
  return /iP(hone|ad|od)/i.test(String(ua ?? ''));
}

/** Секция установки видна только вне standalone — уже в режиме PWA не нужна. */
export function shouldShowInstall({ standalone = false } = {}) {
  return !standalone;
}

/** Подпись/aria-label кнопки установки. */
export function installActionLabel(isIOS) {
  return isIOS ? 'Добавить на экран «Домой»' : 'Установить приложение';
}

/** Пошаговая инструкция после нажатия — не пытаемся заставить iOS открыть нативный диалог. */
export function installInstruction(isIOS) {
  return isIOS
    ? 'В Safari нажмите «Поделиться» (□↑), затем «Добавить на экран «Домой»».'
    : 'Меню браузера → «Установить приложение» / «Добавить на экран «Домой»».';
}

/**
 * Разобрать введённый сдвиг напоминания.
 *
 * Чистая функция без DOM — её и проверяют испытания (`web/test/settings.test.js`):
 * цена ошибки здесь в том, что непригодное число уходит на сервер.
 *
 * @param {string|number} raw значение поля ввода.
 * @returns {{ok: true, value: number} | {ok: false, message: string}}
 */
export function parseReminderOffset(raw) {
  const text = String(raw ?? '').trim();
  if (!/^\d+$/.test(text)) {
    return { ok: false, message: 'Сдвиг напоминания — целое число минут.' };
  }
  const value = Number(text);
  if (!Number.isInteger(value) || value < OFFSET_MIN || value > OFFSET_MAX) {
    return {
      ok: false,
      message: `Сдвиг должен быть от ${OFFSET_MIN} до ${OFFSET_MAX} минут (не больше недели).`,
    };
  }
  return { ok: true, value };
}

/** Форматирует дату устройства для секции «Устройства»; '' — невалидно/пусто. */
export function formatDeviceTime(iso) {
  if (!iso) {
    return '';
  }
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return '';
  }
  return new Intl.DateTimeFormat('ru-RU', {
    day: 'numeric',
    month: 'short',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  }).format(date);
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
  };

  function message(error) {
    return error?.userMessage ?? error?.message ?? 'Неизвестная ошибка.';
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

  function isIOS() {
    return isIOSUserAgent(typeof navigator === 'undefined' ? '' : navigator.userAgent);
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

  function installSection() {
    if (!shouldShowInstall({ standalone })) {
      return null;
    }
    const ios = isIOS();
    const label = installActionLabel(ios);
    const children = [
      el('h3', { text: 'Установка' }),
      el('p', {
        className: 'state-hint',
        text: 'Добавьте «Планир» на экран «Домой» — приложение откроется без адресной строки.',
      }),
      el('button', {
        className: 'button',
        text: label,
        attrs: {
          type: 'button',
          'data-role': 'install',
          'aria-label': label,
          'aria-expanded': state.installOpen ? 'true' : 'false',
          'aria-controls': 'install-instruction',
        },
        on: { click: () => handleInstall() },
      }),
    ];
    if (state.installOpen) {
      children.push(
        el('p', {
          className: 'state-hint install-instruction',
          text: installInstruction(ios),
          attrs: { id: 'install-instruction', role: 'status' },
        }),
      );
    }
    return el('section', { className: 'section', children });
  }

  function devicesSection() {
    if (!standalone) {
      return el('section', {
        className: 'section',
        children: [
          el('h3', { text: 'Устройства' }),
          el('p', {
            className: 'state-hint',
            text: 'Устройства появляются после входа из приложения.',
          }),
        ],
      });
    }
    if (state.devicesLoading) {
      return el('section', {
        className: 'section',
        children: [
          el('h3', { text: 'Устройства' }),
          el('p', { className: 'state-hint', text: 'Загружаем устройства…' }),
        ],
      });
    }
    if (state.devicesError) {
      return el('section', {
        className: 'section',
        children: [
          el('h3', { text: 'Устройства' }),
          el('p', { className: 'state-hint', text: message(state.devicesError) }),
        ],
      });
    }
    if (state.devices.length === 0) {
      return el('section', {
        className: 'section',
        children: [
          el('h3', { text: 'Устройства' }),
          el('p', { className: 'state-hint', text: 'Нет активных устройств.' }),
        ],
      });
    }
    const rows = state.devices.map((device) => {
      const isCurrent = Boolean(device?.current);
      return el('div', {
        className: 'device-row',
        attrs: { 'data-role': 'device', 'data-id': String(device?.id ?? '') },
        children: [
          el('div', {
            className: 'device-meta',
            children: [
              el('p', { className: 'device-name', text: String(device?.device_name ?? '(без имени)') }),
              el('p', {
                className: 'device-seen state-hint',
                text: `Последний вход: ${formatDeviceTime(device?.last_seen_at) || formatDeviceTime(device?.created_at) || '—'}`,
              }),
            ],
          }),
          isCurrent
            ? el('div', {
                className: 'device-current-row',
                children: [
                  el('span', { className: 'device-badge', text: 'Это устройство' }),
                  el('button', {
                    className: 'button button-ghost',
                    text: 'Выйти',
                    attrs: { type: 'button', 'data-role': 'logout' },
                    on: { click: () => logoutCurrent() },
                  }),
                ],
              })
            : el('button', {
                className: 'button button-ghost',
                text: 'Отозвать',
                attrs: { type: 'button', 'data-role': 'revoke', 'data-id': String(device?.id ?? '') },
                on: { click: () => revokeDevice(device?.id) },
              }),
        ],
      });
    });
    return el('section', {
      className: 'section',
      children: [
        el('h3', { text: 'Устройства' }),
        ...(state.devicesNotice
          ? [
              el('p', {
                className: state.devicesNotice.kind === 'error' ? 'state state-error' : 'state state-loading',
                text: state.devicesNotice.text,
                attrs: { role: state.devicesNotice.kind === 'error' ? 'alert' : 'status' },
              }),
            ]
          : []),
        ...rows,
      ],
    });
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

  function remindersSection() {
    return el('section', {
      className: 'section',
      children: [
        el('h3', { text: 'Напоминания' }),
        el('label', {
          className: 'field',
          children: [
            el('span', { text: 'За сколько минут напоминать' }),
            el('input', {
              attrs: {
                type: 'number',
                min: OFFSET_MIN,
                max: OFFSET_MAX,
                step: '1',
                value: state.offset,
                'data-role': 'offset',
              },
              on: { input: (event) => { state.offset = event.target.value; } },
            }),
          ],
        }),
        el('label', {
          className: 'field',
          children: [
            el('input', {
              attrs: { type: 'checkbox', checked: state.notify ? '' : false, 'data-role': 'notify' },
              on: { change: (event) => { state.notify = event.target.checked; } },
            }),
            el('span', { text: 'Присылать уведомления о сроках' }),
          ],
        }),
        el('button', {
          className: 'button',
          text: state.saving ? 'Сохраняем…' : 'Сохранить',
          attrs: { type: 'button', 'data-role': 'save' },
          on: { click: () => save() },
        }),
      ],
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
          remindersSection(),
          noticeBlock(),
          installSection(),
          devicesSection(),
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
