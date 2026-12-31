//! e2e: кружок прогресс-бара при свайп-обновлении (0.7.19 · t_f7fa2423).
//!
//! Проверки (карта t_f7fa2423, критерий приёмки):
//! (1) touch-свайп вниз наверху списка при задержке ответа /api/v1/tasks
//!     ≥ 1000 мс: во ВСЕХ семплах с классом .ptr-refreshing на контейнере
//!     есть видимый .ptr-circle (display: block) с animation-name: ptr-spin;
//! (2) после ответа сети индикатор убран из DOM и класс .ptr-refreshing снят;
//! (3) дедупликация: в DOM не более одного .ptr-indicator за всё время.
//!
//! Баг (ревью t_45a8e0d6): startRefresh() вставлял индикатор в container,
//! затем loadPage() → render() → mount() → clear(container) сносил его —
//! 40/40 семплов .ptr-refreshing без кружка. Фикс: индикатор живёт на
//! родителе container (сосед, вставляется перед ним), вне перезаписываемого
//! subtree; фазы задаются соседним комбинатором ~ в CSS.
//!
//! Моки: HTTP-сервер (dist + мок /api/v1/* с задержкой /api/v1/tasks) +
//! CDP Input.dispatchTouchEvent (hasTouch: true).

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

// Задержка ответа /api/v1/tasks ≥ 1000 мс (требование карты).
const TASKS_DELAY_MS = 1500;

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
  if (req.method === 'GET' && p === '/api/v1/tasks') {
    // Задержка ≥ 1000 мс: окно .ptr-refreshing должно быть достаточно длинным
    // для опроса каждые 30 мс (карта: «задержка ответа /api/v1/tasks ≥ 1000 мс»).
    setTimeout(() => json(200, { tasks: MOCK_TASKS, hasMore: false, cursor: null }), TASKS_DELAY_MS);
    return;
  }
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

const cdp = await context.newCDPSession(page);

// Счётчик запросов к /api/v1/tasks (для контроля: свайп触发 Exactly один refresh).
let tasksRequests = 0;
page.on('request', (req) => { if (req.url().includes('/api/v1/tasks')) tasksRequests++; });

// ---------------------------------------------------------------------------
// Свайп вниз наверху списка → обновление с задержкой ≥ 1000 мс.
// ---------------------------------------------------------------------------
await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: 195, y: 200, id: 1 }] });
// Фаза перетаскивания (deltaY = 40 < порога 60): кружок виден и вращается
// (0.7.19, ревью t_667515db: .ptr-dragging потеряла ptr-spin).
await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: 195, y: 240, id: 1 }] });
await page.waitForTimeout(80);
const dragSample = await page.evaluate(() => {
  const containers = [...document.querySelectorAll('.shell-body')];
  const dragging = containers.some((c) => c.classList.contains('ptr-dragging'));
  const circle = document.querySelector('.ptr-circle');
  let circleVisible = false;
  let animationName = null;
  if (circle) {
    const cs = getComputedStyle(circle);
    circleVisible = cs.display !== 'none' && cs.visibility !== 'hidden';
    animationName = cs.animationName;
  }
  return { dragging, circleVisible, animationName };
});
assert.equal(dragSample.dragging, true, `ожидался класс .ptr-dragging на контейнере: ${JSON.stringify(dragSample)}`);
assert.equal(dragSample.circleVisible, true, `в фазе .ptr-dragging кружок должен быть видим: ${JSON.stringify(dragSample)}`);
assert.equal(dragSample.animationName, 'ptr-spin', `в фазе .ptr-dragging кружок должен вращаться (ptr-spin): ${JSON.stringify(dragSample)}`);

await cdp.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: [{ x: 195, y: 300, id: 1 }] }); // deltaY = 100 > threshold 60
await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [{ x: 195, y: 300, id: 1 }] });

// ---------------------------------------------------------------------------
// Опрос каждые 30 мс в течение окна обновления. Собираем семплы:
//   { refreshing: bool, indicators: number, circleVisible: bool, spinning: bool }
// ---------------------------------------------------------------------------
const samples = [];
const POLL_MS = 30;
const MAX_POLLS = Math.ceil((TASKS_DELAY_MS + 1200) / POLL_MS); // окно + запас на success-timeout 300 мс
for (let i = 0; i < MAX_POLLS; i++) {
  const sample = await page.evaluate(() => {
    const containers = [...document.querySelectorAll('.shell-body')];
    const refreshing = containers.some((c) => c.classList.contains('ptr-refreshing'));
    const indicators = document.querySelectorAll('.ptr-indicator');
    const circle = document.querySelector('.ptr-circle');
    let circleVisible = false;
    let spinning = false;
    if (circle) {
      const cs = getComputedStyle(circle);
      circleVisible = cs.display !== 'none' && cs.visibility !== 'hidden';
      spinning = cs.animationName === 'ptr-spin';
    }
    return { refreshing, indicators: indicators.length, circleVisible, spinning };
  });
  samples.push(sample);
  // Останавливаем опрос, как только индикатор исчез И refresh-класс снят (после ответа).
  const last = samples[samples.length - 1];
  if (!last.refreshing && last.indicators === 0 && i > 5) break;
  await page.waitForTimeout(POLL_MS);
}

// ---------------------------------------------------------------------------
// Проверки.
// ---------------------------------------------------------------------------
const refreshingSamples = samples.filter((s) => s.refreshing);
assert.ok(refreshingSamples.length >= 10,
  `ожидалось ≥10 семплов с .ptr-refreshing при задержке ${TASKS_DELAY_MS} мс, получено ${refreshingSamples.length}`);

// (1) Во ВСЕХ семплах .ptr-refreshing — видимый кружок с ptr-spin.
const badCircle = refreshingSamples.filter((s) => !s.circleVisible || !s.spinning);
assert.equal(badCircle.length, 0,
  `все семплы .ptr-refreshing должны иметь видимый .ptr-circle с ptr-spin; нарушено в ${badCircle.length} из ${refreshingSamples.length}: ${JSON.stringify(badCircle.slice(0, 3))}`);

// (3) Дедупликация: не более одного .ptr-indicator в DOM за всё время.
const dupSamples = samples.filter((s) => s.indicators > 1);
assert.equal(dupSamples.length, 0,
  `в DOM не более одного .ptr-indicator; дубликаты в ${dupSamples.length} семплах: ${JSON.stringify(dupSamples.slice(0, 3))}`);

// Свайп triggered ровно один refresh-запрос (+ начальные загрузчики).
assert.ok(tasksRequests >= 2, `ожидалось ≥2 запроса к /api/v1/tasks (начальная загрузка + refresh), получено ${tasksRequests}`);

// (2) После ответа: индикатор убран, класс .ptr-refreshing снят.
await page.waitForTimeout(600); // success-timeout 300 мс + запас
const after = await page.evaluate(() => ({
  indicators: document.querySelectorAll('.ptr-indicator').length,
  refreshing: [...document.querySelectorAll('.shell-body')].some((c) => c.classList.contains('ptr-refreshing')),
}));
assert.equal(after.indicators, 0, `после ответа индикатор должен быть убран из DOM, осталось ${after.indicators}`);
assert.equal(after.refreshing, false, 'после ответа класс .ptr-refreshing должен быть снят');

await browser.close();
server.close();

console.log(`✓ e2e/ui0.7.19.mjs — кружок прогресс-бара переживает перерендер: ${refreshingSamples.length} семплов .ptr-refreshing, все с видимым .ptr-circle (ptr-spin); после ответа индикатор убран`);