import { chromium } from 'playwright';
import { createServer } from 'node:http';
import { readFile, stat } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const dist = path.resolve(here, 'dist');

function api(req, res) {
  const p = new URL(req.url, 'http://x').pathname;
  if (req.method === 'POST' && p === '/api/v1/auth/pwa/start') {
    res.writeHead(201, { 'content-type': 'application/json' });
    return res.end(JSON.stringify({ request_id: 'r1', code: '482913', deep_link: 'tg://bot', expires_in: 600, poll_interval: 2 }));
  }
  if (req.method === 'GET' && p === '/api/v1/auth/pwa/status') {
    res.writeHead(200, { 'content-type': 'application/json' });
    return res.end(JSON.stringify({ status: 'pending' }));
  }
  res.writeHead(404, { 'content-type': 'application/json' });
  res.end(JSON.stringify({ error: { code: 'not_found', message: 'not found' } }));
}

const server = createServer((req, res) => {
  const u = new URL(req.url, 'http://x');
  if (u.pathname.startsWith('/api/v1/')) return api(req, res);
  const f = path.join(dist, u.pathname === '/' ? 'index.html' : u.pathname);
  readFile(f).then(b => {
    const ct = f.endsWith('.html') ? 'text/html' : f.endsWith('.js') ? 'text/javascript' : f.endsWith('.css') ? 'text/css' : f.endsWith('.svg') ? 'image/svg+xml' : 'application/octet-stream';
    res.writeHead(200, { 'content-type': ct }); res.end(b);
  }).catch(() => { res.writeHead(404); res.end(); });
});
await new Promise(r => server.listen(0, '127.0.0.1', r));
const port = server.address().port;

const browser = await chromium.launch({ headless: true });
const page = await browser.newPage();
page.on('console', m => console.log('CONSOLE', m.type(), m.text()));
page.on('pageerror', e => console.log('PAGEERROR', String(e)));
try {
  await page.goto(`http://127.0.0.1:${port}/`, { waitUntil: 'domcontentloaded', timeout: 30000 });
  await page.waitForTimeout(6000);
  const html = await page.evaluate(() => document.querySelector('#app')?.innerHTML ?? '(empty)');
  console.log('APP HTML:', html.slice(0, 1500));
  console.log('has .login-screen:', await page.evaluate(() => !!document.querySelector('.login-screen')));
  console.log('has .screen-login:', await page.evaluate(() => !!document.querySelector('.screen-login')));
} catch (e) {
  console.log('ERROR', e.message);
} finally {
  await browser.close();
  server.close();
}
