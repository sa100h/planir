// Сборка service worker'а PWA (ТЗ §4.2). Генерируется автоматически
// из собранной статики; не редактировать вручную.
//
// Стратегии:
//   * навигация (кабельная страница) — network-first с таймаутом 3 с,
//     фолбэк — кэш /index.html;
//   * /assets/* (бандл), /icons/*, manifest.webmanifest, sw.js — cache-first;
//   * /api/v1/* — НЕ перехватывается (данные не кэшируются);
//   * всё остальное — network с фолбэком на кэш.
//
// Precache-список собирается из собранной статики (dist/) на этапе сборки;
// версия — хеш содержимого списка, инвалидирует SHELL_CACHE при публикации.

import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';

export function collectPrecacheAssets(distDir) {
  const assets = [];
  const walk = (dir, rel) => {
    const entries = readdirSync(dir, { withFileTypes: true })
      .sort((a, b) => a.name.localeCompare(b.name));
    for (const entry of entries) {
      const full = path.join(dir, entry.name);
      const relPath = rel ? `${rel}/${entry.name}` : entry.name;
      if (entry.isDirectory()) {
        walk(full, relPath);
      } else if (relPath !== 'sw.js' && !relPath.endsWith('.map') && !relPath.startsWith('.')) {
        assets.push(`/${relPath}`);
      }
    }
  };
  walk(distDir, '');
  return assets.sort();
}

export function buildVersion(assets) {
  const h = crypto.createHash('sha256');
  for (const a of assets) h.update(a);
  return h.digest('hex').slice(0, 16);
}

// Кэш содержимого каждого ассета (для версии) — чтение фаила. Для
// компактности хэшируем содержимое файла: изменения в dist/ меняют версию.
export function buildVersionFromAssets(assets, distDir) {
  const h = crypto.createHash('sha256');
  h.update(SW_BODY); // схема SW — правки обработчиков (B1) обязаны менять версию
  for (const a of assets) {
    const abs = path.join(distDir, a.replace(/^\//, ''));
    try {
      h.update(readFileSync(abs));
    } catch {
      h.update(a); // файл исчез между сбором и хешированием — хэшируем имя
    }
  }
  return h.digest('hex').slice(0, 16);
}

const SW_BODY = `
const __VERSION__ = __VERSION_PLACEHOLDER__;
const __ASSETS__ = __ASSETS_PLACEHOLDER__;

const SHELL_CACHE = 'planir-shell-' + __VERSION__;
const NAV_TIMEOUT_MS = 3000;

self.addEventListener('install', (event) => {
  event.waitUntil(
    caches.open(SHELL_CACHE)
      .then((cache) => cache.addAll(__ASSETS__))
  );
});

self.addEventListener('activate', (event) => {
  event.waitUntil(
    caches.keys()
      .then((keys) => Promise.all(
        keys
          .filter((k) => k.startsWith('planir-shell-') && k !== SHELL_CACHE)
          .map((k) => caches.delete(k))
      ))
      .then(() => self.clients.claim())
  );
});

self.addEventListener('message', (event) => {
  if (event && event.data && event.data.type === 'SKIP_WAITING') {
    self.skipWaiting();
  }
});

self.addEventListener('fetch', (event) => {
  const request = event.request;
  if (request.method !== 'GET') return;
  const url = new URL(request.url);
  if (url.origin !== self.location.origin) return;
  const pathname = url.pathname;

  // /api/v1/* — данные пользователя, не кэшируем и не перехватываем.
  if (pathname.startsWith('/api/v1/')) return;

  // Навигация: сеть -> кэш /index.html.
  if (request.mode === 'navigate') {
    const timeout = new Promise((_, reject) => {
      setTimeout(() => reject(new Error('navigation timeout')), NAV_TIMEOUT_MS);
    });
    event.respondWith(
      Promise.race([fetch(request), timeout])
        .catch(() => caches.match('/index.html'))
    );
    return;
  }

  // Статика: cache-first.
  if (
    pathname.startsWith('/assets/') ||
    pathname.startsWith('/icons/') ||
    pathname === '/manifest.webmanifest' ||
    pathname === '/sw.js'
  ) {
    event.respondWith(
      caches.match(request).then((cached) => {
        if (cached) return cached;
        return fetch(request).then((res) => {
          if (res && res.ok) {
            const clone = res.clone();
            caches.open(SHELL_CACHE)
              .then((cache) => cache.put(request, clone))
              .catch(() => {});
          }
          return res;
        }).catch(() => caches.match(request));
      })
    );
    return;
  }

  // Всё остальное: сеть, фолбэк — кэш.
  event.respondWith(
    fetch(request).catch(() => caches.match(request))
  );
});
`;

export function buildSw({ version, assets }) {
  return SW_BODY
    .replace('__VERSION_PLACEHOLDER__', JSON.stringify(version))
    .replace('__ASSETS_PLACEHOLDER__', JSON.stringify(assets));
}


