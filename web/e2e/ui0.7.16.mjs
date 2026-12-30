//! e2e: свайп-обновление списка в PWA (0.7.16 · t_17255aae).
//!
//! Проверки: (1) touch-свайп вниз наверху → повторный GET /api/v1/tasks;
//! (2) на прокрученном списке → запроса нет; (3) свайп вверх → запроса нет;
//! (4) недотянутый свайп (deltaY < порога) → запроса нет.
//!
//! Моки: HTTP-сервер (dist + мок /api/v1/*) + CDP Input.dispatchTouchEvent (hasTouch: true).

import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const WEB_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const DIST_DIR = path.join(WEB_DIR, 'dist');
const todayIso = new Date().toISOString().slice(0, 10);
const tomorrowIso = new Date(Date.now() + 86400000).toISOString().slice(0, 10);

const MOCK_TASKS = [
  { id: 't-1', title: 'Подготовить презентацию', status: 'active', priority: 1, dueAt: `${todayIso}T18:00:00`, dueHasTime: true, tags: ['work'] },
  { id: 't-2', title: 'Зарегистрировать демо', status: 'active', priority: 2, dueAt: tomorrowIso, tags: [] },
  { id: 't-3', title: 'Закрыть тикет поддержки', status: 'done', priority: 3, dueAt: null, tags: ['ops'] },
  { id: 't-4', title: 'Обновить документацию проекта', status: 'active', priority: 2, dueAt: tomorrowIso, tags: ['docs'] },
  { id: 't-5', title: 'Провести код-ревью', status: 'active', priority: 1, dueAt: `${todayIso}T16:00:00`, dueHasTime: true, tags: ['review'] },
  { id: 't-6', title: 'Настроить CI/CD pipeline', status: 'active', priority: 3, dueAt: tomorrowIso, tags: ['devops'] },
  { id: 't-7', title: 'Оптимизировать запросы к БД', status: 'active', priority: 2, dueAt: null, tags: ['perf'] },
  { id: 't-8', title: 'Добавить интеграционные тесты', status: 'active', priority: 2, dueAt: tomorrowIso, tags: ['test'] },
];

const MOCK_PROFILE = { id: 'u1', tgUserId: 42, firstName: 'E2E', consentAt: '2026-01-01T00:00:00Z', crossBorderConsentAt: null, reminderOffsetMin: 30, notifyEnabled: true, tzOffsetMinutes: 0 };
const INIT_DATA = `auth_date=${Math.floor(Date.now() / 1000)}&hash=e2e-placeholder-hash&signature=e2e-placeholder-signature`;
const MIME = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript; charset=utf-8', '.css': 'text/css; charset=utf-8', '.svg': 'image/svg+xml', '.png': 'image/png', '.ico': 'image/x-icon', '.json': 'application/json', '.webmanifest': 'application/manifest+json' };

async function serveStatic(req, res) {
  const url = new URL(req.url, 'http://127.0.0.1');
  let p = decodeURIComponent(url.pathname);
  if (p === '/' || p === '') p = '/index.html';
  if (p === '/favicon.ico') { res.writeHead(204); res.end(); return; }
  const file = path.join(DIST_DIR, p.replace(/^[/\\]+/, ''));
  if (!file.startsWith(DIST_DIR)) { res.writeHead(403); res.end('forbidden'); return; }
  let data;
  try { data = await readFile(file); } catch { res.writeHead(404); res.end('not found'); return; }
  res.writeHead(200, { 'Content-Type': MIME[path.extname(file)] ?? 'application/octet-stream' });
  res.end(data);
}

function apiHandler(req, res) {
  const url = new URL(req.url, 'http://127.0.0.1');
  const p = decodeURIComponent(url.pathname);
  const json = (code, body) => { res.writeHead(code, { 'Content-Type': 'application/json; charset=utf-8', 'Content-Length': Buffer.byteLength(JSON.stringify(body)) }); res.end(JSON.stringify(body)); };
  if (req.method === 'POST' && p === '/api/v1/auth/whoami') return json(200, MOCK_PROFILE);
  if (req.method === 'GET' && p === '/api/v1/tasks') return json(200, { tasks: MOCK_TASKS, hasMore: false, cursor: null });
  if (req.method === 'GET' && p === '/api/v1/me') return json(200, MOCK_PROFILE);
  if (req.method === 'GET' && p === '/api/v1/tasks/counts') return json(200, { all: 3, done: 1, p0: 0, p1: 1, p2: 1, p3: 1 });
  if (req.method === 'GET' && p === '/api/v1/categories') return json(200, []);
  if (req.method === 'GET' && p === '/api/v1/priorities') return json(200, { priorities: [{ id: 'axis-0', name: 'срочно', negativeName: 'не срочно', position: 0, isActive: true }, { id: 'axis-1', name: 'важно', negativeName: 'не важно', position: 1, isActive: true }] });
  if (req.method === 'GET' && p === '/api/v1/calendars') return json(200, []);
  if (req.method === 'GET' && p === '/api/v1/auth/pwa/devices') return json(200, { devices: [] });
  return json(404, { error: { code: 'not_found', message: p } });
}

const server = createServer((req, res) => { if (req.url.startsWith('/api/v1/')) return apiHandler(req, res); return serveStatic(req, res); });
await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
const port = server.address().port;
const url = `http://127.0.0.1:${port}/?tgWebAppPlatform=tdesktop&tgWebAppVersion=6.0&tgWebAppData=${encodeURIComponent(INIT_DATA)}`;

const browser = await chromium.launch({ headless: true, args: ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream', '--no-sandbox'] });
const context = await browser.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 3, isMobile: true, hasTouch: true });
const page = await context.newPage();
// Заглушка Telegram-окружения: SDK (@tma.js/sdk) при init() публикует события через
// TelegramWebviewProxy.postEvent, иначе бросает UnknownEnvError.
await page.addInitScript(() => { window.TelegramWebviewProxy = { postEvent: () => {} }; });
await page.goto(url, { waitUntil: 'domcontentloaded', timeout: 30000 });
await page.waitForSelector('.task-item', { timeout: 15000 });

// Считаем запросы к /api/v1/tasks.
let requests = 0;
page.on('request', (req) => { if (req.url().includes('/api/v1/tasks')) requests++; });

const cdp = await context.newCDPSession(page);

// Проверка 1: свайп вниз наверху (scrollY = 0) → refresh.
await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: 195, y: 200, id: 1 }] });
await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: 195, y: 280, id: 1 }] }); // deltaY = 80 > threshold 60
await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [{ x: 195, y: 280, id: 1 }] });
await page.waitForTimeout(500);
assert.ok(requests >= 2, `ожидалось ≥2 запроса к /api/v1/tasks после свайпа наверху, получено ${requests}`);
requests = 0;

// Проверка 2: прокручиваем документ, свайп вниз → запросов нет.
await page.evaluate(() => window.scrollTo(0, 400));
await page.waitForTimeout(100);
await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: 195, y: 200, id: 1 }] });
await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: 195, y: 280, id: 1 }] });
await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [{ x: 195, y: 280, id: 1 }] });
await page.waitForTimeout(500);
assert.equal(requests, 0, `при прокрученном списке (scrollY=400) запросов быть не должно, получено ${requests}`);
requests = 0;

// Проверка 3: возвращаемся наверх, свайп вверх → запросов нет.
await page.evaluate(() => window.scrollTo(0, 0));
await page.waitForTimeout(100);
await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: 195, y: 280, id: 1 }] });
await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: 195, y: 200, id: 1 }] }); // deltaY = -80 (вверх)
await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [{ x: 195, y: 200, id: 1 }] });
await page.waitForTimeout(500);
assert.equal(requests, 0, `при свайпе вверх запросов быть не должно, получено ${requests}`);
requests = 0;

// Проверка 4: недотянутый свайп (deltaY = 40 < threshold 60) → запросов нет.
await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: 195, y: 200, id: 1 }] });
await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: 195, y: 240, id: 1 }] }); // deltaY = 40 < 60
await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [{ x: 195, y: 240, id: 1 }] });
await page.waitForTimeout(500);
assert.equal(requests, 0, `при недотянутом свайпе (deltaY=40) запросов быть не должно, получено ${requests}`);

await browser.close();
server.close();

console.log('✓ e2e/ui0.7.16.mjs — все проверки свайп-обновления пройдены');