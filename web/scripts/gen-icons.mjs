#!/usr/bin/env node
// Генерация PNG-иконок PWA (ТЗ §4.1) — без внешних зависимостей.
// Иконка — ассет пользователя: web/assets/app-icon-cropped.png (792×792 RGBA,
// прозрачные скруглённые углы). Скрипт только масштабирует его
// (PNG-декодер на встроенном node:zlib inflateSync + un-filter, без npm-зависимостей)
// и собирает 4 иконки:
//   icon-192.png / icon-512.png — даунскейл с альфой (прозрачные углы сохраняются);
//   maskable-512.png — 512×512, непрозрачный: под прозрачные углы подложен #17181d;
//   apple-touch-icon.png — 180×180, непрозрачный: фон #17181d.
// Ресайз — билинейный с premultiplied alpha (без светлой каймы на углах).
//
// Запуск: node scripts/gen-icons.mjs (из web/).

import { deflateSync, inflateSync } from 'node:zlib';
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const ROOT = join(fileURLToPath(import.meta.url), '..', '..');
const ASSET = join(ROOT, 'assets', 'app-icon-cropped.png');
const OUT_DIR = join(ROOT, 'public', 'icons');
const BG_OPAQUE = [0x17, 0x18, 0x1d]; // #17181d — фон под прозрачными углами

// ── PNG-декодер (8-bit RGBA, non-interlaced) ────────────────────────────────

export function parsePng(buf) {
  const sig = buf.subarray(0, 8);
  if (!sig.equals(Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]))) {
    throw new Error('not a PNG');
  }
  let offset = 8;
  let width, height, bitDepth, colorType;
  const idat = [];
  while (offset < buf.length) {
    const len = buf.readUInt32BE(offset);
    const type = buf.toString('ascii', offset + 4, offset + 8);
    const data = buf.subarray(offset + 8, offset + 8 + len);
    if (type === 'IHDR') {
      width = data.readUInt32BE(0);
      height = data.readUInt32BE(4);
      bitDepth = data[8];
      colorType = data[9];
      if (bitDepth !== 8 || colorType !== 6) {
        throw new Error(`unsupported PNG: bitDepth=${bitDepth} colorType=${colorType}`);
      }
    } else if (type === 'IDAT') {
      idat.push(data);
    } else if (type === 'IEND') {
      break;
    }
    offset += 12 + len;
  }
  if (!width || !height) throw new Error('IHDR not found');
  const raw = inflateSync(Buffer.concat(idat));
  const bpp = 4; // RGBA
  const stride = width * bpp;
  const out = Buffer.alloc(height * stride);
  let pos = 0;
  for (let y = 0; y < height; y += 1) {
    const filter = raw[pos];
    pos += 1;
    const row = raw.subarray(pos, pos + stride);
    pos += stride;
    const prev = y > 0 ? out.subarray((y - 1) * stride, y * stride) : null;
    const cur = out.subarray(y * stride, (y + 1) * stride);
    for (let x = 0; x < stride; x += 1) {
      const a = x >= bpp ? cur[x - bpp] : 0;
      const b = prev ? prev[x] : 0;
      const c = x >= bpp && prev ? prev[x - bpp] : 0;
      let v;
      if (filter === 0) v = row[x];
      else if (filter === 1) v = (row[x] + a) & 0xff;
      else if (filter === 2) v = (row[x] + b) & 0xff;
      else if (filter === 3) v = (row[x] + ((a + b) >> 1)) & 0xff;
      else if (filter === 4) {
        const p = a + b - c;
        const pa = Math.abs(p - a);
        const pb = Math.abs(p - b);
        const pc = Math.abs(p - c);
        v = (row[x] + (pa <= pb && pa <= pc ? a : pb <= pc ? b : c)) & 0xff;
      } else {
        throw new Error(`unknown PNG filter ${filter}`);
      }
      cur[x] = v;
    }
  }
  return { width, height, rgba: out };
}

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

export function encodePng(width, height, rgba) {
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

// ── Ресайз с premultiplied alpha (билинейный) ───────────────────────────────

export function resizeRGBA(src, dstW, dstH) {
  const { width: sw, height: sh, rgba: s } = src;
  const out = Buffer.alloc(dstW * dstH * 4);
  const scaleX = sw / dstW;
  const scaleY = sh / dstH;
  for (let y = 0; y < dstH; y += 1) {
    const sy = (y + 0.5) * scaleY - 0.5;
    const y0 = Math.floor(sy);
    const y1 = Math.min(y0 + 1, sh - 1);
    const fy = sy - y0;
    for (let x = 0; x < dstW; x += 1) {
      const sx = (x + 0.5) * scaleX - 0.5;
      const x0 = Math.floor(sx);
      const x1 = Math.min(x0 + 1, sw - 1);
      const fx = sx - x0;
      let pr = 0, pg = 0, pb = 0, pa = 0;
      for (const [cx, w] of [[x0, 1 - fx], [x1, fx]]) {
        for (const [cy, h] of [[y0, 1 - fy], [y1, fy]]) {
          const i = (cy * sw + cx) * 4;
          const a = s[i + 3] / 255;
          const weight = w * h;
          pr += (s[i] / 255) * a * weight;
          pg += (s[i + 1] / 255) * a * weight;
          pb += (s[i + 2] / 255) * a * weight;
          pa += a * weight;
        }
      }
      const i = (y * dstW + x) * 4;
      const alpha = Math.max(0, Math.min(1, pa));
      if (alpha > 0.0001) {
        out[i] = Math.round(Math.max(0, Math.min(1, pr / alpha)) * 255);
        out[i + 1] = Math.round(Math.max(0, Math.min(1, pg / alpha)) * 255);
        out[i + 2] = Math.round(Math.max(0, Math.min(1, pb / alpha)) * 255);
      } else {
        out[i] = 0;
        out[i + 1] = 0;
        out[i + 2] = 0;
      }
      out[i + 3] = Math.round(alpha * 255);
    }
  }
  return out;
}

// Подложить opaque фон #17181d под прозрачные пиксели (maskable / apple-touch).
export function flattenOntoBackground(rgba) {
  const out = Buffer.alloc(rgba.length);
  for (let i = 0; i < rgba.length; i += 4) {
    const a = rgba[i + 3] / 255;
    out[i] = Math.round(rgba[i] + (BG_OPAQUE[0] - rgba[i]) * (1 - a));
    out[i + 1] = Math.round(rgba[i + 1] + (BG_OPAQUE[1] - rgba[i + 1]) * (1 - a));
    out[i + 2] = Math.round(rgba[i + 2] + (BG_OPAQUE[2] - rgba[i + 2]) * (1 - a));
    out[i + 3] = 255;
  }
  return out;
}

// ── Сборка ─────────────────────────────────────────────────────────────────

const isMain = process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href;

if (isMain) {
  mkdirSync(OUT_DIR, { recursive: true });

const src = parsePng(readFileSync(ASSET));
console.log(`source: ${src.width}x${src.height} RGBA`);

const specs = [
  // Обычные иконки — даунскейл с альфой (прозрачные углы сохраняются)
  { name: 'icon-192.png', size: 192, flatten: false },
  { name: 'icon-512.png', size: 512, flatten: false },
  // maskable — полный квадрат, непрозрачный (фон под прозрачными углами)
  { name: 'maskable-512.png', size: 512, flatten: true },
  // apple-touch-icon — непрозрачный, плотный квадрат
  { name: 'apple-touch-icon.png', size: 180, flatten: true },
];

for (const spec of specs) {
  let rgba = resizeRGBA(src, spec.size, spec.size);
  if (spec.flatten) rgba = flattenOntoBackground(rgba);
  const png = encodePng(spec.size, spec.size, rgba);
  writeFileSync(join(OUT_DIR, spec.name), png);
  console.log(`${spec.name}: ${spec.size}x${spec.size}, ${png.length} байт`);
}
}
