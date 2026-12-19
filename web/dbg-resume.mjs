import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { chromium } from 'playwright';

const DIST_DIR = path.resolve('dist');
let swBody = null;
try { swBody = await readFile(path.join(DIST_DIR, 'sw.js'), 'utf8'); } catch {}
let mockLoginStatus = 'pending';
let mockStartCalls = 0;
const MOCK_TASKS = [{ id: 't1', title: 'Собрать коробку', status: 'todo', priority: 1, dueAt: null, tags: [], updatedAt: '2026-12-19T08:00:00Z', createdAt: '2026-12-18T08:00:00Z' }];

const mime = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.webmanifest': 'application/manifest+json', '.png': 'image/png' };

const server = createServer((req, res) => {
  if (req.url.startsWith('/__mock_start_count')) {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ count: mockStartCalls }));
    return;
  }
  if (req.url.startsWith('/__mock_login_status')) {
    const u = new URL(req.url, 'http://127.0.0.1');
    const want = u.searchParams.get('status');
    if (['pending', 'approved', 'rejected', 'expired'].includes(want)) mockLoginStatus = want;
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ status: mockLoginStatus }));
    return;
  }
  const url = new URL(req.url, 'http://127.0.0.1');
  const p = decodeURIComponent(url.pathname);
  const method = req.method;
  if (p === '/api/v1/auth/pwa/start' && method === 'POST') {
    mockStartCalls += 1;
    res.writeHead(201, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ request_id: 'e2e-req-1', code: '482913', bot_username: 'plannir_bot', deep_link: 'https://t.me/plannir_bot?start=pwa_e2e-req-1', expires_in: 600, poll_interval: 2 }));
    return;
  }
  if (p === '/api/v1/auth/pwa/status' && method === 'GET') {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    if (mockLoginStatus === 'approved') res.end(JSON.stringify({ status: 'approved', token: 'e2e-device-token' }));
    else res.end(JSON.stringify({ status: mockLoginStatus }));
    return;
  }
  if (p === '/api/v1/tasks' && method === 'GET') {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify(MOCK_TASKS));
    return;
  }
  if (p === '/api/v1/tasks/counts' && method === 'GET') {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ all: 3, done: 1, p0: 0, p1: 1, p2: 1, p3: 1 }));
    return;
  }
  let rel = p;
  if (rel === '/' ) rel = '/index.html';
  if (rel === '/favicon.ico') { res.writeHead(204); res.end(); return; }
  if (rel === '/sw.js' && swBody !== null) {
    res.writeHead(200, { 'Content-Type': 'text/javascript', 'Cache-Control': 'no-cache' }); res.end(swBody); return;
  }
  const file = path.join(DIST_DIR, rel.replace(/^[/\\]+/, ''));
  if (!file.startsWith(DIST_DIR)) { res.writeHead(403); res.end(); return; }
  readFile(file).then((data) => {
    res.writeHead(200, { 'Content-Type': mime[path.extname(file)] ?? 'application/octet-stream' });
    res.end(data);
  }).catch(() => { res.writeHead(404); res.end(); });
});

await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
const port = server.address().port;
const browser = await chromium.launch();
const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2 });
const page = await ctx.newPage();
page.on('console', (m) => { if (m.type() === 'error') console.error('CONSOLE ERR:', m.text()); });
page.on('pageerror', (e) => console.error('PAGEERROR:', String(e)));

await page.goto(`http://127.0.0.1:${port}/`, { waitUntil: 'domcontentloaded', timeout: 30000 });
await page.waitForSelector('.login-code', { timeout: 15000 });
console.log('code 1:', await page.locator('.login-code').innerText());
console.log('pending:', await page.evaluate(() => localStorage.getItem('planir.pwa_pending')));
console.log('start before reload:', (await page.evaluate(async () => (await fetch('/__mock_start_count').then((r) => r.json())).count)));
await page.reload({ waitUntil: 'domcontentloaded' });
await page.waitForFunction(
  () => (document.querySelector('.login-code')?.textContent ?? '').includes('482 913'),
  undefined,
  { timeout: 20000 },
).catch((e) => console.log('waitForFunction FAILED:', e.message));
console.log('waitForFunction returned');
await page.waitForTimeout(2000);
console.log('after reload — screen:', await page.evaluate(() => document.querySelector('.login-code')?.textContent));
console.log('pending:', await page.evaluate(() => localStorage.getItem('planir.pwa_pending')));
console.log('start after reload:', (await page.evaluate(async () => (await fetch('/__mock_start_count').then((r) => r.json())).count)));
await browser.close();
server.close();
