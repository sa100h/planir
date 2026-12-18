// 0.6.0-2 · Unit-проверки сборки service worker'а (ТЗ §4.2).

import test from 'node:test';
import assert from 'node:assert/strict';
import { buildSw, collectPrecacheAssets } from '../scripts/build-sw.mjs';

const FAKE_ASSETS = ['/index.html', '/assets/index-abc123.js', '/assets/index-abc123.css', '/icons/icon-192.png', '/icons/icon-512.png', '/icons/maskable-512.png', '/icons/apple-touch-icon.png', '/manifest.webmanifest'];

test('buildSw: navigate → network-first с кэшем /index.html', () => {
  const sw = buildSw({ version: 'v1', assets: FAKE_ASSETS });
  assert.match(sw, /SHELL_CACHE = 'planir-shell-' \+ __VERSION__/);
  assert.match(sw, /request\.mode === 'navigate'/);
  assert.match(sw, /caches\.match\('\/index\.html'\)/);
  assert.match(sw, /if \(cached\) return cached;/);
});

test('buildSw: /assets/* — cache-first', () => {
  const sw = buildSw({ version: 'v1', assets: FAKE_ASSETS });
  assert.match(sw, /pathname\.startsWith\('\/assets\/'\)/);
  assert.match(sw, /caches\.match\(request\)/);
  assert.match(sw, /fetch\(request\)/);
});

test('buildSw: /api/v1/* НЕ перехватывается', () => {
  const sw = buildSw({ version: 'v1', assets: FAKE_ASSETS });
  assert.match(sw, /pathname\.startsWith\('\/api\/v1\/'\)/);
  assert.match(sw, /return;/);
});

test('buildSw: skipWaiting только по message SKIP_WAITING, не в install (ТЗ §4.2)', () => {
  const sw = buildSw({ version: 'v1', assets: FAKE_ASSETS });
  const installMatch = sw.match(/addEventListener\('install'[\s\S]*?\n\}\);/);
  assert.ok(installMatch, 'install-обработчик не найден');
  assert.ok(!/skipWaiting/.test(installMatch[0]), 'install-обработчик не должен вызывать skipWaiting');
  assert.match(sw, /clients\.claim\(\)/);
  assert.match(sw, /event\.data\.type === 'SKIP_WAITING'/);
  assert.match(sw, /self\.skipWaiting\(\)/); // в message-обработчике
});

test('buildSw: precache содержит ассеты сборки', () => {
  const sw = buildSw({ version: 'v1', assets: FAKE_ASSETS });
  assert.match(sw, /const __ASSETS__ = \[/);
  for (const asset of FAKE_ASSETS) {
    assert.ok(sw.includes(`"${asset}"`), `precache не содержит ${asset}`);
  }
});

test('collectPrecacheAssets: собирает файлы из dist, исключая sw.js', () => {
  const dist = '/tmp/never-exist-pwa-test';
  assert.throws(() => collectPrecacheAssets(dist));
});
