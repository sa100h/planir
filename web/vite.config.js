// Конфигурация сборки Mini App «Планир» (P7-T1).
//
// Что здесь решается и почему:
//
//  * `base: './'` — статика собирается с относительными путями: Mini App может
//    жить и на своём домене, и в подкаталоге. Домен выбирается в P9-T1, пересборка
//    из-за этого не нужна.
//
//  * CSP отдаётся **заголовком**, а не `<meta>`: заголовок нельзя потерять при
//    инлайне, он покрывает весь документ, включая статику. Политика одна и та же
//    для `dev`, `preview` и прод-хостинга; текст политики с обоснованием —
//    в `web/CSP.md`, и он должен совпадать со значением `CSP` ниже.
//
//  * В `script-src` нет `'unsafe-inline'` (ТЗ: «No inline scripts»), а tma.js
//    **не подключается с CDN** — он часть сборки, поэтому `'self'` достаточно и
//    внешних origin в политике нет вовсе (ТЗ перечисляет `<tma.js>` и `<api>` как
//    источники; при сборке Vite и проксировании dev-API они свои).
//
//  * `frame-ancestors` разрешает фрейминг только Telegram: Mini App по определению
//    открывается внутри web-клиента Telegram, а посторонние сайты встраивать её
//    не должны (иначе clickjacking).
//
//  * `/api` в dev и preview проксируется на локальный API: клиент ходит на свой
//    origin, CORS не нужен, `connect-src 'self'` остаётся честным, а initData не
//    уходит на сторонний домен.

import { defineConfig } from 'vite';
import { readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { buildSw, collectPrecacheAssets, buildVersionFromAssets } from './scripts/build-sw.mjs';

/**
 * Прочитать версию пакета из ../Cargo.toml, чтобы автоконтекст Mini App
 * всегда совпадал с версией релиза без ручного дублирования.
 */
function readCargoVersion() {
  try {
    const raw = readFileSync(new URL('../Cargo.toml', import.meta.url), 'utf8');
    const m = raw.match(/^\s*version\s*=\s*"([^"]+)"/m);
    if (m) return m[1];
  } catch {
    // в изолированном контексте без Cargo.toml — безопасный фолбэк
  }
  return '0.0.0';
}

const APP_VERSION = readCargoVersion();

/**
 * Плагин PWA-оболочки (0.6.0-2): после сборки генерирует dist/sw.js.
 *
 * Precache-список (обложка + все ассеты сборки) собирается здесь, на этапе
 * сборки; версия-хеш входит в имя кэша, поэтому публикация новой версии
 * инвалидирует старый кэш. Сама схема sw.js — в scripts/build-sw.mjs.
 */
function pwaPlugin() {
  let outDir = 'dist';
  return {
    name: 'planir-pwa-shell',
    apply: 'build',
    configResolved(config) {
      outDir = typeof config.build?.outDir === 'string' ? config.build.outDir : 'dist';
    },
    closeBundle() {
      const dist = path.resolve(outDir);
      let assets;
      try {
        assets = collectPrecacheAssets(dist);
      } catch {
        // dist ещё не создан — тихий пропуск, сборка не падает.
        return;
      }
      if (assets.length === 0) return;
      const version = buildVersionFromAssets(assets, dist);
      const out = path.join(dist, 'sw.js');
      writeFileSync(out, buildSw({ version, assets }));
      console.log(`[pwa] sw.js: ${assets.length} ассетов, версия ${version}`);
    },
  };
}

/** Адрес dev-API: сервер «Планир» слушает loopback на 8080 (`PORT` в `.env`). */
const DEV_API = process.env.PLANNIR_DEV_API ?? 'http://127.0.0.1:8080';

/**
 * Политика безопасности содержимого (CSP) — единственный источник правды.
 *
 * Копия с обоснованием лежит в `web/CSP.md`; при правке менять обе точки.
 */
export const CSP = [
  "default-src 'self'",
  "script-src 'self'",
  // ТЗ разрешает 'unsafe-inline' для стилей: Vite вставляет <style> в dev-режиме,
  // а инлайновые style="…" встречаются в разметке Telegram-клиента.
  "style-src 'self' 'unsafe-inline'",
  "img-src 'self' data:",
  "font-src 'self'",
  "connect-src 'self'",
  "object-src 'none'",
  "base-uri 'none'",
  "form-action 'none'",
  "worker-src 'self'",
  "manifest-src 'self'",
  "frame-ancestors 'self' https://web.telegram.org https://*.telegram.org",
].join('; ');

/** Заголовки, которые обязана отдать площадка (CSP + гигиена). */
export const SECURITY_HEADERS = {
  'Content-Security-Policy': CSP,
  'X-Content-Type-Options': 'nosniff',
  'Referrer-Policy': 'no-referrer',
  // Микрофон понадобится экрану голосового ввода (P7-T3); остальное не нужно.
  'Permissions-Policy': 'microphone=(self), camera=(), geolocation=()',
};

/** Общая часть dev-сервера, preview-сервера и прокси на dev-API. */
const shared = {
  headers: SECURITY_HEADERS,
  proxy: {
    '/api': {
      target: DEV_API,
      changeOrigin: false,
    },
  },
};

export default defineConfig({
  plugins: [pwaPlugin()],
  base: './',
  define: {
    __APP_VERSION__: JSON.stringify(APP_VERSION),
  },
  server: {
    // Только loopback: dev-сервер не должен светиться в локальную сеть.
    host: '127.0.0.1',
    port: 5173,
    strictPort: true,
    ...shared,
  },
  preview: {
    host: '127.0.0.1',
    port: 4173,
    strictPort: true,
    ...shared,
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    // Исходники в статику не отдаём: их чтение ничего не добавляет, а размер растёт.
    sourcemap: false,
    target: 'es2022',
  },
});
