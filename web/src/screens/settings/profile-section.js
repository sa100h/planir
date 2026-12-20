// web/src/screens/settings/profile-section.js
// Секции «Напоминания» и «Установка PWA» (0.6.6-4): границы сдвига, формат/подсказки
// установки, parseReminderOffset и построение двух секций. Вынесено из index.js,
// чтобы createSettingsScreen оставался контроллером (состояние + действия).

import { el } from '../../components/dom.js';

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
        className: 'field',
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
