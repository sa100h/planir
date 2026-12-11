//! Испытания SVG-набора иконок (0.3.0-6, ТЗ §0.3.0-6).
//!
//! Подтверждает требования к модулю web/src/components/icons.js:
//!  - render('mic') даёт <svg viewBox="0 0 24 24"> с currentColor;
//!  - все 16 иконок — единая система: viewBox 0 0 24 24, stroke 2, растущий
//!    currentColor, без явных width/height (размер — через CSS);
//!  - +/mic/lock (док-кнопка записи) — одинаковый bounding box.
//!
//! Минимальная модель DOM (как в components.test.js) — всё создаётся через el().

import test from 'node:test';
import assert from 'node:assert/strict';

import { renderIcon, ICON_IDS } from '../src/components/icons.js';

class TestNode {
  constructor(tag) {
    this.tag = tag;
    this.className = '';
    this.attributes = new Map();
    this.childNodes = [];
    this._text = null;
  }
  get firstChild() {
    return this.childNodes[0] ?? null;
  }
  append(...nodes) {
    for (const node of nodes) {
      if (node) this.childNodes.push(node);
    }
    return this;
  }
  removeChild(child) {
    const i = this.childNodes.indexOf(child);
    if (i !== -1) this.childNodes.splice(i, 1);
    return child;
  }
  setAttribute(name, value) {
    this.attributes.set(name, String(value));
  }
  getAttribute(name) {
    return this.attributes.get(name);
  }
  addEventListener() {}
  removeEventListener() {}
  set textContent(v) {
    this._text = String(v);
    this.childNodes = [];
  }
  get textContent() {
    let out = this._text ?? '';
    for (const child of this.childNodes) out += child.textContent;
    return out;
  }
}

globalThis.document ??= { createElement: (tag) => new TestNode(tag) };

// Собрать все «формы» (descendants) svg — листья с атрибутами stroke/fill.
function shapes(node) {
  const out = [];
  const walk = (n) => {
    for (const child of n.childNodes ?? []) {
      out.push(child);
      walk(child);
    }
  };
  walk(node);
  return out;
}

test('renderIcon(\'mic\'): svg с viewBox 0 0 24 24, currentColor, stroke 2', () => {
  const svg = renderIcon('mic');
  assert.equal(svg.tag, 'svg');
  assert.equal(svg.getAttribute('viewBox'), '0 0 24 24');
  const ms = shapes(svg);
  assert.ok(ms.length >= 2, 'микрофон — корпус и дуга');
  for (const shape of ms) {
    assert.equal(shape.getAttribute('stroke'), 'currentColor');
  }
  const widths = ms.map((s) => s.getAttribute('stroke-width'));
  assert.ok(widths.every((w) => w === '2'), 'толщина линии едина — 2');
});

test('все иконки: viewBox 0 0 24 24, data-icon, aria-hidden, без width/height', () => {
  for (const id of ICON_IDS) {
    const svg = renderIcon(id);
    assert.equal(svg.tag, 'svg', `${id}: tag=svg`);
    assert.equal(svg.getAttribute('viewBox'), '0 0 24 24', `${id}: viewBox`);
    assert.equal(svg.getAttribute('data-icon'), id, `${id}: data-icon`);
    assert.equal(svg.getAttribute('aria-hidden'), 'true', `${id}: aria-hidden`);
    assert.equal(svg.getAttribute('focusable'), 'false', `${id}: focusable`);
    assert.equal(svg.getAttribute('width') ?? null, null, `${id}: без width`);
    assert.equal(svg.getAttribute('height') ?? null, null, `${id}: без height`);
  }
});

test('unknown id — throw с перечислением доступных', () => {
  assert.throws(() => renderIcon('nonsense'), /Неизвестная иконка/);
});

test('title — роль img и aria-label, без aria-hidden', () => {
  const svg = renderIcon('search', { title: 'Поиск' });
  assert.equal(svg.getAttribute('role'), 'img');
  assert.equal(svg.getAttribute('aria-label'), 'Поиск');
  assert.equal(svg.getAttribute('aria-hidden') ?? null, null);
});

test('+/mic/lock (доку) — одинаковый bounding box и цвет', () => {
  const plus = renderIcon('plus');
  const mic = renderIcon('mic');
  const lock = renderIcon('lock');
  for (const [svg, id] of [[plus, 'plus'], [mic, 'mic'], [lock, 'lock']]) {
    assert.equal(svg.getAttribute('viewBox'), '0 0 24 24', `${id}: viewBox`);
    assert.equal(svg.getAttribute('width') ?? null, null);
    assert.equal(svg.getAttribute('height') ?? null, null);
    assert.equal(svg.getAttribute('class') ?? svg.className, 'icon');
    const strokes = shapes(svg).map((s) => s.getAttribute('stroke'));
    assert.ok(strokes.every((s) => s === 'currentColor'));
    const widths = shapes(svg).map((s) => s.getAttribute('stroke-width'));
    assert.ok(widths.every((w) => w === '2'));
  }
});
