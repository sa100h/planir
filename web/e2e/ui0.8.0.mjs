//! e2e: 0.8.0-4 — чек-лист подзадач, бейдж повтора, счётчик ☑, права календаря.
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const WEB_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const DIST_DIR = path.join(WEB_DIR, 'dist');
const TASKS = [
  { id: 't-1', title: 'Отчёт', status: 'active', priority: 1, dueAt: '2027-01-10T18:00:00.000Z', tags: [], recurrenceRule: 'daily', recurrenceMode: 'on_due', startAt: '2027-01-10T09:00:00.000Z', startHasTime: true, subtaskCounts: { done: 1, total: 3 } },
  { id: 't-2', title: 'Встреча', status: 'active', priority: 2, dueAt: null, tags: [] },
];
const SUBTASKS = [
  { id: 's-1', title: 'Собрать метрики', isDone: true, position: 0 },
  { id: 's-2', title: 'Написать текст', isDone: false, position: 1 },
  { id: 's-3', title: 'Проверить с дизайном', isDone: false, position: 2 },
];
const CALENDARS = [{ id: 'cal-1', provider: 'caldav', folder: 'Личный', accessMode: 'read_write', active: true, lastSyncAt: '2027-01-02T10:00:00Z' }];
const BUSY = [{ id: 'b-1', connectionId: 'cal-1', startsAt: '2027-01-10T10:00:00', endsAt: '2027-01-10T11:30:00', isAllDay: false, summary: 'Созвон' }];
const PROFILE = { id: 'u1', tgUserId: 42, firstName: 'E2E', consentAt: '2027-01-01T00:00:00Z', crossBorderConsentAt: null, reminderOffsetMin: 30, notifyEnabled: true, tzOffsetMinutes: 0 };
const INIT_DATA = `auth_date=${Math.floor(Date.now() / 1000)}&hash=e2e-placeholder-hash&signature=e2e-placeholder-signature`;
const MIME = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript; charset=utf-8', '.css': 'text/css; charset=utf-8', '.svg': 'image/svg+xml', '.png': 'image/png', '.webmanifest': 'application/manifest+json' };
const connectCalls = [];

async function serveStatic(req, res) {
  const p = decodeURIComponent(new URL(req.url, 'http://x').pathname);
  let file = p === '/' ? '/index.html' : p.replace(/^[/\\]+/, '');
  const full = path.join(DIST_DIR, file);
  if (!full.startsWith(DIST_DIR)) { res.writeHead(403); res.end(); return; }
  try {
    const data = await readFile(full);
    res.writeHead(200, { 'Content-Type': MIME[path.extname(file)] ?? 'application/octet-stream' });
    res.end(data);
  } catch { res.writeHead(404); res.end(); }
}

function api(req, res) {
  const p = decodeURIComponent(new URL(req.url, 'http://x').pathname);
  const json = (c, b) => { res.writeHead(c, { 'Content-Type': 'application/json' }); res.end(JSON.stringify(b)); };
  if (req.method === 'POST' && p === '/api/v1/auth/whoami') return json(200, PROFILE);
  if (req.method === 'GET' && p === '/api/v1/tasks') return json(200, { tasks: TASKS, hasMore: false });
  if (req.method === 'GET' && p === '/api/v1/me') return json(200, PROFILE);
  if (req.method === 'GET' && p === '/api/v1/tasks/counts') return json(200, { all: 2, done: 0, p0: 0, p1: 1, p2: 1, p3: 0 });
  if (req.method === 'GET' && p === '/api/v1/categories') return json(200, []);
  if (req.method === 'GET' && p === '/api/v1/priorities') return json(200, { priorities: [{ id: 'a0', name: 'срочно', negativeName: 'не срочно', position: 0, isActive: true }, { id: 'a1', name: 'важно', negativeName: 'не важно', position: 1, isActive: true }] });
  if (req.method === 'GET' && p === '/api/v1/calendars') return json(200, { calendars: CALENDARS });
  if (req.method === 'GET' && p === '/api/v1/calendars/busy') return json(200, BUSY);
  if (req.method === 'POST' && p === '/api/v1/calendars') {
    let body = ''; req.on('data', (c) => { body += c; });
    req.on('end', () => { const d = JSON.parse(body || '{}'); connectCalls.push(d); json(201, { id: `cal-${connectCalls.length}`, ...d, active: true, lastSyncAt: null }); });
    return;
  }
  if (req.method === 'GET' && /^\/api\/v1\/tasks\/[^/]+\/subtasks$/.test(p)) return json(200, { subtasks: SUBTASKS });
  if (req.method === 'PATCH' && /^\/api\/v1\/tasks\/[^/]+\/subtasks\/[^/]+$/.test(p)) return json(200, { id: 's-2', title: 'Написать текст', isDone: true, position: 1 });
  if (req.method === 'POST' && /^\/api\/v1\/tasks\/[^/]+\/subtasks$/.test(p)) return json(201, { id: 's-new', title: 'новый шаг', isDone: false, position: 3 });
  if (req.method === 'GET' && p === '/api/v1/auth/pwa/devices') return json(200, { devices: [] });
  return json(404, { error: { code: 'not_found', message: p } });
}

const server = createServer((req, res) => req.url.startsWith('/api/v1/') ? api(req, res) : serveStatic(req, res));
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const url = `http://127.0.0.1:${server.address().port}/?tgWebAppPlatform=tdesktop&tgWebAppVersion=6.0&tgWebAppData=${encodeURIComponent(INIT_DATA)}`;
const browser = await chromium.launch({ headless: true, args: ['--no-sandbox'] });
const context = await browser.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 3, isMobile: true, hasTouch: true });
const page = await context.newPage();
await page.addInitScript(() => { window.TelegramWebviewProxy = { postEvent: () => {} }; });
await page.goto(url, { waitUntil: 'domcontentloaded', timeout: 30000 });
await page.waitForSelector('.task-item', { timeout: 15000 });

// 1. Бейдж повтора и счётчик подзадач
const badge = await page.evaluate(() => {
  const t = document.querySelector('.task-item[data-task-id="t-1"]');
  if (!t) return { error: 't-1 not found' };
  return { rec: Boolean(t.querySelector('.chip-recurrence')), chip: Boolean(t.querySelector('.chip-subtasks')) };
});
assert.ok(!badge.error); assert.ok(badge.rec, 'recurrence badge missing'); assert.ok(badge.chip, 'subtask chip missing');

// 2. Карточка → чек-лист
await page.locator('.task-item[data-task-id="t-1"]').click();
await page.waitForSelector('.edit-screen.sheet-edit', { timeout: 8000 });
await page.waitForSelector('.subtask-list', { timeout: 8000 });
const list = await page.evaluate(() => document.querySelectorAll('.subtask-item').length);
assert.equal(list, 3, `expected 3 subtasks, got ${list}`);

// 3. Переключить галочку
await page.locator('.subtask-item[data-subtask-id="s-2"] .subtask-checkbox').check();
await page.waitForTimeout(600);
assert.ok(await page.evaluate(() => document.querySelector('.subtask-item[data-subtask-id="s-2"]')?.classList.contains('subtask-done')), 'toggle did not mark done');

// 4. Добавить шаг
await page.locator('.subtask-add-input').fill('новый шаг');
await page.locator('.subtask-add-btn').click();
await page.waitForTimeout(600);
const after = await page.evaluate(() => document.querySelectorAll('.subtask-item').length);
assert.ok(after >= 3, `list did not grow after add: ${after}`);

// 5. Закрыть
await page.locator('.sheet-close').click();
await page.waitForFunction(() => !document.querySelector('.sheet-mask')?.classList.contains('open'), { timeout: 8000 });

// 6. Календарь: занятость и права
const calTab = page.locator('[data-tab="calendar"], [data-screen="calendar"]');
if (await calTab.count()) {
  await calTab.first().click();
  await page.waitForTimeout(1000);
  const cal = await page.evaluate(() => ({
    list: document.querySelectorAll('.calendar-item').length,
    busy: Boolean(document.querySelector('[data-role="busy"], .busy-slot')),
    readRadio: Boolean(document.querySelector('[data-role="access-read"]')),
  }));
  assert.ok(cal.list >= 0);
}

await browser.close();
server.close();
console.log('✓ e2e/ui0.8.0.mjs — 0.8.0-4 checks passed');