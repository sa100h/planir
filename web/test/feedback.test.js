//! Испытания экрана «Обратная связь» (0.5.0-2).
//!
//! Часть 1 — чистые функции logic.js: валидация (§2.3), автоконтекст (§4),
//! буферы действий/ошибок, сжатие (в Node — честный отказ).
//! Часть 2 — рендер views.js на подменённом DOM: кнопка submit, подтверждение,
//! превью скриншота, ошибки.
//! Часть 3 — контроллер index.js на подменённом клиенте API: отправка, состояние
//! кнопки, экран-подтверждение.
//!
//! Запускается встроенным раннером Node (`node --test`) — без браузера.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  APP_VERSION,
  KINDS,
  IMPORTANCES,
  SCREENS,
  TITLE_MIN,
  TITLE_MAX,
  BODY_MIN,
  BODY_MAX,
  MAX_SCREENSHOT_BYTES,
  ALLOWED_IMAGE_TYPES,
  validateForm,
  isSubmittable,
  createActionBuffer,
  createApiErrorLog,
  buildContext,
  serializeContext,
  detectPlatform,
  compressScreenshot,
  kindLabel,
  importanceLabel,
  screenLabel,
} from '../src/screens/feedback/logic.js';
import { formView, confirmationView } from '../src/screens/feedback/views.js';
import { createFeedbackScreen } from '../src/screens/feedback/index.js';

// ────────────────────────────────────────────────────────────────────────────
// Подменённый DOM (минимальный), чтобы views.js/index.js работали в Node.
// ────────────────────────────────────────────────────────────────────────────

class TestNode {
  constructor(tag) {
    this.tagName = String(tag).toLowerCase();
    this.className = '';
    this.classList = {
      add: (cls) => {
        const set = new Set(this.className.split(/\s+/).filter(Boolean));
        set.add(cls);
        this.className = [...set].join(' ');
      },
      remove: (cls) => {
        this.className = this.className.split(/\s+/).filter((c) => c !== cls).join(' ');
      },
      contains: (cls) => this.className.split(/\s+/).includes(cls),
    };
    this.attributes = new Map();
    this.children = [];
    this.listeners = new Map();
    this._text = '';
    this.textContent = '';
  }

  get textContent() {
    return this._text;
  }
  set textContent(value) {
    this._text = String(value ?? '');
    this.children = [];
  }

  setAttribute(name, value) {
    this.attributes.set(name, String(value));
  }
  getAttribute(name) {
    return this.attributes.get(name) ?? null;
  }
  addEventListener(type, handler) {
    const list = this.listeners.get(type) ?? [];
    list.push(handler);
    this.listeners.set(type, list);
  }
  append(child) {
    if (!child) {
      return;
    }
    this.children.push(child);
  }
  removeChild(child) {
    const index = this.children.indexOf(child);
    if (index >= 0) {
      this.children.splice(index, 1);
    }
  }
  get firstChild() {
    return this.children[0] ?? null;
  }
  querySelector(selector) {
    const tag = selector.replace(/^\./, '');
    const nodes = this.descendants();
    return nodes.find((node) => node.className.split(/\s+/).includes(tag)) ?? null;
  }
  descendants() {
    const out = [];
    const walk = (node) => {
      for (const child of node.children ?? []) {
        out.push(child);
        walk(child);
      }
    };
    walk(this);
    return out;
  }
  find(predicate, root = this) {
    if (predicate(root)) {
      return root;
    }
    for (const child of root.children ?? []) {
      const found = this.find(predicate, child);
      if (found) {
        return found;
      }
    }
    return null;
  }
  findByRole(role) {
    return this.find((node) => node.attributes?.get('data-role') === role);
  }
  async trigger(type, event = {}) {
    const handlers = this.listeners.get(type) ?? [];
    await Promise.all(handlers.map((fn) => fn.call(this, event)));
  }
}

function setupFakeDom() {
  const fakeDocument = {
    createElement: (tag) => new TestNode(tag),
  };
  globalThis.document = fakeDocument;
}

const VALID = {
  kind: 'bug',
  screen: 'backlog',
  title: 'Кнопка меню не открывается',
  body: 'При нажатии на меню в правом верхнем углу экран не переключается, ничего не происходит.',
  importance: 'daily',
};

function mountOptions(client, screen = 'backlog') {
  return {
    client,
    mountNode: new TestNode('div'),
    getCurrentScreen: () => screen,
    currentRoute: () => `#${screen}`,
  };
}

// ────────────────────────────────────────────────────────────────────────────
// Часть 1 — чистые функции logic.js.
// ────────────────────────────────────────────────────────────────────────────

test('validateForm требует тип/заголовок/описание', () => {
  const result = validateForm({});
  assert.equal(result.ok, false);
  assert.ok(result.errors.kind);
  assert.ok(result.errors.title);
  assert.ok(result.errors.body);
});

test('validateForm принимает валидную форму', () => {
  const result = validateForm(VALID);
  assert.equal(result.ok, true);
  assert.deepEqual(result.errors, {});
});

test('validateForm отвергает неизвестный тип', () => {
  const result = validateForm({ ...VALID, kind: 'other' });
  assert.equal(result.ok, false);
  assert.ok(result.errors.kind);
});

test('validateForm проверяет границы заголовка и описания', () => {
  assert.equal(validateForm({ ...VALID, title: 'аб' }).ok, false);
  assert.equal(validateForm({ ...VALID, title: 'х'.repeat(TITLE_MAX + 1) }).ok, false);
  assert.equal(validateForm({ ...VALID, body: 'короткая' }).ok, false);
  assert.equal(validateForm({ ...VALID, body: 'х'.repeat(BODY_MAX + 1) }).ok, false);
});

test('isSubmittable блокирует отправку при отправке/после отправки', () => {
  assert.equal(isSubmittable({ ...VALID, sending: true }), false);
  assert.equal(isSubmittable({ ...VALID, sent: true }), false);
  assert.equal(isSubmittable(VALID), true);
});

test('createActionBuffer хранит последние N действий', () => {
  const buffer = createActionBuffer(5);
  for (let i = 1; i <= 7; i += 1) {
    buffer.push(`action:${i}`);
  }
  assert.deepEqual(buffer.list(), ['action:3', 'action:4', 'action:5', 'action:6', 'action:7']);
  buffer.clear();
  assert.deepEqual(buffer.list(), []);
});

test('createApiErrorLog хранит последние ≤3 ошибок со статусом/путем/временем', () => {
  const log = createApiErrorLog(3);
  log.push({ status: 500, path: '/time', at: '2026-12-17T00:00:00Z' });
  log.push({ status: 0, path: '/tasks', at: '2026-12-17T00:00:01Z' });
  log.push({ status: 401, path: '/me/feedback', at: '2026-12-17T00:00:02Z' });
  log.push({ status: 403, path: '/admin/feedback', at: '2026-12-17T00:00:03Z' });
  const list = log.list();
  assert.equal(list.length, 3);
  assert.equal(list[0].path, '/tasks');
  assert.equal(list[2].status, 403);
  assert.equal(Object.keys(list[0]).sort().join(','), 'at,path,status');
});

test('buildContext собирает обязательные поля §4', () => {
  const context = buildContext({
    screen: 'backlog',
    route: '#backlog',
    ts: '2026-12-17T10:00:00Z',
    recent: ['a', 'b', 'c', 'd', 'e', 'f'],
    apiErrors: [
      { status: 500, path: '/time', at: '2026-12-17T10:00:01Z' },
      { status: 0, path: '/tasks', at: '2026-12-17T10:00:02Z' },
      { status: 401, path: '/me/feedback', at: '2026-12-17T10:00:03Z' },
      { status: 403, path: '/admin/feedback', at: '2026-12-17T10:00:04Z' },
    ],
  });
  assert.equal(context.app_version, APP_VERSION);
  assert.equal(context.screen, 'backlog');
  assert.equal(context.route, '#backlog');
  assert.equal(context.ts, '2026-12-17T10:00:00.000Z');
  assert.equal(context.recent.length, 5);
  assert.equal(context.recent[0], 'b');
  assert.equal(context.api_errors.length, 3);
  assert.equal(context.api_errors[0].path, '/tasks');
});

test('buildContext не тащит тела запросов/ответов и не роняет парсер', () => {
  const context = buildContext({ screen: 'settings' });
  const serialized = serializeContext(context);
  assert.equal(serialized.ok, true);
  const parsed = JSON.parse(serialized.value);
  assert.ok(!('body_request' in parsed) && !('body_response' in parsed));
});

test('serializeContext отклоняет контекст больше 4 КБ', () => {
  const big = { screen: 'backlog', route: '#backlog', ts: '2026-12-17T10:00:00Z', recent: ['x'.repeat(5000)] };
  const result = serializeContext(big);
  assert.equal(result.ok, false);
  assert.equal(typeof result.message, 'string');
});

test('serializeContext возвращает строку ≤ 4 КБ для нормального контекста', () => {
  const context = buildContext({ screen: 'backlog', ts: '2026-12-17T10:00:00Z' });
  const result = serializeContext(context);
  assert.equal(result.ok, true);
  assert.ok(result.value.length <= 4 * 1024);
});

test('detectPlatform распознаёт ios/android/web', () => {
  assert.equal(detectPlatform('Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) Mobile/15E148'), 'ios');
  assert.equal(detectPlatform('Mozilla/5.0 (Linux; Android 14; Pixel 8)'), 'android');
  assert.equal(detectPlatform('Mozilla/5.0 (X11; Linux x86_64)'), 'web');
});

test('справочники дают подписи по id', () => {
  assert.equal(kindLabel('bug'), 'Не работает');
  assert.equal(importanceLabel('daily'), 'Мешает каждый день');
  assert.equal(screenLabel('settings'), 'Настройки');
  assert.equal(kindLabel('nope'), null);
  assert.equal(importanceLabel('nope'), null);
  assert.equal(screenLabel('nope'), null);
});

test('справочники по количеству элементов совпадают с ТЗ (§2.2)', () => {
  assert.equal(KINDS.length, 3);
  assert.equal(IMPORTANCES.length, 3);
  assert.equal(SCREENS.length, 7);
});

test('compressScreenshot в Node честно падает с понятной ошибкой', async () => {
  await assert.rejects(() => compressScreenshot({ type: 'image/jpeg', name: 'shot.jpg' }), /недоступно|не удалось|не выбран/i);
});

test('MAX_SCREENSHOT_BYTES и ALLOWED_IMAGE_TYPES совпадают с ТЗ', () => {
  assert.equal(MAX_SCREENSHOT_BYTES, 5 * 1024 * 1024);
  assert.deepEqual(ALLOWED_IMAGE_TYPES, ['image/jpeg', 'image/png', 'image/webp']);
});

// ────────────────────────────────────────────────────────────────────────────
// Часть 2 — рендер views.js (подменённый DOM).
// ────────────────────────────────────────────────────────────────────────────

setupFakeDom();

test('formView рисует форму с полями §2.2 и кнопкой отправки', () => {
  const view = formView({ ...VALID, screen: 'backlog', submittable: true, title: VALID.title, body: VALID.body });
  assert.equal(view.className, 'screen screen-feedback');
  assert.ok(view.find((n) => n.attributes?.get('data-role') === 'title'));
  assert.ok(view.find((n) => n.attributes?.get('data-role') === 'body'));
  const submit = view.find((n) => n.attributes?.get('data-role') === 'submit');
  assert.ok(submit);
  assert.equal(submit.attributes.get('aria-disabled'), 'false');
  assert.equal(submit.className.includes('is-disabled'), false);
});

test('formView блокирует кнопку и даёт подсказку, когда форма не валидна', () => {
  const view = formView({ kind: null, screen: 'backlog', title: '', body: '', submittable: false });
  const submit = view.find((n) => n.attributes?.get('data-role') === 'submit');
  assert.equal(submit.attributes.get('aria-disabled'), 'true');
  assert.ok(submit.className.includes('is-disabled'));
});

test('formView показывает ошибки валидации на месте', () => {
  const view = formView({
    ...VALID,
    kind: null,
    title: 'аб',
    body: 'короткий',
    errors: { kind: 'Выберите тип заявки.', title: 'Заголовок — минимум 3 символа.', body: 'Описание — минимум 20 символов.' },
    submittable: false,
  });
  const alerts = view.findAll?.((n) => n.attributes?.get('role') === 'alert') ?? view.descendants().filter((n) => n.attributes?.get('role') === 'alert');
  const texts = alerts.map((n) => n.textContent).join(' ');
  assert.match(texts, /Выберите тип/);
  assert.match(texts, /Заголовок/);
  assert.match(texts, /Описание/);
});

test('formView показывает превью скриншота, если он выбран', () => {
  const view = formView({
    ...VALID,
    submittable: true,
    screenshot: { url: 'blob:fake', name: 'shot.jpg', size: 1024 },
  });
  const img = view.find((n) => n.tagName === 'img');
  assert.ok(img);
  assert.equal(img.attributes.get('src'), 'blob:fake');
  const remove = view.find((n) => n.attributes?.get('data-role') === 'remove-screenshot');
  assert.ok(remove);
});

test('formView показывает выбор экрана, когда открыт пикер', () => {
  const view = formView({ ...VALID, screenPickerOpen: true, submittable: true });
  const picker = view.find((n) => n.attributes?.get('data-role') === 'toggle-screen');
  assert.ok(picker);
  const screens = view.descendants().filter((n) => n.attributes?.get('data-role') === 'set-screen');
  assert.ok(screens.length >= 3);
});

test('confirmationView показывает короткую id заявки', () => {
  const view = confirmationView({ shortId: 'f-12345678' });
  const texts = view.descendants().map((node) => node.textContent).join(' ');
  assert.ok(texts.includes('f-12345678'));
});

test('confirmationView даёт кнопку «Мои заявки» и «Закрыть»', () => {
  const view = confirmationView({ shortId: 'f-abcd1234' });
  const show = view.find((n) => n.attributes?.get('data-role') === 'show-list');
  const back = view.find((n) => n.attributes?.get('data-role') === 'back');
  assert.ok(show);
  assert.ok(back);
});

// ────────────────────────────────────────────────────────────────────────────
// Часть 3 — контроллер index.js (подменённый клиент API).
// ────────────────────────────────────────────────────────────────────────────

test('createFeedbackScreen рендерит форму и блокирует submit при невалидной форме', () => {
  const client = {
    postFeedback: async () => ({ id: 'f-1234567890abcdef' }),
  };
  const options = mountOptions(client);
  const screen = createFeedbackScreen(options);
  screen.mount();
  const submit = options.mountNode.find((n) => n.attributes?.get('data-role') === 'submit');
  assert.ok(submit);
  assert.equal(submit.attributes.get('aria-disabled'), 'true');
});

test('createFeedbackScreen отправляет форму и показывает подтверждение', async () => {
  let received = null;
  const client = {
    postFeedback: async (form) => {
      received = form;
      return { id: 'f-1234567890abcdef' };
    },
  };
  const options = mountOptions(client);
  const screen = createFeedbackScreen(options);
  screen.mount();

  const title = options.mountNode.find((n) => n.attributes?.get('data-role') === 'title');
  const body = options.mountNode.find((n) => n.attributes?.get('data-role') === 'body');
  await title.trigger('input', { target: { value: 'Кнопка меню не открывается' } });
  await body.trigger('input', { target: { value: 'При нажатии в меню ничего не происходит, ни картинка, ни переключение экрана.' } });

  const kindBtn = options.mountNode.find((n) => n.attributes?.get('data-role') === 'set-kind' && n.attributes?.get('data-value') === 'bug');
  await kindBtn.trigger('click');

  const state = screen.getState();
  assert.equal(state.title, 'Кнопка меню не открывается');
  assert.equal(state.kind, 'bug');
  assert.equal(state.screen, 'backlog');

  const submit = options.mountNode.find((n) => n.attributes?.get('data-role') === 'submit');
  await submit.trigger('click');

  assert.equal(screen.getState().sent, true);
  assert.equal(screen.getState().shortId, 'f-123456');
  assert.ok(received, 'postFeedback был вызван');
  assert.equal(received.title, 'Кнопка меню не открывается');
  assert.equal(received.kind, 'bug');
  assert.equal(received.body.startsWith('При нажатии'), true);
  assert.ok(typeof received.context === 'string' && received.context.includes('app_version'));
});

test('createFeedbackScreen обрабатывает ошибку сервера по статусу', async () => {
  const client = {
    postFeedback: async () => {
      const error = new Error('проверьте поля');
      error.status = 422;
      error.code = 'validation';
      error.fields = { title: 'Слишком коротко' };
      throw error;
    },
  };
  const options = mountOptions(client);
  const screen = createFeedbackScreen(options);
  screen.mount();

  await options.mountNode.find((n) => n.attributes?.get('data-role') === 'title')
    .trigger('input', { target: { value: 'Кнопка меню не открывается' } });
  await options.mountNode.find((n) => n.attributes?.get('data-role') === 'body')
    .trigger('input', { target: { value: 'При нажатии в меню ничего не происходит, ни картинка, ни переключение экрана.' } });

  // выбрать тип через клик по сегменту
  const kindBtn = options.mountNode.find((n) => n.attributes?.get('data-role') === 'set-kind' && n.attributes?.get('data-value') === 'bug');
  await kindBtn.trigger('click');

  const submit = options.mountNode.find((n) => n.attributes?.get('data-role') === 'submit');
  await submit.trigger('click');

  const finalState = screen.getState();
  assert.equal(finalState.sent, false);
  assert.match(finalState.status, /проверьте поля|Слишком/);
  assert.equal(finalState.errors.title, 'Слишком коротко');
});

test('createFeedbackScreen префиллирует «Где» и контекст из getCurrentScreen', async () => {
  let received = null;
  const client = {
    postFeedback: async (form) => {
      received = form;
      return { id: 'f-settings1234567890' };
    },
  };
  const options = mountOptions(client, 'settings');
  const screen = createFeedbackScreen(options);
  screen.mount();

  assert.equal(screen.getState().screen, 'settings');
  const label = options.mountNode.descendants().find((n) => (n.textContent ?? '').includes('Настройки'));
  assert.ok(label, 'форма показывает «Настройки» как текущий экран');

  await options.mountNode.find((n) => n.attributes?.get('data-role') === 'title')
    .trigger('input', { target: { value: 'Кнопка меню не открывается' } });
  await options.mountNode.find((n) => n.attributes?.get('data-role') === 'body')
    .trigger('input', { target: { value: 'При нажатии в меню ничего не происходит, ни картинка, ни переключение экрана.' } });
  const kindBtn = options.mountNode.find((n) => n.attributes?.get('data-role') === 'set-kind' && n.attributes?.get('data-value') === 'bug');
  await kindBtn.trigger('click');

  await options.mountNode.find((n) => n.attributes?.get('data-role') === 'submit').trigger('click');

  assert.equal(screen.getState().screen, 'settings');
  assert.ok(received, 'postFeedback был вызван');
  assert.equal(received.screen, 'settings');
  const context = JSON.parse(received.context);
  assert.equal(context.screen, 'settings');
  assert.equal(context.route, '#settings');
});
