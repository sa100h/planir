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
export function createCreateScreen({ client, data = null, container, onCreated = null, now = () => new Date(), outbox = null }) {
  const state = initialState();

  /**
   * Записать значение поля и снять прежнюю причину отказа с него.
   * Ключи ошибок логические (`startAt`), а поля — русские имена ввода;
   * маппинг один на один.
   */
  const ERROR_KEY_BY_FIELD = { startDate: 'startAt', startTime: 'startAt', dueDate: 'dueAt', dueTime: 'dueAt' };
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
        onTagsChange: (nextTags) => {
          state.selectedTags = nextTags;
          delete state.errors.tags;
        },
        onSubmit: submit,
      }),
    );
  }

  /** Отправить форму. */
  function submit() {
    return submitForm({ client, state, render, now, outbox, data });
  }

  /** Очистить форму. */
  function reset() {
    Object.assign(state, initialState());
    render();
    loadDictionaries();
  }

  /**
   * Загрузить справочники осей (GET /api/v1/priorities) и тегов (GET /api/v1/categories).
   * Ошибки сети не роняют форму: остаются дефолты осей и уже загруженные/пустые теги.
   */
  async function loadDictionaries() {
    const prioritiesTask = (async () => {
      try {
        const res = await client.listPriorities?.();
        const fresh = Array.isArray(res?.priorities) ? res.priorities : Array.isArray(res) ? res : [];
        if (fresh.length >= 2) {
          state.priorities = fresh;
          return true;
        }
      } catch {
        // Ошибка сети — остаются дефолты.
      }
      return false;
    })();
    const categoriesTask = (async () => {
      try {
        const res = data?.loadCategories
          ? await data.loadCategories()
          : await (client.listCategories?.() ?? client.get?.('/categories'));
        const fresh = Array.isArray(res?.categories) ? res.categories : Array.isArray(res) ? res : [];
        state.categories = fresh;
        return fresh.length > 0;
      } catch {
        return false;
      }
    })();
    const [pChanged, cChanged] = await Promise.all([prioritiesTask, categoriesTask]);
    if (pChanged || cChanged) {
      render();
    }
  }

  /** Заполнить форму значениями из быстрого создания (0.7.10). */
  function prefill(values = {}) {
    Object.assign(state, initialState());
    state.title = String(values.title ?? '');
    state.dueDate = String(values.dueDate ?? '');
    state.errors = {};
    state.serverError = null;
    state.created = null;
  }

  return {
    /** Показать форму. */
    async mount() {
      render();
      await loadDictionaries();
    },
    /** Очистить форму. */
    reset,
    /** Предзаполнить форму (быстрое создание → «Подробнее…»). */
    prefill,
  };
}
