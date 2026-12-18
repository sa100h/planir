// 0.6.0-2 · Unit-проверки мета-тегов web/index.html (ТЗ §4.1).

import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, existsSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const WEB_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

test('index.html: манифест, иконки, theme-color и apple-mobile-web-app-*', () => {
  const file = path.join(WEB_DIR, 'index.html');
  assert.ok(existsSync(file), 'index.html не найден');
  const html = readFileSync(file, 'utf8');

  // В существующем viewport (user-scalable=no + viewport-fit=cover) — сохранить.
  const viewport = html.match(/<meta\s+name="viewport"[^>]*>/i);
  assert.ok(viewport, 'нет meta viewport');
  assert.match(viewport[0], /user-scalable=no/);
  assert.match(viewport[0], /viewport-fit=cover/);
  assert.match(viewport[0], /maximum-scale=1/);
  assert.match(viewport[0], /minimum-scale=1/);

  assert.match(html, /<link\s+rel="manifest"\s+href="\/manifest\.webmanifest"/i);
  assert.match(html, /<link\s+rel="apple-touch-icon"\s+href="\/icons\/apple-touch-icon\.png"/i);
  assert.match(html, /<meta\s+name="theme-color"\s+content="#0f1720"/i);
  assert.match(html, /<meta\s+name="apple-mobile-web-app-capable"\s+content="yes"/i);
  assert.match(html, /<meta\s+name="mobile-web-app-capable"\s+content="yes"/i);
  assert.match(html, /<meta\s+name="apple-mobile-web-app-status-bar-style"\s+content="black-translucent"/i);
  assert.match(html, /<meta\s+name="apple-mobile-web-app-title"\s+content="Планир"/i);
  assert.match(html, /<title>Планир<\/title>/i);

  // Манифест и apple-touch-icon — в public/ (Vite скопирует в dist).
  assert.ok(existsSync(path.join(WEB_DIR, 'public', 'manifest.webmanifest')));
  assert.ok(existsSync(path.join(WEB_DIR, 'public', 'icons', 'apple-touch-icon.png')));
});
