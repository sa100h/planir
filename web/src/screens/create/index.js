// Экран «Создать» — форма задачи из Mini App (P7-T3).
//
// Форма проверяет поля до запроса (`rules.js` — зеркало домена) и повторяет
// проверки сервера: если сервер отказал (422 с картой «поле → причина»), причины
// показываются у самих полей. Данные в разметку попадают только через
// `textContent` (`components/dom.js`), поэтому заголовок с `<script>` остаётся
// текстом — требование по XSS из ТЗ.
//
// Разделение слоёв (карта t_5c4354b1): решения — `logic.js`, разметка —
// `views.js`, поток отправки — `flow.js`. Здесь только связывание состояния.

import { mount } from '../../components/dom.js';
import { initialState } from './logic.js';
import { submitForm } from './flow.js';
import { formView, successBlock } from './views.js';

/**
 * Создать экран формы задачи.
 *
 * @param {object} options
 * @param {{post: Function}} options.client клиент API.
 * @param {HTMLElement} options.container узел для отрисовки.
 * @param {() => void} [options.onCreated] позвать после создания (перейти к списку).
 * @param {() => Date} [options.now] источник времени (испытания).
 * @param {object} [options.outbox] постановщик офлайн-операций (0.6.0-4, ТЗ §5.4).
 * @returns {{mount: () => Promise<void>, reset: () => void}}
 */
export function createCreateScreen({ client, container, onCreated = null, now = () => new Date(), outbox = null }) {
  const state = initialState();

  /**
   * Записать значение поля и снять прежнюю причину отказа с него.
   * Ключи ошибок логические (`startAt`), а поля — русские имена ввода;
   * маппинг один на один.
   */
  const ERROR_KEY_BY_FIELD = { startDate: 'startAt', dueDate: 'dueAt', dueTime: 'dueAt' };
  function setField(event) {
    const name = event.target.name;
    state[name] = event.target.value;
    if (state.errors[name]) {
      delete state.errors[name];
    }
    const logical = ERROR_KEY_BY_FIELD[name];
    if (logical && state.errors[logical]) {
      delete state.errors[logical];
    }
  }

  /** Перерисовать текущий экран (форма или блок успеха). */
  function render() {
    if (state.created) {
      mount(
        container,
        successBlock(state.created, { onAgain: reset, onCreated, pending: Boolean(state.created?._pending) }),
      );
      return;
    }
    mount(
      container,
      formView(state, {
        onInput: setField,
        onAxis: (position, checked) => {
          state.axis = { ...(state.axis ?? { 0: false, 1: true }), [position]: Boolean(checked) };
          delete state.errors.priority;
        },
        onSubmit: submit,
      }),
    );
  }

  /** Отправить форму. */
  function submit() {
    return submitForm({ client, state, render, now, outbox });
  }

  /** Очистить форму. */
  function reset() {
    Object.assign(state, initialState());
    render();
    loadPriorities();
  }

  /**
   * Загрузить справочник осей приоритетов (GET /api/v1/priorities).
   * Ошибка сети не роняет форму — остаются дефолты («срочно»/«важно»).
   */
  async function loadPriorities() {
    try {
      const data = await client.listPriorities?.();
      const fresh = Array.isArray(data?.priorities) ? data.priorities : Array.isArray(data) ? data : [];
      if (fresh.length >= 2) {
        state.priorities = fresh;
        render();
      }
    } catch {
      // Ошибка сети — форма остаётся с дефолтами.
    }
  }

  return {
    /** Показать форму. */
    async mount() {
      render();
      await loadPriorities();
    },
    /** Очистить форму. */
    reset,
  };
}
