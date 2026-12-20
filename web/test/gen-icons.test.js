//! Юнит-тесты скрипта web/scripts/gen-icons.mjs (ТЗ §3.3.2, P-06).
//!
//! Покрываем:
//! - roundtrip encodePng → parsePng (ширина, высота, RGBA-пиксели);
//! - resizeRGBA: уменьшение 4×4 → 2×2 с прозрачными углами — углы остаются
//!   прозрачными (без светлой каймы);
//! - flattenOntoBackground: полупрозрачный и прозрачный пиксели поверх #17181d
//!   дают непрозрачный alpha=255.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  parsePng,
  encodePng,
  resizeRGBA,
  flattenOntoBackground,
} from '../scripts/gen-icons.mjs';

function makeRGBA(width, height, fn) {
  const rgba = Buffer.alloc(width * height * 4);
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const i = (y * width + x) * 4;
      const [r, g, b, a] = fn(x, y);
      rgba[i] = r; rgba[i + 1] = g; rgba[i + 2] = b; rgba[i + 3] = a;
    }
  }
  return rgba;
}

test('roundtrip encodePng → parsePng: размеры и пиксели совпадают', () => {
  const w = 3, h = 2;
  const rgba = makeRGBA(w, h, (x, y) => [x * 80, y * 120, 200, 255]);
  const png = encodePng(w, h, rgba);
  const parsed = parsePng(png);
  assert.equal(parsed.width, w);
  assert.equal(parsed.height, h);
  assert.ok(parsed.rgba.equals(rgba), 'RGBA-пиксели должны совпасть побайтово');
});

test('roundtrip на 1×1 с прозрачным пикселем', () => {
  const rgba = Buffer.from([10, 20, 30, 0]);
  const parsed = parsePng(encodePng(1, 1, rgba));
  assert.equal(parsed.width, 1);
  assert.equal(parsed.height, 1);
  assert.ok(parsed.rgba.equals(rgba));
});

test('resizeRGBA 4×4 → 2×2: прозрачные углы — альфа снижена, цвет не подмешан светлым', () => {
  // 4×4 RGBA: 4 угла полностью прозрачные, всё остальное — непрозрачный белый.
  const rgba = makeRGBA(4, 4, (x, y) => {
    const corner = (x === 0 || x === 3) && (y === 0 || y === 3);
    if (corner) return [0, 0, 0, 0];
    return [255, 255, 255, 255];
  });
  const out = resizeRGBA({ width: 4, height: 4, rgba }, 2, 2);
  // Каждый выходной угол сэмплирует 2×2 исходную область с одним прозрачным
  // corner-пикселем: альфа снижена (3/4), RGB — чисто белый (без подмешивания
  // чёрного RGB прозрачного угла → никакой светлой/серой каймы).
  for (const [x, y] of [[0, 0], [1, 0], [0, 1], [1, 1]]) {
    const i = (y * 2 + x) * 4;
    assert.ok(out[i + 3] > 0 && out[i + 3] < 255,
      `угол (${x},${y}) должен иметь сниженную альфу, пришло ${out[i + 3]}`);
    assert.ok(out[i] > 200 && out[i + 1] > 200 && out[i + 2] > 200,
      `угол (${x},${y}) должен держать RGB непрозрачного белого (нет тёмной/серой каймы), пришло ${out[i]},${out[i + 1]},${out[i + 2]}`);
  }
});

test('resizeRGBA: сплошной прозрачный квадрат → сплошная прозрачность (без света)', () => {
  const rgba = makeRGBA(4, 4, () => [0, 0, 0, 0]);
  const out = resizeRGBA({ width: 4, height: 4, rgba }, 2, 2);
  for (let i = 0; i < out.length; i += 4) {
    assert.equal(out[i + 3], 0);
    assert.equal(out[i], 0);
    assert.equal(out[i + 1], 0);
    assert.equal(out[i + 2], 0);
  }
});

test('resizeRGBA: непрозрачный сплошной квадрат → непрозрачный', () => {
  const rgba = makeRGBA(4, 4, () => [200, 100, 50, 255]);
  const out = resizeRGBA({ width: 4, height: 4, rgba }, 2, 2);
  for (let i = 0; i < out.length; i += 4) {
    assert.equal(out[i + 3], 255);
    assert.equal(out[i], 200);
    assert.equal(out[i + 1], 100);
    assert.equal(out[i + 2], 50);
  }
});

test('flattenOntoBackground: полупрозрачный и прозрачный пиксели → alpha=255 поверх #17181d', () => {
  const rgba = Buffer.from([
    200, 100, 50, 128,   // полупрозрачный
    0, 0, 0, 0,         // прозрачный
    17, 24, 29, 255,    // непрозрачный фон-подобный
  ]);
  const out = flattenOntoBackground(rgba);
  assert.equal(out[3], 255, 'полупрозрачный пиксель → alpha 255');
  assert.equal(out[7], 255, 'прозрачный пиксель → alpha 255');
  assert.equal(out[11], 255, 'непрозрачный пиксель → alpha 255');
  // прозрачный пиксель: фон #17181d = (23, 24, 29)
  assert.equal(out[4], 23);
  assert.equal(out[5], 24);
  assert.equal(out[6], 29);
  // полупрозрачный: 200*0.5 + 23*0.5 ≈ 112 (round(200 + (23-200)*0.5) = round(111.5) = 112)
  assert.ok(out[0] > 100 && out[0] < 130, `полупрозрачный RGB: ${out[0]}`);
  // непрозрачный пиксель: фон не влияет
  assert.equal(out[8], 17);
  assert.equal(out[9], 24);
  assert.equal(out[10], 29);
});
