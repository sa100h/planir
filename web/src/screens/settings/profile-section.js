// web/src/screens/settings/profile-section.js
// Секции «Напоминания» и «Установка PWA» (0.6.6-4): границы сдвига, формат/подсказки
// установки, parseReminderOffset и построение двух секций. Вынесено из index.js,
// чтобы createSettingsScreen оставался контроллером (состояние + действия).

import { el } from '../../components/dom.js';

/** Ссылка на политику: публичный URL статики, а не текст внутри экрана. */
export const PRIVACY_URL = './privacy.html';

/** Границы сдвига напоминания: 0 минут … неделя (те же, что проверяет API). */
export const OFFSET_MIN = 0;
export const OFFSET_MAX = 10080;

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

/** Секция «Установка» — кнопка + подсказка, только вне standalone. */
export function renderInstallSection({ state, standalone, isIOS, onInstall }) {
  if (!shouldShowInstall({ standalone })) {
    return null;
  }
  const label = installActionLabel(isIOS);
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
      on: { click: () => onInstall() },
    }),
  ];
  if (state.installOpen) {
    children.push(
      el('p', {
        className: 'state-hint install-instruction',
        text: installInstruction(isIOS),
        attrs: { id: 'install-instruction', role: 'status' },
      }),
    );
  }
  return el('section', { className: 'section', children });
}

/** Секция «Напоминания» — поле сдвига, тумблер уведомлений, кнопка сохранения. */
export function renderRemindersSection({ state, onOffsetChange, onNotifyChange, onSave }) {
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
            on: { input: (event) => onOffsetChange(event.target.value) },
          }),
        ],
      }),
      el('label', {
        className: 'field field-inline',
        children: [
          el('input', {
            attrs: { type: 'checkbox', checked: state.notify ? '' : false, 'data-role': 'notify' },
            on: { change: (event) => onNotifyChange(event.target.checked) },
          }),
          el('span', { text: 'Присылать уведомления о сроках' }),
        ],
      }),
      el('button', {
        className: 'button',
        text: state.saving ? 'Сохраняем…' : 'Сохранить',
        attrs: { type: 'button', 'data-role': 'save' },
        on: { click: () => onSave() },
      }),
    ],
  });
}

/** Баннер-уведомление (успех/ошибка) — ничего не знает о данных. */
export function renderNotice({ state }) {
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

/** Секция «Обратная связь» — одна кнопка, переход на экран формы. */
export function renderFeedbackSection({ onFeedback }) {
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

/** Секция «Политика» — ссылка на публичный документ. */
export function renderPrivacySection() {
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

/** Секция «Удаление данных» — одна кнопка, подтверждение остаётся в контроллере. */
export function renderDangerSection({ state, onDelete }) {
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
        on: { click: () => onDelete() },
      }),
    ],
  });
}

/**
 * Установка PWA: нативный диалог установки (Chromium) или share sheet best
 * effort (iOS/Safari), затем показ инструкции. Вынесено из контроллера.
 */
export async function installPrompt({ state, isIOS, getDeferredPrompt, render }) {
  const ios = isIOS();
  const deferred = getDeferredPrompt?.() ?? null;
  if (deferred && typeof deferred.prompt === 'function') {
    try {
      deferred.prompt();
      await deferred.userChoice?.catch?.(() => {});
    } catch {
      // best effort — ниже покажем инструкцию
    }
  } else if (typeof navigator !== 'undefined' && typeof navigator.share === 'function') {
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

/** Текст ошибки для показа пользователю. */
export function errorText(error) {
  return error?.userMessage ?? error?.message ?? 'Неизвестная ошибка.';
}

/** Сохранить сдвиг напоминания и тумблер уведомлений. Вынесено из контроллера. */
export async function saveReminders({ state, client, render }) {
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
    state.notice = { kind: 'error', text: errorText(error) };
  } finally {
    state.saving = false;
    render();
  }
}
