//! Этапы разбора голосового: машина состояний, текст и спиннер.
//!
//! ТЗ 0.3.0-7: экран «Голос» показывает `записываю → отправляю → распознаю
//! речь → разбираю задачу → готово/ошибка` с спиннером и минимум тремя
//! сменяющимися состояниями, повторная отправка заблокирована, а при ошибке
//! есть «Повторить». Здесь — переходы машины и рендер каждого этапа.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  initialState,
  nextStage,
  stageForPayload,
  stageHoldMs,
  stageText,
  MIN_STAGE_MS,
  POLL_INTERVAL_MS,
  PROCESSING_STAGES,
} from '../src/screens/voice/logic.js';

// --- Минимальная модель DOM (как в components.test.js) --------------------------

class TestNode {
  constructor(tag) {
    this.tag = tag;
    this.className = '';
    this.attributes = new Map();
    this.listeners = new Map();
    this.childNodes = [];
    this._text = null;
  }

  get firstChild() {
    return this.childNodes[0] ?? null;
  }

  addClass(cls) {
    if (!this.className.split(' ').includes(cls)) {
      this.className = (this.className + ' ' + cls).trim();
    }
  }

  removeClass(cls) {
    this.className = this.className.split(' ').filter((c) => c !== cls).join(' ');
  }

  append(...nodes) {
    for (const node of nodes) {
      if (node) {
        node.parentNode = this;
        this.childNodes.push(node);
      }
    }
  }

  removeChild(child) {
    const index = this.childNodes.indexOf(child);
    if (index !== -1) this.childNodes.splice(index, 1);
    return child;
  }

  setAttribute(name, value) { this.attributes.set(name, String(value)); }
  getAttribute(name) { return this.attributes.get(name); }
  addEventListener(type, handler) {
    const handlers = this.listeners.get(type) ?? [];
    handlers.push(handler);
    this.listeners.set(type, handlers);
  }
  set textContent(value) { this._text = String(value); this.childNodes = []; }
  get textContent() {
    let out = this._text ?? '';
    for (const child of this.childNodes) out += child.textContent;
    return out;
  }
}

class TestDocument {
  constructor() { this.body = new TestNode('body'); }
  createElement(tag) { return new TestNode(tag); }
}

globalThis.document = new TestDocument();

/** Найти самый первый узел с классом `cls` в дереве. */
function byClass(root, cls) {
  if (!root) return null;
  if (root.className && root.className.split(' ').includes(cls)) return root;
  for (const child of root.childNodes ?? []) {
    const found = byClass(child, cls);
    if (found) return found;
  }
  return null;
}

// --- Машина состояний ------------------------------------------------------------

test('машина: send → uploading → recognizing → parsing → done', () => {
  assert.equal(nextStage('recording', 'send'), 'uploading');
  assert.equal(nextStage('uploading', 'upload-ok'), 'recognizing');
  assert.equal(nextStage('recognizing', 'transcript'), 'parsing');
  assert.equal(nextStage('parsing', 'done'), 'done');
});

test('машина: ошибка → failed → retry → uploading', () => {
  assert.equal(nextStage('uploading', 'error'), 'failed');
  assert.equal(nextStage('recognizing', 'error'), 'failed');
  assert.equal(nextStage('parsing', 'error'), 'failed');
  assert.equal(nextStage('failed', 'retry'), 'uploading');
});

test('машина: записываю → отменить → idle', () => {
  assert.equal(nextStage('idle', 'start'), 'recording');
  assert.equal(nextStage('recording', 'cancel'), 'idle');
});

test('машина: неизвестные события и недопустимые переходы → null', () => {
  assert.equal(nextStage('idle', 'nonsense'), null);
  assert.equal(nextStage('done', 'retry'), null);          // после подтверждения повтор не нужен
  assert.equal(nextStage('uploading', 'done'), null);     // done без recognizing запрещён
  assert.equal(nextStage('parsing', 'transcript'), null);  // транскрипт уже видно
});

test('машина: обе ветви done (с recognizing и с parsing)', () => {
  assert.equal(nextStage('recognizing', 'done'), 'done');
  assert.equal(nextStage('parsing', 'done'), 'done');
});

// --- Текст этапов и удержание ------------------------------------------------------

test('stageText: каждый этап говорит своё', () => {
  assert.equal(stageText('recording'), 'Слушаю…');
  assert.match(stageText('uploading', { size: 2048 }), /2 КБ/);
  assert.equal(stageText('recognizing'), 'Распознаю речь…');
  assert.equal(stageText('parsing'), 'Разбираю задачу…');
  assert.equal(stageText('whatever'), 'Обрабатываю…');
});

test('stageHoldMs: удержание не короче MIN_STAGE_MS и не отрицательное', () => {
  assert.equal(stageHoldMs(1000, 1000), MIN_STAGE_MS);
  assert.equal(stageHoldMs(1100, 1000), Math.max(0, MIN_STAGE_MS - 100));
  assert.equal(stageHoldMs(1000 + MIN_STAGE_MS + 1, 1000), 0);
  assert.equal(stageHoldMs(500, 1000), MIN_STAGE_MS); // аномальный «в прошлом» — неотрицательно
});

test('stageForPayload: без транскрипта — распознаю, с транскриптом — разбираю', () => {
  assert.equal(stageForPayload({ status: 'running' }), 'recognizing');
  assert.equal(stageForPayload({ status: 'running', transcript: 'перенести встречу' }), 'parsing');
  assert.equal(stageForPayload({ status: 'done', transcript: 'перенести встречу' }), 'parsing');
  assert.equal(stageForPayload({ status: 'done' }), 'parsing');
  assert.equal(stageForPayload({ status: 'queued' }), 'recognizing');
});

test('poll interval: опрос 0.7–1 с', () => {
  assert.ok(POLL_INTERVAL_MS >= 700 && POLL_INTERVAL_MS <= 1000);
});

test('parse timeout: покрывает холодный LLM (≥3 минут) и экран прогресса не замирает', async () => {
  const { POLL_ATTEMPTS, PARSE_TIMEOUT_MS, PARSE_TIMEOUT_MIN, voiceErrors } = await import('../src/screens/voice/logic.js');
  assert.ok(POLL_ATTEMPTS * POLL_INTERVAL_MS >= 180_000, `предел ${PARSE_TIMEOUT_MS} мс < 3 минут`);
  assert.ok(PARSE_TIMEOUT_MIN >= 3);
  assert.match(voiceErrors.timeout().message, new RegExp(`${PARSE_TIMEOUT_MIN} минут`));
});

test('PROCESSING_STAGES: три этапа, из которых собирается UI', () => {
  assert.deepEqual(PROCESSING_STAGES, ['uploading', 'recognizing', 'parsing']);
});

// --- Рендер: спиннер и текст на каждом этапе ---------------------------------------

test('progressView: каждый этап содержит спиннер и текст', async () => {
  const { progressView } = await import('../src/screens/voice/views.js');
  const { initialState } = await import('../src/screens/voice/logic.js');

  for (const [phase, text] of [
    ['uploading', /Отправляю/],
    ['recognizing', /Распознаю/],
    ['parsing', /Разбираю/],
  ]) {
    const node = progressView({ ...initialState(), phase, size: 2048, elapsedSec: 3 });
    const spinner = byClass(node, 'spinner');
    assert.ok(spinner, `spinner для ${phase}`);
    const stage = byClass(node, 'processing-stage');
    assert.ok(stage, `processing-stage для ${phase}`);
    assert.match(stage.textContent, text);
    assert.match(node.textContent, /Уже идёт 3 с/);
    // кнопки заблокированы на всех этапах
    const buttons = [];
    const collect = (n) => {
      if (n.tag === 'button') buttons.push(n);
      for (const c of n.childNodes ?? []) collect(c);
    };
    collect(node);
    assert.equal(buttons.length, 1, `одна заблокированная кнопка для ${phase}`);
    assert.equal(buttons[0].getAttribute('disabled'), 'disabled');
  }
});

// --- Поток upload → poll → confirm и повторная отправка ──────────────────────────

function makeTestCtx({ now = 0, pollIntervalMs = 800 } = {}) {
  let time = now;
  const events = [];
  const ctx = {
    state: { ...initialState(), phase: 'idle', elapsedSec: 0 },
    events,
    now: () => time,
    pause: async (ms) => { time += ms; },
    pollIntervalMs,
    stageSince: null,
    render: () => events.push(`render:${ctx.state.phase}`),
    failWith: (error) => {
      ctx.state.error = error;
      ctx.state.phase = 'failed';
      events.push('failWith');
    },
    isCancelled: () => false,
    setCancelled: () => {},
    getRecorder: () => null,
    setRecorder: () => {},
    setLastResult: (r) => { ctx.lastResult = r; },
    getLastResult: () => ctx.lastResult,
    clearLastResult: () => { ctx.lastResult = null; },
    lastResult: null,
    _time: () => time,
  };
  return ctx;
}

/** Заглушка client: [upload, get], где get отдаёт последовательные ответы. */
function makeClient({ uploads = [], getResponses = [] }) {
  const calls = { upload: 0, get: 0 };
  const queue = [...getResponses];
  return {
    calls,
    upload: async (path, form) => {
      calls.upload += 1;
      const next = uploads[calls.upload - 1];
      if (next instanceof Error) throw next;
      return next ?? { id: 'job-1' };
    },
    get: async (path) => {
      calls.get += 1;
      const next = queue.shift();
      return next ?? { status: 'running' };
    },
  };
}

test('12 секунд обработки: опрос повторяется, UI не замирает', async () => {
  const { pollJob } = await import('../src/screens/voice/flow.js');
  const ctx = makeTestCtx();
  // Как uploadRecord оставляет после себя: этап уже в recognizing.
  ctx.state.phase = 'recognizing';
  let getCalls = 0;
  const client = makeClient({ getResponses: Array(20).fill({ status: 'running' }) });
  const origGet = client.get;
  client.get = async (path) => {
    getCalls += 1;
    const next = await origGet(path);
    // после 15 опросов «остановить» — ровно 12 секунд при 0.8 с интервале
    if (getCalls >= 15) { ctx.isCancelled = () => true; }
    return next;
  };
  ctx.client = client;
  await pollJob(ctx, 'job-1');
  assert.equal(getCalls, 15, `ожидаемо 15 опросов, было ${getCalls}`);
  assert.ok(ctx._time() >= 12_000, `фейковое время: ${ctx._time()} мс`);
  assert.equal(ctx.state.phase, 'recognizing', 'UI не замирает');
});

test('завершённый разбор: recognizing → parsing (с холдом) → confirm', async () => {
  const { pollJob } = await import('../src/screens/voice/flow.js');
  const ctx = makeTestCtx();
  ctx.state.phase = 'recognizing';
  const client = makeClient({
    getResponses: [{ status: 'running' }, { status: 'done', pendingId: 'pending-7', fields: { transcript: 'перенести встречу' } }],
  });
  ctx.client = client;
  await pollJob(ctx, 'job-1');
  assert.equal(ctx.state.phase, 'confirm');
  assert.equal(client.calls.get, 2);
  // этап parsing должен появиться перед confirm (с холдом ≥ MIN_STAGE_MS)
  const rendering = ctx.events.filter((e) => e === 'render:parsing');
  assert.ok(rendering.length >= 1, 'этап parsing должен появиться перед confirm');
});

test('ошибка загрузки → failed, запись остаётся в памяти; retry → uploading → confirm', async () => {
  const { uploadRecord } = await import('../src/screens/voice/flow.js');
  const ctx = makeTestCtx();
  ctx.state.phase = 'recording';
  const client = makeClient({
    uploads: [new Error('network'), { id: 'job-1' }],
    getResponses: [{ status: 'done', pendingId: 'pending-7', fields: { transcript: 'x' } }],
  });
  ctx.client = client;

  const result = { blob: new Blob(['x'], { type: 'audio/webm' }), mimeType: 'audio/webm', seconds: 1 };
  await uploadRecord(ctx, result); // первый заход — ошибка загрузки
  assert.equal(ctx.state.phase, 'failed');
  assert.equal(ctx.getLastResult(), result, 'запись сохранена для Повторить');
  assert.equal(client.calls.upload, 1);

  // Повторный заход с той же записью — отправка снова → confirm
  await uploadRecord(ctx, ctx.getLastResult());
  assert.equal(client.calls.upload, 2);
  assert.equal(ctx.state.phase, 'confirm');
});
