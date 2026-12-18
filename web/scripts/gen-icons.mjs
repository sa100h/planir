#!/usr/bin/env node
// Генерация PNG-иконок PWA (ТЗ §4.1) — без внешних зависимостей.
// Рисует буква «П» (цир. П) на тёмном фоне: тёмный фон (#0f1720), буква светлая
// (#6ee7b7), округленные углы для стандартных иконок (maskable — без углов и с
// меньшим отступом, apple-touch-icon — плотный квадрат).
//
// Запуск: node scripts/gen-icons.mjs (из web/).

import { deflateSync } from 'node:zlib';
import { writeFileSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = join(fileURLToPath(import.meta.url), '..', '..');
const OUT_DIR = join(ROOT, 'public', 'icons');

// ── PNG-энкодер (RGB-24/RGBA-32) ────────────────────────────────────────────

const CRC_TABLE = new Int32Array(256);
for (let i = 0; i < 256; i += 1) {
  let c = i;
  for (let k = 0; k < 8; k += 1) {
    c = (c & 1) ? (0xedb88320 ^ (c >>> 1)) : (c >>> 1);
  }
  CRC_TABLE[i] = c;
}

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i += 1) {
    c = CRC_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

function chunk(type, data) {
  const out = Buffer.alloc(12 + data.length);
  out.writeUInt32BE(data.length, 0);
  out.write(type, 4, 'ascii');
  data.copy(out, 8);
  out.writeUInt32BE(crc32(out.subarray(4, 8 + data.length)), 8 + data.length);
  return out;
}

function encodePng(width, height, rgba) {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 6; // color type RGBA
  ihdr[10] = 0;
  ihdr[11] = 0;
  ihdr[12] = 0;

  const raw = Buffer.alloc((width * 4 + 1) * height);
  for (let y = 0; y < height; y += 1) {
    raw[y * (width * 4 + 1)] = 0; // filter none
    rgba.copy(raw, y * (width * 4 + 1) + 1, y * width * 4, (y + 1) * width * 4);
  }
  const idat = deflateSync(raw, { level: 9 });

  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr),
    chunk('IDAT', idat),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

// ── Растр ─────────────────────────────────────────────────────────────────

// Фон — тёплая тёмная подложка; буква — светлая (mint).
const BG = [15, 23, 32];
const FG = [110, 231, 183];

function roundedRectAlpha(x, y, w, h, r) {
  // х у 4 радиусных угла; вне rounded-rect — 0 (для обычных иконок)
  const cx = x < r ? r : x > w - r ? w - r : x;
  const cy = y < r ? r : y > h - r ? h - r : y;
  const dx = x - cx;
  const dy = y - cy;
  return dx * dx + dy * dy <= r * r ? 1 : 0;
}

function letterPe(x, y, size, scale, centered) {
  // «П» — две стойки и верхняя перемычка. Все координаты нормализуются в 0..1.
  const s = scale; // 0..1 доля квадрата — размер буквы
  const x0 = centered ? (1 - s) / 2 : 0.28;
  const y0 = centered ? (1 - s) / 2 : 0.24;
  const x1 = centered ? (1 + s) / 2 : 0.72;
  const y1 = centered ? (1 + s) / 2 : 0.76;
  const stemW = (x1 - x0) * 0.18;
  const barH = (y1 - y0) * 0.24;
  const px = x / size;
  const py = y / size;
  const leftStem = px >= x0 && px <= x0 + stemW && py >= y0 && py <= y1;
  const rightStem = px >= x1 - stemW && px <= x1 && py >= y0 && py <= y1;
  const bar = px >= x0 && px <= x1 && py >= y0 && py <= y0 + barH;
  return (leftStem || rightStem || bar) ? 1 : 0;
}

function renderIcon({ size, radiusRatio, scale, bgOpaque, fgAlpha }) {
  const rgba = Buffer.alloc(size * size * 4);
  const radius = Math.round(size * radiusRatio);
  for (let y = 0; y < size; y += 1) {
    for (let x = 0; x < size; x += 1) {
      const i = (y * size + x) * 4;
      let alpha = 255;
      if (!bgOpaque) {
        // Острые углы: прозрачная подложка по радиусу.
        alpha = roundedRectAlpha(x, y, size, size, radius) ? 255 : 0;
      }
      const letter = letterPe(x, y, size, scale, true);
      if (letter) {
        rgba[i] = FG[0];
        rgba[i + 1] = FG[1];
        rgba[i + 2] = FG[2];
      } else {
        rgba[i] = BG[0];
        rgba[i + 1] = BG[1];
        rgba[i + 2] = BG[2];
      }
      rgba[i + 3] = alpha * (letter ? fgAlpha : 1);
    }
  }
  return encodePng(size, size, rgba);
}

// ── Сборка ─────────────────────────────────────────────────────────────────

mkdirSync(OUT_DIR, { recursive: true });

const specs = [
  { name: 'icon-192.png', size: 192, radiusRatio: 0.225, scale: 0.46 },
  { name: 'icon-512.png', size: 512, radiusRatio: 0.225, scale: 0.46 },
  // maskable: без углов, без прозрачности, буква в «safe zone» (80%)
  { name: 'maskable-512.png', size: 512, radiusRatio: 0, scale: 0.36, bgOpaque: true },
  // apple-touch-icon: 180×180, плотный квадрат
  { name: 'apple-touch-icon.png', size: 180, radiusRatio: 0, scale: 0.42, bgOpaque: true },
];

for (const spec of specs) {
  const png = renderIcon({ size: spec.size, radiusRatio: spec.radiusRatio, scale: spec.scale, bgOpaque: spec.bgOpaque, fgAlpha: 1 });
  writeFileSync(join(OUT_DIR, spec.name), png);
  console.log(`${spec.name}: ${spec.size}x${spec.size}, ${png.length} байт`);
}
