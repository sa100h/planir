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
  { id: 't-1', title: 'Отчёт', status: 'active', priority: 1, dueAt: '2027-01-10T18:00:00.000Z', dueHasTime: true, tags: [], recurrenceRule: 'daily', recurrenceMode: 'on_due', startAt: '2027-01-10T09:00:00.000Z', startHasTime: true, subtaskCounts: { done: 1, total: 3 } },
  { id: 't-2', title: 'Встреча', status: 'active', priority: 2, dueAt: null, tags: [] },
];
const SUBTASKS = [
  { id: 's-1', title: 'Собрать метрики', isDone: true, position: 0 },
  { id: 's-2', title: 'Написать текст', isDone: false, position: 1 },
  { id: 's-3', title: 'Проверить с дизайном', isDone: false, position: 2 },
];
const CALENDARS = [{ id: 'cal-1', provider: 'caldav', folder: 'Личный', accessMode: 'read_write', active: true, lastSyncAt: '2027-01-02T10:00:00Z' }];
const BUSY = [{ id: 'b-1', connectionId: 'cal-1', startsAt: '2027-01-10T10:00:00', endsAt: '2027-01-10T11:30:00', isAllDay: false, summary: 'Созвон' }];
const CAL_DAY = '2027-01-10';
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

// 6. Календарь: занятость и права (блокирующие asserts, карта t_701146eb).
//    Вкладка — `.v-btn[data-view="cal"]` (nav.js VIEWS id: 'cal').
//    Дневной список строится по dueAt задачи; t-1 живёт на CAL_DAY = 2027-01-10,
//    поэтому сначала кликаем ячейку месяца. busy-слот попадает в окно now−7д..now+60д
//    и рендерится в .cal-busy-item строки CAL_DAY.
await page.locator('.v-btn[data-view="cal"]').click();
await page.waitForSelector('.cal', { timeout: 8000 });
await page.waitForSelector('.cal-grid', { timeout: 8000 });

// 6a. Ячейка CAL_DAY → дневной список: интервал «09:00–18:00» и блоки «Занято: …».
await page.locator(`.cal-day[data-day="${CAL_DAY}"]`).click();
await page.waitForSelector('.cal-day-list', { timeout: 8000 });
const day = await page.evaluate(() => ({
  interval: Boolean(document.querySelector('.task-due')?.textContent?.includes('09:00–18:00')),
  taskItem: document.querySelector('.task-item[data-task-id="t-1"]')?.textContent ?? '',
  busy: [...document.querySelectorAll('.cal-busy-item')].map((n) => n.textContent ?? ''),
}));
assert.ok(day.interval, 'интервал «09:00–18:00» (задача t-1) не отрисован в дневном списке');
assert.match(day.taskItem, /09:00–18:00/, 'в дневном списке t-1 нет интервала «09:00–18:00»');
assert.ok(day.busy.some((t) => t.includes('Занято:')), 'блок «Занято: …» для BUSY не отрисован');
assert.ok(day.busy.some((t) => t.includes('Созвон')), 'в блоке «Занято: …» нет summary BUSY-слота');

// 6b. Экран «Календарь»: меню → [data-role=email] → форма подключения.
//     radio [data-role="access-read"] виден; выбор read → connectCalls[0].accessMode === 'read'.
await page.locator('.sq-menu').click();
await page.waitForSelector('.sheet-mask.open', { timeout: 8000 });
await page.locator('[data-role="email"]').click();
await page.waitForSelector('.connection-form', { timeout: 8000 });
const readRadio = await page.evaluate(() => {
  const el = document.querySelector('[data-role="access-read"]');
  return el ? { value: el.value, checked: el.checked } : null;
});
assert.ok(readRadio, 'radio [data-role="access-read"] не найден на экране «Календарь»');
assert.equal(readRadio.value, 'read', 'radio [data-role="access-read"] имеет value != "read"');

// Выбираем read и отправляем форму.
await page.locator('[data-role="access-read"]').check();
// Заполняем обязательные поля (baseUrl, username, secret).
await page.locator('[data-role="address"]').fill('https://caldav.example.com');
await page.locator('[data-role="username"]').fill('test@example.com');
await page.locator('[data-role="secret"]').fill('test-secret');
await page.locator('[data-role="connect"]').click();
await page.waitForTimeout(1500);
const lastConnect = connectCalls[connectCalls.length - 1];
assert.ok(lastConnect, 'после отправки формы connectCalls пуст — POST /api/v1/calendars не случился');
assert.equal(lastConnect.accessMode, 'read', `connectCalls[${connectCalls.length - 1}].accessMode !== "read" (факт: ${JSON.stringify(lastConnect)})`);

await browser.close();
server.close();
console.log('✓ e2e/ui0.8.0.mjs — 0.8.0-4 checks passed');