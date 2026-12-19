// 0.6.0-2 · Unit-проверки manifest.webmanifest и PNG-иконок (ТЗ §4.1).

import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, existsSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const WEB_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const PUBLIC_DIR = path.join(WEB_DIR, 'public');

const PNG_SIGNATURE = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

function pngSize(file) {
  const buf = readFileSync(file);
  assert.ok(buf.subarray(0, 8).equals(PNG_SIGNATURE), `${file}: нет PNG-сигнатуры`);
  assert.equal(buf.readUInt32BE(8), 13, `${file}: первая chunk length не равна IHDR (13)`);
  assert.equal(buf.toString('ascii', 12, 16), 'IHDR', `${file}: первый chunk не IHDR`);
  const width = buf.readUInt32BE(16);
  const height = buf.readUInt32BE(20);
  return { width, height };
}

test('manifest.webmanifest: обязательные поля из §4.1', () => {
  const file = path.join(PUBLIC_DIR, 'manifest.webmanifest');
  assert.ok(existsSync(file), 'manifest.webmanifest не найден');
  const manifest = JSON.parse(readFileSync(file, 'utf8'));

  assert.equal(manifest.name, 'Планир');
  assert.equal(manifest.short_name, 'Планир');
  assert.equal(manifest.start_url, '/');
  assert.equal(manifest.scope, '/');
  assert.equal(manifest.display, 'standalone');
  assert.equal(manifest.orientation, 'portrait');
  assert.equal(manifest.background_color, '#0f1720');
  assert.equal(manifest.theme_color, '#0f1720');
  assert.ok(Array.isArray(manifest.icons) && manifest.icons.length >= 3, 'нужны 3 иконки');

  const bySize = new Map(manifest.icons.map((i) => [i.sizes, i]));
  assert.ok(bySize.has('192x192'), 'нет иконки 192x192');
  assert.ok(bySize.has('512x512'), 'нет иконки 512x512');
  const maskable = manifest.icons.find((i) => i.purpose === 'maskable');
  assert.ok(maskable, 'нет иконки с purpose=maskable');
  assert.equal(maskable.sizes, '512x512');
});

test('PNG-иконки существуют, имеют сигнатуру и точные размеры', () => {
  const expected = [
    ['icons/icon-192.png', 192, 192],
    ['icons/icon-512.png', 512, 512],
    ['icons/maskable-512.png', 512, 512],
    ['icons/apple-touch-icon.png', 180, 180],
  ];
  for (const [relative, w, h] of expected) {
    const file = path.join(PUBLIC_DIR, relative);
    assert.ok(existsSync(file), `${relative} не найден`);
    const { width, height } = pngSize(file);
    assert.equal(width, w, `${relative}: ширина`);
    assert.equal(height, h, `${relative}: высота`);
  }
});

test('иконки манифеста отдают файлы, которые реально отдаёт собранная статика', () => {
  const manifest = JSON.parse(readFileSync(path.join(PUBLIC_DIR, 'manifest.webmanifest'), 'utf8'));
  for (const icon of manifest.icons) {
    const file = path.join(PUBLIC_DIR, icon.src.replace(/^\//, ''));
    assert.ok(existsSync(file), `иконка ${icon.src} из манифеста не найдена в public/`);
  }
});
