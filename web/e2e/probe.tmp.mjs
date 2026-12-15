import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
const DIST = 'dist';
const server = createServer(async (req, res) => {
  const url = new URL(req.url, 'http://127.0.0.1');
  if (url.pathname.startsWith('/api/v1/')) { res.writeHead(404, {'Content-Type':'application/json'}); res.end(JSON.stringify({error:{code:'not_found',message:'x'}})); return; }
  let p = url.pathname === '/' ? '/index.html' : url.pathname;
  let data;
  try { data = await readFile(path.join(DIST, p)); } catch { res.writeHead(404); res.end('nf'); return; }
  const ext = path.extname(p);
  const types = { '.html':'text/html', '.js':'text/javascript', '.css':'text/css', '.svg':'image/svg+xml' };
  res.writeHead(200, {'Content-Type': types[ext] ?? 'application/octet-stream'}); res.end(data);
});
await new Promise(r => server.listen(0, '127.0.0.1', r));
const port = server.address().port;
const INIT_DATA = `auth_date=${Math.floor(Date.now()/1000)}&hash=x&signature=y`;
const url = `http://127.0.0.1:${port}/?tgWebAppPlatform=tdesktop&tgWebAppVersion=6.0&tgWebAppData=${encodeURIComponent(INIT_DATA)}`;
const browser = await chromium.launch({ args: ['--use-fake-device-for-media-stream','--use-fake-ui-for-media-stream','--no-sandbox'] });
const ctx = await browser.newContext();
const page = await ctx.newPage();
page.on('console', m => console.log('CONSOLE', m.type(), m.text()));
page.on('pageerror', e => console.log('PAGEERROR', String(e)));
await page.goto(url, { waitUntil: 'domcontentloaded' });
await page.waitForTimeout(4000);
console.log('has plannir:', await page.evaluate(() => typeof globalThis.plannir));
console.log('body text:', (await page.locator('body').innerText()).slice(0, 300));
await browser.close();
server.close();
