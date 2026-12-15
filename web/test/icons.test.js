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

// --- 0.4.4: доработка «огонёк»/«песочные часы» и цвет стрелки P2 ----------------

test('flame и hourglass — проработанные чертежи: stroke 2, currentColor, без заливки', () => {
  for (const id of ['flame', 'hourglass']) {
    const svg = renderIcon(id);
    const shapesList = shapes(svg);
    assert.ok(shapesList.length >= 1, `${id}: есть формы`);
    for (const shape of shapesList) {
      assert.equal(shape.getAttribute('stroke'), 'currentColor', `${id}: stroke currentColor`);
      assert.equal(shape.getAttribute('stroke-width'), '2', `${id}: stroke-width 2`);
      assert.equal(shape.getAttribute('fill'), 'none', `${id}: заливка отключена`);
    }
  }
});

test('hourglass — 4 чертежа: верхняя/нижняя планка, левая и правая воронки', () => {
  const svg = renderIcon('hourglass');
  const shapesList = shapes(svg);
  assert.equal(shapesList.length, 4);
});

test('P2 (arrow-up) — синяя, через токен var(--p2), не зелёный hex', () => {
  return import('../src/components/filters.js').then(({ FILTERS }) => {
    const p2 = FILTERS.find((f) => f.id === '2');
    assert.ok(p2, 'фильтр P2 существует');
    assert.equal(p2.icon, 'arrow-up');
    assert.equal(p2.blue, true, 'P2 — синий флаг');
    assert.equal('green' in p2, false, 'зелёного флага нет');
  });
});

test('chip-ico-blue — класс синей стрелки, ведёт к токену --p2, без хардкода hex', async () => {
  const fs = await import('node:fs');
  const path = await import('node:path');
  const css = fs.readFileSync(new URL('../src/styles.css', import.meta.url), 'utf8');
  const m = css.match(/\.chip-ico-blue\s*\{[^}]*\}/);
  assert.ok(m, 'есть правило .chip-ico-blue');
  assert.match(m[0], /var\(--p2\)/, 'цвет через var(--p2)');
  assert.doesNotMatch(m[0], /#[0-9a-fA-F]{3,6}/, 'нет hex в .chip-ico-blue');
  assert.doesNotMatch(css, /#3fb950/, 'старый зелёный hex отсутствует');
  assert.doesNotMatch(css, /chip-ico-green/, 'старый класс chip-ico-green отсутствует');
});

test('все иконки набора — по-прежнему stroke 2 и currentColor', () => {
  for (const id of ICON_IDS) {
    const svg = renderIcon(id);
    for (const shape of shapes(svg)) {
      assert.equal(shape.getAttribute('stroke'), 'currentColor', `${id}`);
      assert.equal(shape.getAttribute('stroke-width'), '2', `${id}`);
    }
  }
});
