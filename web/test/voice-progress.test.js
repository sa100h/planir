//! Этапы разбора голосового: машина состояний, текст и спиннер.
//!
//! ТЗ 0.3.0-7: экран «Голос» показывает `записываю → отправляю → распознаю
//! речь → разбираю задачу → готово/ошибка` с спиннером и минимум тремя
//! сменяющимися состояниями, повторная отправка заблокирована, а при ошибке
//! есть «Повторить». Здесь — переходы машины и рендер каждого этапа.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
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
  assert.equal(stageText('recording'), 'Записываю…');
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

test('poll interval: опрос 0.7–1 с, минимум 12 секунд при таймауте 2 минуты', () => {
  assert.ok(POLL_INTERVAL_MS >= 700 && POLL_INTERVAL_MS <= 1000);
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
