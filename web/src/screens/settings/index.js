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

/**
 * Создать экран настроек.
 *
 * @param {object} options
 * @param {{getMe: Function, updateMe: Function, deleteMe: Function}} options.client клиент API.
 * @param {HTMLElement} options.container узел, куда рисуется экран.
 * @param {() => void} [options.onFeedback] вызов для «Обратная связь» (0.5.0-2).
 * @returns {{mount: () => Promise<void>, reload: () => Promise<void>}}
 */
export function createSettingsScreen({ client, container, onFeedback, data = null }) {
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
  };

  function message(error) {
    return error?.userMessage ?? error?.message ?? 'Неизвестная ошибка.';
  }

  async function load() {
    state.loading = true;
    state.error = null;
    render();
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
