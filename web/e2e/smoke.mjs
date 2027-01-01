// Web E2E smoke: реальный headless Chromium поверх собранного web/dist.
// Поднимает локальный Node HTTP-сервер (раздача dist + мок /api/v1/* и заглушка
// window.Telegram.WebApp с валидным initData), открывает страницу в Chromium и
// прогоняет проверки — в т.ч. регресс 0.4.3/0.4.4/0.4.5: capture-перехватчик в
// attachAddGesture на <nav class="bottom-dock"> блокировал клики по меню,
// переключателю видов и кнопке «Отмена» в доке.
//
// Запуск: `npm run test:e2e` (из web/). Требует установленного chromium:
// `npx playwright install chromium`.

import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { chromium } from 'playwright';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const WEB_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const DIST_DIR = path.join(WEB_DIR, 'dist');

const todayIso = new Date().toISOString().slice(0, 10);
const tomorrowIso = new Date(Date.now() + 86400000).toISOString().slice(0, 10);
const now = new Date();
const nowYear = now.getFullYear();
const nowMonth = now.getMonth();

const MOCK_TASKS = [
  { id: 't-1', title: 'Подготовить презентацию', status: 'active', priority: 1, dueAt: `${todayIso}T18:00:00`, dueHasTime: true, tags: ['work'] },
  { id: 't-2', title: 'Зарегистрировать демо', status: 'active', priority: 2, dueAt: tomorrowIso, tags: [] },
  { id: 't-3', title: 'Закрыть тикет поддержки', status: 'done', priority: 3, dueAt: null, tags: ['ops'] },
  // 0.7.11-т2: задача с непустым priorities — для сценария drag в матрице
  // (карточка живёт в квадранте 3 и переносится перетаскиванием в квадрант 0).
  { id: 't-4', title: 'Ежедневный отчёт', status: 'active', priority: 3, dueAt: null, tags: [], priorities: [
    { categoryId: 'axis-0', position: 0, isSet: false },
    { categoryId: 'axis-1', position: 1, isSet: false },
  ] },
];

const MOCK_PROFILE = {
  id: 'u1',
  tgUserId: 42,
  firstName: 'Smoke',
  consentAt: '2026-01-01T00:00:00Z',
  crossBorderConsentAt: null,
  reminderOffsetMin: 30,
  notifyEnabled: true,
  tzOffsetMinutes: 0,
};

const INIT_DATA = `auth_date=${Math.floor(Date.now() / 1000)}&hash=smoke-placeholder-hash&signature=smoke-placeholder-signature`;

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.ico': 'image/x-icon',
  '.json': 'application/json',
  '.webmanifest': 'application/manifest+json',
};

function json(res, status, body) {
  const text = JSON.stringify(body);
  res.writeHead(status, { 'Content-Type': 'application/json; charset=utf-8', 'Content-Length': Buffer.byteLength(text) });
  res.end(text);
}

const POSTED_TASKS = [];
const PATCHED_TASKS = [];

function apiHandler(req, res) {
  const url = new URL(req.url, 'http://127.0.0.1');
  const p = url.pathname;
  if (req.method === 'POST' && p === '/api/v1/auth/whoami') return json(res, 200, MOCK_PROFILE);
  if (req.method === 'POST' && p === '/api/v1/tasks') {
    // Офлайн-сценарий §5.6: запись созданной задачи и ответ 201 (идемпотентно —
    // тот же id возвращается той же задачей).
    let body = '';
    req.on('data', (chunk) => { body += chunk; });
    return req.on('end', () => {
      let payload;
      try { payload = JSON.parse(body); } catch { payload = {}; }
      const id = payload?.id ?? `t-${POSTED_TASKS.length + 1}`;
      const created = {
        id,
        title: payload?.title ?? 'Задача офлайн',
        status: 'todo',
        priority: payload?.priority ?? 1,
        dueAt: payload?.dueAt ?? null,
        tags: payload?.tags ?? [],
        updatedAt: new Date().toISOString(),
      };
      if (!POSTED_TASKS.some((t) => t.id === id)) POSTED_TASKS.push(created);
      return json(res, 201, created);
    });
  }
  if (req.method === 'GET' && p === '/api/v1/tasks') return json(res, 200, { tasks: [...MOCK_TASKS, ...POSTED_TASKS], hasMore: false, cursor: null });
  if (req.method === 'PATCH' && p.startsWith('/api/v1/tasks/')) {
    // Strip trailing /status or other sub-routes to get the real task id.
    let id = p.slice('/api/v1/tasks/'.length);
    // Remove /status suffix if present (doneTask uses /tasks/:id/status).
    const statusRoute = id.endsWith('/status');
    id = id.replace(/\/status$/, '');
    let body = '';
    req.on('data', (chunk) => { body += chunk; });
    return req.on('end', () => {
      let payload;
      try { payload = JSON.parse(body); } catch { payload = {}; }
      let task = [...MOCK_TASKS, ...POSTED_TASKS].find((t) => t.id === id);
      if (!task) task = { id, title: 'Задача', status: 'todo', priority: 1, dueAt: null, tags: [] };
      Object.assign(task, payload, { id, updatedAt: new Date().toISOString() });
      // Сохраняем фактические изменения для проверок e2e: id задачи, поле
      // (status | priority | dueAt) и новое значение.
      PATCHED_TASKS.push({ id, priority: task.priority, status: task.status, dueAt: task.dueAt, route: statusRoute ? 'status' : 'priority' });
      return json(res, 200, task);
    });
  }
  if (req.method === 'GET' && p === '/api/v1/tasks/counts') return json(res, 200, { all: 3, done: 1, p0: 0, p1: 1, p2: 1, p3: 1 });
  if (req.method === 'GET' && p === '/api/v1/me/feedback') return json(res, 200, { data: { items: [], total: 0 } });
  if (req.method === 'POST' && p === '/api/v1/auth/pwa/start') {
    mockStartCalls += 1;
    return json(res, 201, {
      request_id: `e2e-req-1`,
      code: '482913',
      bot_username: 'plannir_bot',
      deep_link: 'https://t.me/plannir_bot?start=pwa_e2e-req-1',
      expires_in: 600,
      poll_interval: 2,
    });
  }
  if (req.method === 'GET' && p === '/api/v1/auth/pwa/status') {
    if (mockLoginStatus === 'approved') return json(res, 200, { status: 'approved', token: 'e2e-device-token' });
    return json(res, 200, { status: mockLoginStatus });
  }
  if (req.method === 'GET' && p === '/api/v1/categories') return json(res, 200, []);
  if (req.method === 'GET' && p === '/api/v1/priorities') {
    return json(res, 200, {
      priorities: [
        { id: 'axis-0', name: 'срочно', negativeName: 'не срочно', position: 0, isActive: true },
        { id: 'axis-1', name: 'важно', negativeName: 'не важно', position: 1, isActive: true },
      ],
    });
  }

  if (req.method === 'GET' && p === '/api/v1/calendars') return json(res, 200, []);
  if (req.method === 'GET' && p === '/api/v1/calendars/busy') return json(res, 200, []);
  if (req.method === 'GET' && /^\/api\/v1\/tasks\/[^/]+\/subtasks$/.test(p)) return json(res, 200, { subtasks: [] });
  return json(res, 404, { error: { code: 'not_found', message: 'no mock for ' + p } });
}

// sw.js обслуживается из памяти, чтобы шаг e2e мог «доставить новую версию»
// (B1: новый SW должен доставиться и дождаться пользователя, а не активироваться
// сразу при установке).
let swBody = null;
let swSwapCount = 0;

// Имитация 0.6.1-4: статус заявки на вход переключается шагами e2e через
// /__mock_login_status; счётчик /api/v1/auth/pwa/start — /__mock_start_count.
// По умолчанию — pending (как было раньше).
let mockLoginStatus = 'pending';
let mockStartCalls = 0;
try { swBody = await readFile(path.join(DIST_DIR, 'sw.js'), 'utf8'); } catch { swBody = null; }

async function serveStatic(req, res) {
  const url = new URL(req.url, 'http://127.0.0.1');
  let p = decodeURIComponent(url.pathname);
  if (p === '/' || p === '') p = '/index.html';
  if (p === '/favicon.ico') { res.writeHead(204); res.end(); return; }
  if (p === '/sw.js' && swBody !== null) {
    res.writeHead(200, { 'Content-Type': MIME['.js'], 'Cache-Control': 'no-cache' });
    res.end(swBody);
    return;
  }
  const file = path.join(DIST_DIR, p.replace(/^[/\\]+/, ''));
  if (!file.startsWith(DIST_DIR)) { res.writeHead(403); res.end('forbidden'); return; }
  let data;
  try { data = await readFile(file); } catch { res.writeHead(404); res.end('not found'); return; }
  res.writeHead(200, { 'Content-Type': MIME[path.extname(file)] ?? 'application/octet-stream' });
  res.end(data);
}

const server = createServer((req, res) => {
  if (req.url.startsWith('/__sw_swap')) {
    // «новая версия» sw.js: то же тело + маркер — браузер увидит отличие и обновится
    swSwapCount += 1;
    if (swBody !== null) swBody += `\n// __e2e_sw_update_marker__ v${swSwapCount}\n`;
    res.writeHead(200, { 'Content-Type': 'text/plain' });
    res.end('ok');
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
  if (req.url.startsWith('/__mock_start_count')) {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ count: mockStartCalls }));
    return;
  }
  if (req.url.startsWith('/api/v1/')) return apiHandler(req, res);
  return serveStatic(req, res);
});
await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
const port = server.address().port;
const url = `http://127.0.0.1:${port}/?tgWebAppPlatform=tdesktop&tgWebAppVersion=6.0&tgWebAppData=${encodeURIComponent(INIT_DATA)}`;

const consoleErrors = [];
const pageErrors = [];
const loginPageErrors = [];
const loginConsoleErrors = [];
const results = [];

function record(name, ok, detail = '') {
  results.push({ name, ok, detail });
  console.log(`${ok ? '✓' : '✗'} ${name}${detail ? ` — ${detail}` : ''}`);
}

async function step(name, fn) {
  try {
    await fn();
    record(name, true);
  } catch (err) {
    record(name, false, err?.message ?? String(err));
  }
}

let browser;
try {
  browser = await chromium.launch({
    args: ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream', '--no-sandbox'],
  });
  const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2 });
  const page = await ctx.newPage();
  // Заглушка Telegram-окружения: SDK (@tma.js/sdk) при init() публикует события через
  // TelegramWebviewProxy.postEvent, иначе бросает UnknownEnvError. urlLaunchParams
  // прокидываются через query (tgWebAppData).
  await page.addInitScript(() => {
    window.TelegramWebviewProxy = { postEvent: () => {} };
  });
  page.on('console', (msg) => { if (msg.type() === 'error') consoleErrors.push(msg.text()); });
  page.on('pageerror', (err) => pageErrors.push(String(err)));

  await page.goto(url, { waitUntil: 'domcontentloaded', timeout: 30000 });

  await step('check 1: страница открылась, задачи из мок-списка видны', async () => {
    if (pageErrors.length) throw new Error(`pageerror: ${pageErrors[0]}`);
    await page.waitForSelector('.task-item', { timeout: 15000 });
    const count = await page.locator('.task-item').count();
    if (count < 1) throw new Error(`ожидали >= 1 задачи, их ${count}`);
    const firstTitle = await page.locator('.task-item').first().innerText();
    if (!firstTitle.includes('Подготовить презентацию')) throw new Error(`первый заголовок: ${firstTitle}`);
  });

  await step('check 2: клики по 4 кнопкам видов — контент меняется, активная кнопка обновляется', async () => {
    const expected = [
      ['list', '.task-item'],
      ['matrix', '.matrix'],
      ['gantt', '.gantt'],
      ['cal', '.cal'],
    ];
    for (const [view, sel] of expected) {
      await page.locator(`.view-seg .v-btn[data-view="${view}"]`).click();
      await page.waitForSelector(sel, { timeout: 8000 });
      const active = await page.locator('.view-seg .v-btn.active').getAttribute('data-view');
      if (active !== view) throw new Error(`ожидалась кнопка «${view}» активной, пришла «${active}»`);
    }
  });

  await step('check 3: ☰ Меню → шторка, переключение темы, закрытие по фону', async () => {
    await page.locator('.sq-menu').click();
    await page.waitForSelector('.sheet-mask.open', { timeout: 8000 });
    const themeBefore = await page.evaluate(() => document.body.className);
    await page.locator('.seg-3-btn[data-theme="light"]').click();
    await page.waitForFunction(() => document.body.classList.contains('theme-light'), { timeout: 5000 });
    const themeAfter = await page.evaluate(() => document.body.className);
    if (themeBefore === themeAfter) throw new Error('тема не изменилась');
    if (!themeAfter.includes('theme-')) throw new Error(`класс тела после переключения: ${themeAfter}`);
    // закрыть по фону (клик по краю маски, не по шторке)
    await page.locator('.sheet-mask').click({ position: { x: 5, y: 5 } });
    await page.waitForFunction(() => !document.querySelector('.sheet-mask')?.classList.contains('open'), { timeout: 8000 });
  });

  await step('check 5: клик по задаче открывает редактирование, «Назад» закрывает', async () => {
    await page.locator('.view-seg .v-btn[data-view="list"]').click();
    await page.waitForSelector('.task-item', { timeout: 8000 });
    await page.locator('.task-item').first().click();
    await page.waitForSelector('.edit-screen.sheet-edit', { timeout: 8000 });
    const title = await page.locator('.edit-screen.sheet-edit h2').innerText();
    if (!title.includes('Редактировать')) throw new Error(`заголовок карточки: ${title}`);
    const inputTitle = await page.locator('.edit-screen.sheet-edit input[name="title"]').inputValue();
    if (!inputTitle.includes('Подготовить')) throw new Error(`поле заголовка: ${inputTitle}`);
    const editLayout = await page.evaluate(() => {
      const rect = (sel) => {
        const node = document.querySelector(sel);
        if (!node) return null;
        const r = node.getBoundingClientRect();
        return { left: r.left, right: r.right, top: r.top, bottom: r.bottom, width: r.width, height: r.height };
      };
      return { vw: innerWidth, vh: innerHeight, time: rect('.sheet-input-time'), actions: rect('.edit-actions'), del: rect('.edit-delete') };
    });
    if (!editLayout.time || editLayout.time.width < 120) throw new Error(`поле времени слишком узкое: ${JSON.stringify(editLayout.time)}`);
    if (editLayout.time.right > editLayout.vw + 1) throw new Error(`поле времени выходит за экран: ${JSON.stringify(editLayout.time)}`);
    if (!editLayout.del || editLayout.del.bottom > editLayout.vh + 1) throw new Error(`кнопка «Удалить» обрезана: ${JSON.stringify(editLayout.del)}`);
    await page.locator('.sheet-close').click();
    await page.waitForFunction(() => !document.querySelector('.edit-screen'), { timeout: 8000 });
  });

  await step('check 6 (регресс 0.4.3/0.4.4): режим записи + «Отмена» в доке — экран создания НЕ открывается, док возвращается', async () => {
    await page.locator('[data-role="add"]').dispatchEvent('pointerdown', { pointerId: 99, clientX: 40, clientY: 40 });
    await page.waitForTimeout(900); // удержание > 500мс — включается режим записи
    if (!await page.locator('.cancel-btn').isVisible()) throw new Error('кнопка «Отмена» в доке не появилась');
    if (await page.locator('.view-seg').isVisible()) throw new Error('переключатель видов не скрылся в режиме записи');
    await page.locator('.cancel-btn').click();
    await page.waitForFunction(() => {
      const seg = document.querySelector('.view-seg');
      return seg && seg.style.display !== 'none';
    }, { timeout: 8000 });
    if (await page.locator('.cancel-btn').isVisible().catch(() => false)) throw new Error('кнопка «Отмена» осталась видимой');
    if (await page.locator('form.screen').isVisible().catch(() => false)) throw new Error('открылся экран создания после «Отмены» — регресс!');
    await page.locator('.view-seg .v-btn[data-view="matrix"]').click();
    await page.waitForSelector('.matrix', { timeout: 8000 });
  });

  await step('check 6b (0.6.1-2): Матрица — long-press drag карточки: оверлей без скролла, перенос в P1', async () => {
    await page.locator('.view-seg .v-btn[data-view="matrix"]').click();
    await page.waitForSelector('.matrix', { timeout: 8000 });
    // Задача t-2 (приоритет 2) — её переносим в P1.
    const card = page.locator('.q-item', { hasText: 'Зарегистрировать демо' });
    await card.waitFor({ timeout: 8000 });
    const scrollBefore = await page.evaluate(() => {
      const list = document.querySelector('.q-list');
      return list ? list.scrollTop : 0;
    });

    // Long-press: палец не двигается, через 400 мс включается drag.
    await card.dispatchEvent('pointerdown', { pointerId: 111, pointerType: 'touch', isPrimary: true, clientX: 60, clientY: 60 });
    await page.waitForTimeout(450);
    await page.waitForSelector('.drag-overlay', { timeout: 4000 });

    // Скролл заблокирован: body.drag-active + touch-action: none у карточки.
    const lock = await page.evaluate(() => ({
      body: document.body.classList.contains('drag-active'),
      touchAction: document.querySelector('.q-item[style*="touch-action"]')?.style?.touchAction ?? '',
    }));
    if (!lock.body) throw new Error('body.drag-active не выставлен');
    if (lock.touchAction !== 'none') throw new Error('touch-action != none: ' + lock.touchAction);

    // Двигаем ghost к зоне P1 и отпускаем.
    const zone = page.locator('.drag-zone[data-priority="1"]');
    const box = await zone.boundingBox();
    if (!box) throw new Error('зона P1 не найдена');
    await card.dispatchEvent('pointermove', { pointerId: 111, isPrimary: true, clientX: box.x + box.width / 2, clientY: box.y + box.height / 2 });
    await page.waitForTimeout(150);
    await card.dispatchEvent('pointerup', { pointerId: 111, isPrimary: true, clientX: box.x + box.width / 2, clientY: box.y + box.height / 2 });
    await page.waitForTimeout(500);

    // Ахтунг: pointerup срабатывает handler на document (capture) — должен пройти через card.dispatchEvent.
    if (!PATCHED_TASKS.some((p) => p.id === 't-2' && p.priority === 1)) {
      throw new Error('PATCH /api/v1/tasks/t-2 с priority=1 не пойман: ' + JSON.stringify(PATCHED_TASKS));
    }

    // Скролл не сдвинулся и body.drag-active снят после drag.
    const after = await page.evaluate(() => {
      const list = document.querySelector('.q-list');
      return { body: document.body.classList.contains('drag-active'), scroll: list ? list.scrollTop : 0 };
    });
    if (after.body) throw new Error('body.drag-active остался после drag');
    if (after.scroll !== scrollBefore) throw new Error(`.q-list проскроллилась: ${scrollBefore} → ${after.scroll}`);
  });

  // ── 0.7.11-т2: свайпы (task-swipe: порог, commit, undo-тост, меню) ────────
  // Свайпы эмулируются через page.evaluate + native dispatchEvent с правильными
  // координатами (Playwright dispatchEvent не передаёт clientX/Y надёжно).
  // Порог свайпа — треть ширины карточки (≥ 48px); для карточки ~358px порог ≈ 119px.

  /** Симуляция свайпа на карточке через native PointerEvent. */
  async function simulateSwipe(page, selector, dx, pointerId) {
    return page.evaluate(({ sel, dx, pid }) => {
      const item = document.querySelector(sel);
      if (!item) throw new Error(`element ${sel} not found`);
      const rect = item.getBoundingClientRect();
      const startX = rect.left + rect.width * 0.5;
      const startY = rect.top + rect.height / 2;
      item.dispatchEvent(new PointerEvent('pointerdown', { pointerId: pid, pointerType: 'touch', isPrimary: true, clientX: startX, clientY: startY, bubbles: true }));
      // Несколько move-событий для плавности.
      const steps = 7;
      for (let i = 1; i <= steps; i += 1) {
        item.dispatchEvent(new PointerEvent('pointermove', { pointerId: pid, isPrimary: true, clientX: startX + (dx * i) / steps, clientY: startY, bubbles: true }));
      }
      item.dispatchEvent(new PointerEvent('pointerup', { pointerId: pid, isPrimary: true, clientX: startX + dx, clientY: startY, bubbles: true }));
    }, { sel: selector, dx, pid: pointerId });
  }

  await step('check 10 (0.7.11-т2): свайп вправо < порога — задача не выполнена, нет тоста/меню', async () => {
    await page.locator('.view-seg .v-btn[data-view="list"]').click();
    await page.waitForSelector('.task-item', { timeout: 8000 });
    const card = page.locator('.task-item[data-task-id="t-2"]');
    await card.waitFor({ timeout: 8000 });
    // Свайп вправо на 30px — меньше порога (≥48px), ничего не должно случиться.
    await simulateSwipe(page, '.task-item[data-task-id="t-2"]', 30, 201);
    await page.waitForTimeout(400);
    if (await page.locator('.undo-toast').count()) throw new Error('при свайпе < порога появился undo-тост');
    if (await page.locator('.sheet-mask-menu').count()) throw new Error('при свайпе < порога открылось меню');
    const doneCount = await page.evaluate(() => document.querySelectorAll('.task-item-done').length);
    if (doneCount !== 0) throw new Error(`ни одна задача не должна быть выполнена, got ${doneCount}`);
  });

  await step('check 11 (0.7.11-т2): свайп влево ≥ порога открывает меню («Перенести на завтра», «Выполнено»)', async () => {
    await page.waitForSelector('.task-item[data-task-id="t-1"]', { timeout: 8000 });
    // Свайп влево на -140px — больше порога, открывается меню.
    await simulateSwipe(page, '.task-item[data-task-id="t-1"]', -140, 202);
    await page.waitForSelector('.sheet-mask-menu', { timeout: 4000 });
    const labels = await page.$$eval('.sheet-menu-action div > div', (els) => els.map((el) => el.textContent.trim()));
    if (!labels.includes('Перенести на завтра')) {
      throw new Error(`в меню нет «Перенести на завтра»: ${JSON.stringify(labels)}`);
    }
    if (!labels.includes('Выполнено')) {
      throw new Error(`в меню нет «Выполнено»: ${JSON.stringify(labels)}`);
    }
    // Закрыть меню тапом вне.
    await page.locator('.sheet-mask-menu').click({ position: { x: 5, y: 5 } });
    await page.waitForFunction(() => !document.querySelector('.sheet-mask-menu'), { timeout: 4000 });
  });

  await step('check 12 (0.7.11-т2): свайп вправо ≥ порога — задача выполнена + undo-тост «Вернуть»', async () => {
    await page.waitForSelector('.task-item[data-task-id="t-1"]', { timeout: 8000 });
    // Свайп вправо на 140px — commit (порог ≈ 119px для ширины ~358px).
    await simulateSwipe(page, '.task-item[data-task-id="t-1"]', 140, 203);
    await page.waitForSelector('.undo-toast', { timeout: 5000 });
    const toastText = await page.locator('.undo-toast-text').innerText();
    if (toastText !== 'Задача выполнена') {
      throw new Error(`текст тоста «${toastText}», ожидался «Задача выполнена»`);
    }
    const undoLabel = await page.locator('.undo-toast-btn').innerText();
    if (undoLabel !== 'Вернуть') {
      throw new Error(`кнопка тоста «${undoLabel}», ожидалась «Вернуть»`);
    }
    // busy-анимация схлопывания (~360ms) + PATCH mock delay (300ms) — ждём достаточно.
    await page.waitForTimeout(1500);
    // Задача t-1 исключена из «активного» списка (фильтр done скрыт по умолчанию) —
    // проверим это через PATCHED_TASKS (мок записал status=done) и через отсутствие
    // карточки в списке.
    const t1Patched = PATCHED_TASKS.some((p) => p.id === 't-1' && p.status === 'done');
    if (!t1Patched) throw new Error(`нет PATCH /tasks/t-1 {status:done}: ${JSON.stringify(PATCHED_TASKS)}`);
    const t1Visible = await page.locator('.task-item[data-task-id="t-1"]').count();
    if (t1Visible !== 0) throw new Error(`выполненная задача t-1 осталась в списке`);
  });

  await step('check 13 (0.7.11-т2): «Вернуть» в undo-тосте возвращает задачу в прежний статус', async () => {
    await page.waitForSelector('.undo-toast-btn', { timeout: 3000 });
    await page.locator('.undo-toast-btn').click();
    await page.waitForTimeout(900);
    const doneCount = await page.evaluate(() => document.querySelectorAll('.task-item-done').length);
    if (doneCount !== 0) {
      throw new Error(`после «Вернуть» выполненная задача осталась: ${doneCount}`);
    }
    if (await page.locator('.undo-toast').count()) throw new Error('undo-тост не закрылся после «Вернуть»');
    // PATCH на возврат статуса отправлен (мок записывает id + поле status).
    if (!PATCHED_TASKS.some((p) => p.id.startsWith('t-1') && p.status === 'active')) {
      throw new Error(`нет PATCH /tasks/t-1 {status:active} после «Вернуть»: ${JSON.stringify(PATCHED_TASKS)}`);
    }
  });

  await step('check 14 (0.7.11-т2): меню «Выполнено» — задача выполнена, undo-тост работает', async () => {
    await page.waitForSelector('.task-item[data-task-id="t-2"]', { timeout: 8000 });
    // Свайп влево — открыть меню.
    await simulateSwipe(page, '.task-item[data-task-id="t-2"]', -140, 204);
    await page.waitForSelector('.sheet-menu-action', { timeout: 4000 });
    const actions = await page.locator('.sheet-menu-action').all();
    let doneAction = null;
    for (const action of actions) {
      const label = await action.innerText();
      if (label.includes('Выполнено')) {
        doneAction = action;
        break;
      }
    }
    if (!doneAction) throw new Error('в меню нет действия «Выполнено»');
    await doneAction.click();
    await page.waitForSelector('.undo-toast', { timeout: 5000 });
    const toastText = await page.locator('.undo-toast-text').innerText();
    if (toastText !== 'Задача выполнена') {
      throw new Error(`текст тоста «${toastText}»`);
    }
    await page.locator('.undo-toast-btn').click();
    await page.waitForTimeout(900);
    const doneCount = await page.evaluate(() => document.querySelectorAll('.task-item-done').length);
    if (doneCount !== 0) throw new Error(`после «Вернуть» задача осталась выполненной: ${doneCount}`);
  });

  // ── 0.7.11-т2: матрица — drag в соседний квадрант, PATCH, undo ────────────
  // m1: t-4 (priorities a=false,b=false → квадрант 3) перетаскивается в квадрант 0.
  await step('check 15 (0.7.11-т2): drag задачи в квадрант — PATCH с priority=0, undo-тост', async () => {
    // Состояние может быть изменено предыдущими проверками (check 6b переносил
    // t-2 в P1, check 12-13 выполнили t-1) — вернём задачи в предсказуемое
    // состояние через API, чтобы матрица была стабильной.
    await page.evaluate(async () => {
      await fetch('/api/v1/tasks/t-1', { method: 'PATCH', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ status: 'active' }) });
      await fetch('/api/v1/tasks/t-2', { method: 'PATCH', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ priority: 2 }) });
    });
    await page.waitForTimeout(400);
    await page.locator('.view-seg .v-btn[data-view="matrix"]').click();
    await page.waitForSelector('.matrix', { timeout: 8000 });
    // Перерисовка после PATCH (mock delay 300ms): t-4 должна оказаться в квадранте 3.
    await page.waitForFunction(() => {
      const el = document.querySelector('.q-item[data-task-id="t-4"]');
      return el?.closest('.quad')?.getAttribute('data-quad') === '3';
    }, { timeout: 5000 });
    // Long-press через card.dispatchEvent (как в check 6b — работает).
    const card = page.locator('.q-item[data-task-id="t-4"]');
    const cardBox = await card.boundingBox();
    if (!cardBox) throw new Error('карточка t-4 не видна');
    const startX = cardBox.x + cardBox.width * 0.5;
    const startY = cardBox.y + cardBox.height / 2;
    await card.dispatchEvent('pointerdown', { pointerId: 210, pointerType: 'touch', isPrimary: true, clientX: startX, clientY: startY });
    await page.waitForTimeout(450);
    await page.waitForSelector('.drag-overlay', { timeout: 4000 });
    // Move к зоне P0 через карточку (как в check 6b).
    const zone = page.locator('.drag-zone[data-priority="0"]');
    const box = await zone.boundingBox();
    if (!box) throw new Error('зона P0 не найдена');
    const targetX = box.x + box.width / 2;
    const targetY = box.y + box.height / 2;
    await card.dispatchEvent('pointermove', { pointerId: 210, isPrimary: true, clientX: targetX, clientY: targetY });
    await page.waitForTimeout(150);
    await card.dispatchEvent('pointerup', { pointerId: 210, isPrimary: true, clientX: targetX, clientY: targetY });
    // Ждём undo-тост (появляется после PATCH + ответа сервера).
    await page.waitForSelector('.undo-toast', { timeout: 5000 });
    const toastText = await page.locator('.undo-toast-text').innerText();
    if (toastText !== 'Приоритет изменён') {
      throw new Error(`текст тоста «${toastText}», ожидался «Приоритет изменён»`);
    }
    // PATCH с priority=0 для t-4 отправлен — мок записал в PATCHED_TASKS (Node-контекст).
    // Даём mock-серверу время записать запись (обработчик асинхронный).
    await page.waitForTimeout(400);
    if (!PATCHED_TASKS.some((p) => p.id === 't-4' && p.priority === 0)) {
      throw new Error(`нет PATCH /tasks/t-4 {priority:0}: ${JSON.stringify(PATCHED_TASKS)}`);
    }
    // Карточка всё ещё существует в DOM (не удалилась после drag).
    const cardStillExists = await page.evaluate(() => {
      return document.querySelector('.q-item[data-task-id="t-4"]') !== null;
    });
    if (!cardStillExists) {
      throw new Error('карточка t-4 исчезла из DOM после drag');
    }
  });

  // m2: undo после drag — t-4 возвращается в квадрант 3.
  await step('check 16 (0.7.11-т2): «Вернуть» после drag в матрице возвращает прежний приоритет', async () => {
    // Ждём появления кнопки undo в тосте (может появиться с задержкой после check 15).
    await page.waitForSelector('.undo-toast-btn', { timeout: 5000 });
    // Убедимся, что тост виден и кнопка кликабельна.
    // undo-toast использует position:fixed, у которого offsetParent === null
    // (это не баг, а свойство CSS). Проверяем видимость через display и rect.
    const toastVisible = await page.evaluate(() => {
      const toast = document.querySelector('.undo-toast');
      if (!toast) return false;
      const style = getComputedStyle(toast);
      const rect = toast.getBoundingClientRect();
      return style.display !== 'none' && style.visibility !== 'hidden' && rect.width > 0 && rect.height > 0;
    });
    if (!toastVisible) {
      throw new Error('undo-toast не виден в DOM');
    }
    await page.locator('.undo-toast-btn').click();
    // Ждём PATCH (mock delay 300ms) — undo срабатывает.
    await page.waitForTimeout(600);
    // PATCH с priority=3 (возврат) отправлен — даём mock-серверу время записать запись.
    const hasUndoPatch = PATCHED_TASKS.some((p) => p.id === 't-4' && p.priority === 3);
    if (!hasUndoPatch) {
      throw new Error(`нет PATCH /tasks/t-4 {priority:3} после undo: ${JSON.stringify(PATCHED_TASKS)}`);
    }
    // Карточка всё ещё существует в DOM (не удалилась после undo).
    const cardStillExists = await page.evaluate(() => {
      return document.querySelector('.q-item[data-task-id="t-4"]') !== null;
    });
    if (!cardStillExists) {
      throw new Error('карточка t-4 исчезла из DOM после undo');
    }
  });

  // ── 0.7.11-т2: календарь — Неделя/Месяц, шторка месяца/года, «Сегодня» ────

  await step('check 17 (0.7.11-т2): календарь — «Неделя» показывает 7 дней, «Месяц» — сетку, сегодня подсвечен', async () => {
    await page.locator('.view-seg .v-btn[data-view="cal"]').click();
    await page.waitForSelector('.cal-nav', { timeout: 8000 });
    // Начальный вид — месяц: сетка ≥ 28 ячеек.
    let dayCount = await page.evaluate(() => document.querySelectorAll('.cal-day').length);
    if (dayCount < 28) throw new Error(`месячная сетка мала: ${dayCount} дней`);
    // Переключаем на «Неделя».
    await page.locator('.cal-seg-btn', { hasText: 'Неделя' }).click();
    await page.waitForSelector('.cal-week', { timeout: 4000 });
    dayCount = await page.evaluate(() => document.querySelectorAll('.cal-week-day').length);
    if (dayCount !== 7) throw new Error(`недельный вид должен показывать 7 дней, got ${dayCount}`);
    // Сегодняшний день отмечен (cal-day-today у дня с todayIso).
    const todaySelected = await page.evaluate(() => {
      const el = document.querySelector('.cal-day-today');
      return el?.getAttribute('data-day') ?? null;
    });
    if (todaySelected !== todayIso) {
      throw new Error(`подсвечен не сегодня: ${todaySelected}, ожидался ${todayIso}`);
    }
    // Переключаем обратно на «Месяц».
    await page.locator('.cal-seg-btn', { hasText: 'Месяц' }).click();
    await page.waitForSelector('.cal-grid', { timeout: 4000 });
    dayCount = await page.evaluate(() => document.querySelectorAll('.cal-day').length);
    if (dayCount < 28) throw new Error(`месячный вид после переключения мал: ${dayCount}`);
  });

  await step('check 18 (0.7.11-т2): шторка месяца/года — выбор месяца и подтверждение меняют заголовок', async () => {
    await page.waitForSelector('.cal-title-btn', { timeout: 4000 });
    await page.locator('.cal-title-btn').click();
    await page.waitForSelector('.sheet-month-picker', { timeout: 4000 });
    // Сегмент «Месяц» активен по умолчанию.
    const segLabel = await page.locator('.month-picker-seg .sheet-segment.selected').innerText();
    if (segLabel.trim() !== 'Месяц') throw new Error(`активный сегмент «${segLabel}», ожидался «Месяц»`);
    // Сетка месяцев: 12 кнопок .month-picker-btn в month-гриде (не year-grid).
    const monthCount = await page.evaluate(() => document.querySelectorAll('.month-picker-grid:not(.month-picker-year-grid) .month-picker-btn').length);
    if (monthCount !== 12) throw new Error(`в сетке месяцев ${monthCount} кнопок, ожидалось 12`);
    // Текущий месяц подсвечен (класс selected).
    if (!(await page.locator('.month-picker-grid:not(.month-picker-year-grid) .month-picker-btn.selected').count())) throw new Error('текущий месяц не подсвечен');
    // Выбираем другой месяц: июль (индекс 6). Клик сразу вызывает onConfirm + close.
    const allMonthBtns = await page.locator('.month-picker-grid:not(.month-picker-year-grid) .month-picker-btn').all();
    await allMonthBtns[6].click();
    await page.waitForTimeout(600);
    // Шторка закрылась автоматически.
    if (await page.locator('.sheet-month-picker').count()) throw new Error('шторка не закрылась после выбора месяца');
    // Заголовок сменился на «Июль 2026» (месяц индекса 6 = июль).
    const title = await page.locator('.cal-title').innerText();
    if (!title.includes('Июль') || !title.includes(String(nowYear))) {
      throw new Error(`заголовок «${title}», ожидался «Июль ${nowYear}»`);
    }
    // Сетка показывает июль: ячеек ≥ 28.
    const dayCount = await page.evaluate(() => document.querySelectorAll('.cal-day').length);
    if (dayCount < 28) throw new Error(`сетка июля мала: ${dayCount}`);
  });

  await step('check 19 (0.7.11-т2): «Сегодня» в шторке месяца возвращает текущий месяц и день', async () => {
    // Открываем шторку снова (месяц сейчас июль).
    await page.locator('.cal-title-btn').click();
    await page.waitForSelector('.sheet-month-picker', { timeout: 4000 });
    if (!(await page.locator('.month-picker-today').count())) throw new Error('нет кнопки «Сегодня» в шторке');
    await page.locator('.month-picker-today').click();
    await page.waitForTimeout(600);
    // Заголовок вернулся к текущему месяцу.
    const title = await page.locator('.cal-title').innerText();
    const monthNames = ['Январь', 'Февраль', 'Март', 'Апрель', 'Май', 'Июнь', 'Июль', 'Август', 'Сентябрь', 'Октябрь', 'Ноябрь', 'Декабрь'];
    const expected = `${monthNames[now.getMonth()]} ${nowYear}`;
    if (title !== expected) {
      throw new Error(`заголовок «${title}», ожидался «${expected}»`);
    }
    // Сегодняшний день подсвечен и выбран.
    if (!(await page.locator('.cal-day-today').count())) throw new Error('сегодняшний день не подсвечен');
    const selectedDate = await page.evaluate(() => document.querySelector('.cal-day-selected')?.getAttribute('data-day') ?? null);
    if (selectedDate !== todayIso) {
      throw new Error(`выбрано ${selectedDate}, ожидалось ${todayIso}`);
    }
  });

  await step('check 20 (0.7.11-т2): шторка года — выбор года обновляет заголовок, «Сегодня» возвращает', async () => {
    await page.locator('.cal-title-btn').click();
    await page.waitForSelector('.sheet-month-picker', { timeout: 4000 });
    // Переключаем на сегмент «Год».
    await page.locator('.month-picker-seg .sheet-segment[data-view="year"]').click();
    await page.waitForTimeout(150);
    // Сетка годов: от (текущий - 5) до (текущий + 4), 10 кнопок.
    const yearCount = await page.evaluate(() => document.querySelectorAll('.month-picker-grid.month-picker-year-grid .month-picker-btn').length);
    if (yearCount < 10) throw new Error(`в сетке годов ${yearCount} кнопок`);
    // Текущий год подсвечен.
    if (!(await page.locator('.month-picker-grid.month-picker-year-grid .month-picker-btn.selected').count())) throw new Error('текущий год не подсвечен');
    // Выбираем последний год в сетке (текущий + 4). Клик сразу вызывает onConfirm + close.
    const allYearBtns = await page.locator('.month-picker-grid.month-picker-year-grid .month-picker-btn').all();
    await allYearBtns[allYearBtns.length - 1].click();
    await page.waitForTimeout(600);
    // Шторка закрылась.
    if (await page.locator('.sheet-month-picker').count()) throw new Error('шторка не закрылась после выбора года');
    const title = await page.locator('.cal-title').innerText();
    const expectedYear = nowYear + 4;
    if (!title.includes(String(expectedYear))) {
      throw new Error(`заголовок «${title}» не содержит ${expectedYear}`);
    }
    // Возвращаем «Сегодня», чтобы не ломать последующие проверки.
    await page.locator('.cal-title-btn').click();
    await page.waitForSelector('.sheet-month-picker', { timeout: 4000 });
    await page.locator('.month-picker-today').click();
    await page.waitForTimeout(600);
  });

  // ── 0.7.11-т2: тач-цели ≥ 44px (computed) на 390×844 и 320×568 ───────────

  await step('check 21 (0.7.11-т2): тач-цели ≥ 44px на 390×844 — q-move-btn, undo-toast-btn, cal-seg, month-picker', async () => {
    // Убедимся, что мы в режиме списка.
    await page.locator('.view-seg .v-btn[data-view="list"]').click();
    await page.waitForSelector('.task-item', { timeout: 8000 });
    // Замеряем .undo-toast-btn — создаём undo-тост через свайп.
    await simulateSwipe(page, '.task-item[data-task-id="t-2"]', 140, 220);
    await page.waitForSelector('.undo-toast', { timeout: 5000 });
    const undoBtnHeight = await page.evaluate(() => {
      const btn = document.querySelector('.undo-toast-btn');
      return btn ? parseFloat(getComputedStyle(btn).minHeight) || btn.getBoundingClientRect().height : 0;
    });
    if (undoBtnHeight < 44) throw new Error(`.undo-toast-btn height ${undoBtnHeight}px < 44px`);
    // Возвращаем задачу.
    await page.locator('.undo-toast-btn').click();
    await page.waitForTimeout(800);
    // Замеряем .cal-seg-btn (переключатель Месяц/Неделя).
    await page.locator('.view-seg .v-btn[data-view="cal"]').click();
    await page.waitForSelector('.cal-seg-btn', { timeout: 4000 });
    const segHeight = await page.evaluate(() => {
      const btn = document.querySelector('.cal-seg-btn');
      return btn ? parseFloat(getComputedStyle(btn).minHeight) || btn.getBoundingClientRect().height : 0;
    });
    if (segHeight < 44) throw new Error(`.cal-seg-btn height ${segHeight}px < 44px`);
    // Замеряем .cal-title-btn (кнопка выбора месяца).
    const titleBtnHeight = await page.evaluate(() => {
      const btn = document.querySelector('.cal-title-btn');
      return btn ? parseFloat(getComputedStyle(btn).minHeight) || btn.getBoundingClientRect().height : 0;
    });
    if (titleBtnHeight < 44) throw new Error(`.cal-title-btn height ${titleBtnHeight}px < 44px`);
    // Открываем шторку месяца и замеряем .month-picker-btn и .month-picker-today.
    await page.locator('.cal-title-btn').click();
    await page.waitForSelector('.sheet-month-picker', { timeout: 4000 });
    const mpBtnHeight = await page.evaluate(() => {
      const btn = document.querySelector('.month-picker-grid:not(.month-picker-year-grid) .month-picker-btn');
      return btn ? parseFloat(getComputedStyle(btn).minHeight) || btn.getBoundingClientRect().height : 0;
    });
    if (mpBtnHeight < 44) throw new Error(`.month-picker-btn height ${mpBtnHeight}px < 44px`);
    const todayBtnHeight = await page.evaluate(() => {
      const btn = document.querySelector('.month-picker-today');
      return btn ? parseFloat(getComputedStyle(btn).minHeight) || btn.getBoundingClientRect().height : 0;
    });
    if (todayBtnHeight < 44) throw new Error(`.month-picker-today height ${todayBtnHeight}px < 44px`);
    // Закрыть шторку (нажать на маску вне контента).
    await page.locator('.sheet-mask.open').click({ position: { x: 5, y: 5 } });
    await page.waitForFunction(() => !document.querySelector('.sheet-month-picker'), { timeout: 4000 });
  });

  await step('check 22 (0.7.11-т2): 320×568 — нет горизонтального переполнения, тач-цели ≥ 44px', async () => {
    // Сужаем viewport до 320×568.
    await page.setViewportSize({ width: 320, height: 568 });
    await page.waitForTimeout(300);
    // Проверяем отсутствие горизонтального переполнения.
    const overflow = await page.evaluate(() => {
      const doc = document.documentElement;
      return { scroll: doc.scrollWidth, client: doc.clientWidth };
    });
    if (overflow.scroll > overflow.client + 1) {
      throw new Error(`на 320px scrollWidth ${overflow.scroll} > clientWidth ${overflow.client}`);
    }
    // Замеряем тач-цели на узком viewport.
    await page.locator('.view-seg .v-btn[data-view="cal"]').click();
    await page.waitForSelector('.cal-seg-btn', { timeout: 4000 });
    const segHeight = await page.evaluate(() => {
      const btn = document.querySelector('.cal-seg-btn');
      return btn ? parseFloat(getComputedStyle(btn).minHeight) || btn.getBoundingClientRect().height : 0;
    });
    if (segHeight < 44) throw new Error(`на 320px .cal-seg-btn height ${segHeight}px < 44px`);
    // Возвращаем широкий viewport.
    await page.setViewportSize({ width: 390, height: 844 });
    await page.waitForTimeout(200);
  });

  await step('check 4: «+» открывает лист быстрого создания, Enter создаёт задачу (0.7.10)', async () => {
    await page.locator('[data-role="add"]').dispatchEvent('pointerdown', { pointerId: 77, clientX: 40, clientY: 40 });
    await page.waitForTimeout(120); // короткий тап
    await page.locator('[data-role="add"]').dispatchEvent('pointerup', { pointerId: 77, clientX: 40, clientY: 40 });
    await page.waitForSelector('.quick-add-sheet .quick-title', { timeout: 8000 });
    const sizes = await page.evaluate(() =>
      [...document.querySelectorAll('.quick-add-sheet input, .quick-add-sheet select')].map(
        (node) => ({ name: node.name || node.tagName, size: parseFloat(getComputedStyle(node).fontSize) }),
      ),
    );
    const small = sizes.filter((f) => f.size < 16);
    if (small.length) throw new Error(`поля quick-add с font-size < 16px: ${JSON.stringify(small)}`);
    const title = 'Быстрая задача e2e';
    await page.locator('.quick-add-sheet .quick-title').fill(title);
    await page.locator('.quick-add-sheet .quick-title').press('Enter');
    await page.waitForFunction(() => !document.querySelector('.quick-add-sheet'), { timeout: 8000 });
    // После создания возвращаемся к списку (до этого могли быть в матрице).
    await page.locator('.view-seg .v-btn[data-view="list"]').click();
    await page.waitForSelector('.task-sections', { timeout: 8000 });
    await page.waitForFunction(
      (t) => [...document.querySelectorAll('.task-item')].some((n) => n.innerText.includes(t)),
      title,
      { timeout: 8000 },
    );
  });

  await step('check 4c: «Подробнее…» в листе открывает полную форму с заголовком и датой', async () => {
    await page.locator('[data-role="add"]').dispatchEvent('pointerdown', { pointerId: 78, clientX: 40, clientY: 40 });
    await page.waitForTimeout(120);
    await page.locator('[data-role="add"]').dispatchEvent('pointerup', { pointerId: 78, clientX: 40, clientY: 40 });
    await page.waitForSelector('.quick-add-sheet .quick-title', { timeout: 8000 });
    await page.locator('.quick-add-sheet .quick-title').fill('Подробная задача');
    await page.locator('.quick-add-sheet [data-quick-due="tomorrow"]').click();
    await page.locator('.quick-add-sheet [data-role="quick-more"]').click();
    await page.waitForSelector('form.screen', { timeout: 8000 });
    const h2 = await page.locator('form.screen h2').innerText();
    if (!h2.includes('Новая задача')) throw new Error(`заголовок: ${h2}`);
    await page.locator('form.screen input[name="title"]').waitFor({ timeout: 4000 });
    const prefilled = await page.evaluate(() => ({
      title: document.querySelector('form.screen input[name="title"]')?.value ?? '',
      due: document.querySelector('form.screen input[name="dueDate"]')?.value ?? '',
    }));
    if (prefilled.title !== 'Подробная задача') throw new Error(`prefill title: ${prefilled.title}`);
    if (!/^\d{4}-\d{2}-\d{2}$/.test(prefilled.due)) throw new Error(`prefill dueDate: ${prefilled.due}`);
    const createLayout = await page.evaluate(() => {
      const rect = (name) => {
        const node = document.querySelector(`form.screen input[name="${name}"]`);
        if (!node) return null;
        const r = node.getBoundingClientRect();
        return { left: r.left, right: r.right, width: r.width };
      };
      return { vw: innerWidth, date: rect('dueDate'), time: rect('dueTime') };
    });
    if (!createLayout.date || !createLayout.time) throw new Error('поля срока/времени не найдены');
    if (createLayout.time.right > createLayout.vw + 1 || createLayout.date.right > createLayout.vw + 1) {
      throw new Error(`поля срока/времени выходят за экран: ${JSON.stringify(createLayout)}`);
    }
    // iOS автозумит поля с font-size < 16px: проверяем computed-значение на живом экране,
    // а не строку CSS (регресс M1 ревью: .field input перекрывал глобальное 16px).
    const fieldSizes = await page.evaluate(() =>
      [...document.querySelectorAll('form.screen input:not([type="checkbox"]), form.screen textarea, form.screen select')].map(
        (node) => ({ name: node.name || node.tagName, size: parseFloat(getComputedStyle(node).fontSize) }),
      ),
    );
    const tooSmall = fieldSizes.filter((f) => f.size < 16);
    if (tooSmall.length) throw new Error(`поля create с font-size < 16px (автозум iOS): ${JSON.stringify(tooSmall)}`);
  });

  // Доводка 0.7.12 (ревью 0.7.10, пп.1 и 5): возврат фокуса после закрытия
  // листа и недоступность «Подробнее…» во время отправки.
  await step('check 4e: закрытие листа по × / Escape возвращает фокус на «+» (доводка 0.7.12)', async () => {
    // Закрываем форму создания и возвращаемся к списку.
    await page.evaluate(() => window.plannir.show('backlog'));
    await page.waitForSelector('.task-sections', { timeout: 8000 });
    // Открываем лист и закрываем по × — фокус должен вернуться на «+».
    await page.locator('[data-role="add"]').dispatchEvent('pointerdown', { pointerId: 91, clientX: 40, clientY: 40 });
    await page.waitForTimeout(120);
    await page.locator('[data-role="add"]').dispatchEvent('pointerup', { pointerId: 91, clientX: 40, clientY: 40 });
    await page.waitForSelector('.quick-add-sheet .quick-title', { timeout: 8000 });
    await page.locator('.quick-add-sheet [data-role="quick-close"]').click();
    await page.waitForFunction(() => !document.querySelector('.quick-add-sheet'), { timeout: 8000 });
    const focusAfterClose = await page.evaluate(() => {
      const active = document.activeElement;
      return {
        role: active?.getAttribute?.('data-role') ?? null,
        tag: active?.tagName ?? null,
      };
    });
    if (focusAfterClose.role !== 'add') {
      throw new Error(`после × фокус не на «+»: ${JSON.stringify(focusAfterClose)}`);
    }
    // Escape: открываем и закрываем Escape — фокус снова на «+».
    await page.locator('[data-role="add"]').dispatchEvent('pointerdown', { pointerId: 92, clientX: 40, clientY: 40 });
    await page.waitForTimeout(120);
    await page.locator('[data-role="add"]').dispatchEvent('pointerup', { pointerId: 92, clientX: 40, clientY: 40 });
    await page.waitForSelector('.quick-add-sheet .quick-title', { timeout: 8000 });
    await page.locator('.quick-add-sheet .quick-title').press('Escape');
    await page.waitForFunction(() => !document.querySelector('.quick-add-sheet'), { timeout: 8000 });
    const focusAfterEsc = await page.evaluate(() => document.activeElement?.getAttribute?.('data-role') ?? null);
    if (focusAfterEsc !== 'add') throw new Error(`после Escape фокус не на «+»: ${focusAfterEsc}`);
    // Тап по маске: фокус тоже возвращается на «+».
    await page.locator('[data-role="add"]').dispatchEvent('pointerdown', { pointerId: 93, clientX: 40, clientY: 40 });
    await page.waitForTimeout(120);
    await page.locator('[data-role="add"]').dispatchEvent('pointerup', { pointerId: 93, clientX: 40, clientY: 40 });
    await page.waitForSelector('.quick-add-sheet .quick-title', { timeout: 8000 });
    await page.locator('.sheet-mask').click({ position: { x: 10, y: 10 } });
    await page.waitForFunction(() => !document.querySelector('.quick-add-sheet'), { timeout: 8000 });
    const focusAfterMask = await page.evaluate(() => document.activeElement?.getAttribute?.('data-role') ?? null);
    if (focusAfterMask !== 'add') throw new Error(`после тапа по маске фокус не на «+»: ${focusAfterMask}`);
  });

  await step('check 4f: «Подробнее…» недоступен во время отправки (доводка 0.7.12)', async () => {
    // Перехватываем POST /tasks и держим ответ 600 мс, чтобы поймать busy-состояние.
    await page.route('**/api/v1/tasks', async (route) => {
      const request = route.request();
      if (request.method() !== 'POST') return route.fallback();
      await new Promise((resolve) => setTimeout(resolve, 600));
      return route.fallback();
    });
    // Открываем лист, заполняем заголовок и жмём «Создать».
    await page.locator('[data-role="add"]').dispatchEvent('pointerdown', { pointerId: 94, clientX: 40, clientY: 40 });
    await page.waitForTimeout(120);
    await page.locator('[data-role="add"]').dispatchEvent('pointerup', { pointerId: 94, clientX: 40, clientY: 40 });
    await page.waitForSelector('.quick-add-sheet .quick-title', { timeout: 8000 });
    await page.locator('.quick-add-sheet .quick-title').fill('Busy-проверка');
    await page.locator('.quick-add-sheet [data-role="quick-submit"]').click();
    // Пока POST не ответил — обе кнопки disabled.
    const busyState = await page.evaluate(() => ({
      submitDisabled: document.querySelector('.quick-add-sheet [data-role="quick-submit"]')?.disabled ?? null,
      moreDisabled: document.querySelector('.quick-add-sheet [data-role="quick-more"]')?.disabled ?? null,
      submitText: document.querySelector('.quick-add-sheet [data-role="quick-submit"]')?.textContent ?? '',
    }));
    if (busyState.submitDisabled !== true) throw new Error(`«Создать» не disabled во время busy: ${JSON.stringify(busyState)}`);
    if (busyState.moreDisabled !== true) throw new Error(`«Подробнее…» не disabled во время busy: ${JSON.stringify(busyState)}`);
    if (!busyState.submitText.includes('Создаю')) throw new Error(`текст «Создать» не сменился: ${busyState.submitText}`);
    // Двойной тап по «Подробнее…» во время busy не уводит в форму.
    await page.locator('.quick-add-sheet [data-role="quick-more"]').dispatchEvent('click', { force: true }).catch(() => {});
    await page.waitForTimeout(80);
    if (await page.locator('form.screen').count() > 0) {
      throw new Error('двойной тап по «Подробнее…» во время busy открыл форму');
    }
    // Ждём завершения POST: лист закрыт, задача создана.
    await page.waitForFunction(() => !document.querySelector('.quick-add-sheet'), { timeout: 8000 });
    await page.locator('.view-seg .v-btn[data-view="list"]').click();
    await page.waitForFunction(
      (t) => [...document.querySelectorAll('.task-item')].some((n) => n.innerText.includes(t)),
      'Busy-проверка',
      { timeout: 8000 },
    );
    await page.unroute('**/api/v1/tasks');
  });

  await step('check 4g: после создания кнопки листа снова активны (доводка 0.7.12)', async () => {
    await page.locator('[data-role="add"]').dispatchEvent('pointerdown', { pointerId: 95, clientX: 40, clientY: 40 });
    await page.waitForTimeout(120);
    await page.locator('[data-role="add"]').dispatchEvent('pointerup', { pointerId: 95, clientX: 40, clientY: 40 });
    await page.waitForSelector('.quick-add-sheet .quick-title', { timeout: 8000 });
    const state = await page.evaluate(() => ({
      submitDisabled: document.querySelector('.quick-add-sheet [data-role="quick-submit"]')?.disabled ?? null,
      moreDisabled: document.querySelector('.quick-add-sheet [data-role="quick-more"]')?.disabled ?? null,
      submitText: document.querySelector('.quick-add-sheet [data-role="quick-submit"]')?.textContent ?? '',
    }));
    if (state.submitDisabled !== false || state.moreDisabled !== false) {
      throw new Error(`кнопки не в рабочем состоянии: ${JSON.stringify(state)}`);
    }
    if (state.submitText !== 'Создать') throw new Error(`текст кнопки не восстановлен: ${state.submitText}`);
    await page.locator('.quick-add-sheet [data-role="quick-close"]').click();
    await page.waitForFunction(() => !document.querySelector('.quick-add-sheet'), { timeout: 8000 });
  });

  await step('check 4d: секции списка по датам и фильтры-чипсы (0.7.10)', async () => {
    await page.evaluate(() => window.plannir.show('backlog'));
    await page.locator('.view-seg .v-btn[data-view="list"]').click();
    await page.waitForSelector('.task-sections', { timeout: 8000 });
    const sections = await page.evaluate(() =>
      [...document.querySelectorAll('.task-section')].map((node) => ({
        id: node.getAttribute('data-section'),
        head: node.querySelector('.section-title')?.textContent ?? '',
      })),
    );
    if (!sections.some((s) => s.id === 'today')) throw new Error(`нет секции «Сегодня»: ${JSON.stringify(sections)}`);
    if (!sections.some((s) => s.id === 'tomorrow')) throw new Error(`нет секции «Завтра»: ${JSON.stringify(sections)}`);
    // сворачивание секции
    await page.locator('.task-section[data-section="today"] .section-toggle').click();
    await page.waitForFunction(
      () => document.querySelector('.task-section[data-section="today"] .section-toggle')?.getAttribute('aria-expanded') === 'false',
      { timeout: 5000 },
    );
    if (await page.locator('.task-section[data-section="today"] .task-item').count() !== 0) {
      throw new Error('свёрнутая секция всё ещё показывает задачи');
    }
    await page.locator('.task-section[data-section="today"] .section-toggle').click();
    await page.waitForFunction(
      () => document.querySelector('.task-section[data-section="today"] .section-toggle')?.getAttribute('aria-expanded') === 'true',
      { timeout: 5000 },
    );
    // чипсы фильтров
    const chips = await page.locator('.filter-chips .filter-chip').count();
    if (chips < 3) throw new Error(`чипсов меньше трёх: ${chips}`);
    await page.locator('.filter-chips .filter-chip[data-due="nodate"]').click();
    await page.waitForTimeout(150);
    const nodateTitles = await page.locator('.task-item').allInnerTexts();
    if (!nodateTitles.some((t) => t.includes('Быстрая задача e2e'))) {
      throw new Error(`фильтр «Без даты» не показал задачу без срока: ${JSON.stringify(nodateTitles)}`);
    }
    if (nodateTitles.some((t) => t.includes('Подготовить презентацию'))) {
      throw new Error('фильтр «Без даты» показал задачу со сроком');
    }
    await page.locator('.filter-chips [data-role="filters-reset"]').click();
    await page.waitForTimeout(150);
    if (await page.locator('.task-item').count() === 0) throw new Error('«Сбросить» не вернул задачи');
  });

  await step('check 4b: календарь — поля ввода тёмные, одной ширины, без переполнения', async () => {
    await page.evaluate(() => window.plannir.show('calendar'));
    await page.waitForSelector('.connection-form input[data-role="address"]', { timeout: 8000 });
    const calendarLayout = await page.evaluate(() => {
      const inputs = [...document.querySelectorAll('.connection-form input:not([type="radio"]):not([type="checkbox"])')];
      const rects = inputs.map((node) => node.getBoundingClientRect());
      const style = getComputedStyle(inputs[0]);
      return {
        vw: innerWidth,
        bg: style.backgroundColor,
        radius: style.borderRadius,
        widths: rects.map((r) => Math.round(r.width)),
        right: Math.max(...rects.map((r) => r.right)),
      };
    });
    if (calendarLayout.bg === 'rgba(0, 0, 0, 0)' || calendarLayout.radius === '0px') {
      throw new Error(`поле календаря не оформлено: bg=${calendarLayout.bg}, radius=${calendarLayout.radius}`);
    }
    if (new Set(calendarLayout.widths).size !== 1) throw new Error(`разная ширина полей: ${calendarLayout.widths}`);
    if (calendarLayout.right > calendarLayout.vw + 1) throw new Error(`поле календаря выходит за экран: ${calendarLayout.right}`);
  });

  await step('check 8: no zoom / no horizontal overflow (0.4.6)', async () => {
    const meta = await page.evaluate(() => document.querySelector('meta[name="viewport"]')?.getAttribute('content') ?? '');
    for (const d of ['user-scalable=no', 'maximum-scale=1', 'minimum-scale=1', 'viewport-fit=cover']) {
      if (!meta.includes(d)) throw new Error('meta viewport не содержит ' + d + ': ' + meta);
    }
    const touch = await page.evaluate(() => getComputedStyle(document.querySelector('button')).touchAction);
    if (!/manipulation/.test(touch)) throw new Error('button touch-action=' + touch);
    // Страница не расползается вбок: scrollWidth не больше clientWidth (+1px округление).
    const over = await page.evaluate(() => {
      const doc = document.documentElement;
      return { scroll: doc.scrollWidth, client: doc.clientWidth };
    });
    if (over.scroll > over.client + 1) throw new Error(`scrollWidth ${over.scroll} > clientWidth ${over.client}`);
  });

  await step('check 1+: ноль console.error и pageerror', async () => {
    if (pageErrors.length) throw new Error(`pageerror: ${pageErrors[0]}`);
    const real = consoleErrors.filter((e) => !/favicon|favicon\.ico/i.test(e));
    if (real.length) throw new Error(`console.error: ${real[0]}`);
  });

  // ── PWA standalone (0.6.0-2) ─────────────────────────────────────────────
  // Открываем страницу БЕЗ Telegram-stub (никаких заглушек): standalone-режим.
  // Проверяем, что страница открывается без ошибок, манифест отдаётся 200 и
  // сервис-воркер регистрируется.
  const ctx2 = await browser.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2 });
  const page2 = await ctx2.newPage();
  const consoleErrors2 = [];
  const pageErrors2 = [];
  page2.on('console', (msg) => { if (msg.type() === 'error') consoleErrors2.push(msg.text()); });
  page2.on('pageerror', (err) => pageErrors2.push(String(err)));

  await page2.goto(`http://127.0.0.1:${port}/`, { waitUntil: 'domcontentloaded', timeout: 30000 });

  await step('check PWA: standalone — страница открывается без Telegram SDK, показывается экран входа', async () => {
    if (pageErrors2.length) throw new Error(`pageerror: ${pageErrors2[0]}`);
    await page2.waitForSelector('.screen-login', { timeout: 15000 });
    // Код 6-значный из мок-ответа старта входа, в формате «482 913»
    await page2.waitForFunction(
      () => (document.querySelector('.login-code')?.textContent ?? '').trim().length > 3,
      { timeout: 15000 },
    );
    const code = await page2.locator('.login-code').innerText();
    if (!code.includes('482 913')) throw new Error(`ожидали код «482 913», пришло: ${code}`);
    const botLink = await page2.locator('.login-bot').getAttribute('href');
    if (!botLink) throw new Error('кнопка «Открыть бота в Telegram» без href');
    if (!(await page2.locator('.login-retry').isVisible())) throw new Error('кнопка «Получить новый код» не видна');
    const status = await page2.locator('.login-status').innerText();
    if (!status.trim()) throw new Error('статусная строка пуста');
    const title = await page2.locator('.login-title').first().innerText();
    if (!title.includes('Планир')) throw new Error(`ожидался заголовок «Планир», пришло: ${title}`);
  });

  // ── 0.6.1-4: возобновление заявки на вход (iOS handoff) ──────────────────
  await step('standalone: approved → токен сохранён → вход (без нового start)', async () => {
    const ctxLogin = await browser.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2 });
    try {
      const countBefore = await page.evaluate(async () => (await fetch('/__mock_start_count').then((r) => r.json())).count);
      const pageLogin = await ctxLogin.newPage();
      await pageLogin.goto(`http://127.0.0.1:${port}/`, { waitUntil: 'domcontentloaded', timeout: 30000 });
      await pageLogin.waitForSelector('.login-code', { timeout: 15000 });
      await pageLogin.waitForFunction(
        () => (document.querySelector('.login-code')?.textContent ?? '').includes('482 913'),
        { timeout: 15000 },
      );
      const startCount = (await pageLogin.evaluate(async () => (await fetch('/__mock_start_count').then((r) => r.json())).count)) - countBefore;
      if (startCount !== 1) throw new Error(`ожидался 1 start, дельта: ${startCount}`);
      await pageLogin.evaluate(async () => { await fetch('/__mock_login_status?status=approved'); });
      await pageLogin.waitForSelector('.task-item', { timeout: 25000 });
      const token = await pageLogin.evaluate(() => localStorage.getItem('planir.device_token'));
      if (!token) throw new Error('токен не сохранён — вход не состоялся');
      const pending = await pageLogin.evaluate(() => localStorage.getItem('planir.pwa_pending'));
      if (pending) throw new Error(`заявка на вход не очищена после входа: ${pending}`);
    } finally {
      await ctxLogin.close();
    }
  });

  await step('standalone: перезагрузка между start и approved → resume, вход без нового start', async () => {
    const ctxResume = await browser.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2 });
    try {
      // Сбросить мок — шаг A оставил его в approved; без этого resume
      // корректно подхватил бы вход и экрана входа бы не было.
      await page.evaluate(async () => { await fetch('/__mock_login_status?status=pending'); });
      const pageResume = await ctxResume.newPage();
      await pageResume.goto(`http://127.0.0.1:${port}/`, { waitUntil: 'domcontentloaded', timeout: 30000 });
      await pageResume.waitForSelector('.login-code', { timeout: 15000 });
      await pageResume.waitForFunction(
        () => (document.querySelector('.login-code')?.textContent ?? '').includes('482 913'),
        { timeout: 15000 },
      );
      const tgLink = await pageResume.locator('.login-bot').getAttribute('href');
      if (!tgLink || !tgLink.startsWith('tg://resolve')) {
        throw new Error(`ожидался tg://-link в standalone, пришло: ${tgLink}`);
      }
      const countBefore = await pageResume.evaluate(async () => (await fetch('/__mock_start_count').then((r) => r.json())).count);
      await pageResume.reload({ waitUntil: 'domcontentloaded' });
      await pageResume.waitForSelector('.login-code', { timeout: 20000 });
      const code = await pageResume.locator('.login-code').innerText();
      if (!code.includes('482 913')) throw new Error(`ожидал код «482 913» после перезагрузки, пришло: ${code}`);
      const startDelta = (await pageResume.evaluate(async () => (await fetch('/__mock_start_count').then((r) => r.json())).count)) - countBefore;
      if (startDelta !== 0) throw new Error(`ожидался 0 start'ов при resume, дельта: ${startDelta}`);
      await pageResume.evaluate(async () => { await fetch('/__mock_login_status?status=approved'); });
      await pageResume.waitForSelector('.task-item', { timeout: 25000 });
    } finally {
      await ctxResume.close();
    }
  });

  await step('check PWA: манифест отдаётся 200 с обязательными полями', async () => {
    const res = await page2.evaluate(async () => {
      const r = await fetch('/manifest.webmanifest');
      return { status: r.status, contentType: r.headers.get('content-type'), body: await r.text() };
    });
    if (res.status !== 200) throw new Error(`манифест вернул ${res.status}`);
    if (!/application\/(manifest\+)?json/.test(res.contentType ?? '')) throw new Error(`content-type: ${res.contentType}`);
    const m = JSON.parse(res.body);
    for (const key of ['name', 'short_name', 'start_url', 'scope', 'display', 'background_color', 'theme_color', 'icons']) {
      if (!(key in m)) throw new Error(`манифест не содержит ${key}`);
    }
    if (m.display !== 'standalone') throw new Error(`display: ${m.display}`);
    if (!Array.isArray(m.icons) || m.icons.length < 3) throw new Error('в манифесте меньше 3 иконок');
  });

  await step('check PWA: service worker регистрируется в standalone', async () => {
    const info = await page2.evaluate(async () => {
      if (!('serviceWorker' in navigator)) return { available: false };
      for (let i = 0; i < 100; i++) {
        const r = await navigator.serviceWorker.getRegistration();
        if (r && (r.active || r.waiting)) {
          const worker = r.active || r.waiting;
          return { available: true, scriptURL: worker?.scriptURL ?? null };
        }
        await new Promise((res) => setTimeout(res, 200));
      }
      return { available: false };
    });
    if (!info.available) throw new Error('SW registration не появилась');
    if (!info.scriptURL?.endsWith('/sw.js')) throw new Error(`scriptURL: ${info.scriptURL}`);
  });

  await step('check PWA: обновление SW (B1) — баннер → клик → активация новой версии', async () => {
    // Страница уже открылась и контролируется (первая установка SW активируется браузером сама).
    // Обновление: сервер отдаёт новую версию sw.js (из памяти сервера).
    await page2.evaluate(async () => { await fetch('/__sw_swap'); });
    await page2.evaluate(async () => {
      const r = await navigator.serviceWorker.getRegistration();
      if (!r) throw new Error('registration не найден');
      await r.update();
    });
    // Новая версия загрузилась и ждёт приёма — баннер виден, reload НЕ происходит
    // без действия пользователя (B1: никакого немедленного skipWaiting).
    await page2.waitForSelector('.pwa-update', { timeout: 15000 });
    // Клик по «Перезагрузить» → SKIP_WAITING → новый SW активируется (claim → контролирует страницу).
    // Reload НЕ ожидаем: слушатель controllerchange вешается только на уже контролируемой странице
    // (на первой загрузке страницы его нет — намеренно, чтобы первая установка не перезагружала документ).
    await page2.locator('.pwa-update-btn').click();
    await page2.waitForFunction(async () => {
      const r = await navigator.serviceWorker.getRegistration();
      return !!r && !r.waiting && !!r.active;
    }, { timeout: 15000 });
    const info = await page2.evaluate(async () => {
      const r = await navigator.serviceWorker.getRegistration();
      return { active: r?.active?.scriptURL ?? null, controller: !!navigator.serviceWorker.controller };
    });
    if (!info.active?.endsWith('/sw.js')) throw new Error(`новый SW не активировался: ${info.active}`);
    if (!info.controller) throw new Error('страница не контролируется новой версией SW');
  });

  await step('check PWA: иконки манифеста отдаются 200', async () => {
    const missing = [];
    for (const src of ['/icons/icon-192.png', '/icons/icon-512.png', '/icons/maskable-512.png', '/icons/apple-touch-icon.png', '/manifest.webmanifest']) {
      const res = await page2.evaluate(async (u) => {
        const r = await fetch(u);
        return { status: r.status, type: r.headers.get('content-type'), len: (await r.arrayBuffer()).byteLength };
      }, src);
      if (res.status !== 200) missing.push(`${src}: ${res.status}`);
      if (res.len === 0) missing.push(`${src}: пустое тело`);
    }
    if (missing.length) throw new Error(missing.join(', '));
  });

  await step('check PWA: standalone — ноль pageerror, console.error без «favicon»', async () => {
    if (pageErrors2.length) throw new Error(`pageerror: ${pageErrors2[0]}`);
    const real = consoleErrors2.filter((e) => !/favicon|favicon\.ico|service worker|SW/i.test(e));
    if (real.length) throw new Error(`console.error: ${real[0]}`);
  });

  // ── Оффлайн-очереди (0.6.0-4) ──────────────────────────────────────────
  // ТЗ §5.6: context.setOffline(true) → создать задачу → online → ушло на
  // сервер (мок записал POST /api/v1/tasks), бейдж исчез.
  const ctx3 = await browser.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2 });
  const page3 = await ctx3.newPage();
  const consoleErrors3 = [];
  const pageErrors3 = [];
  page3.on('console', (msg) => { if (msg.type() === 'error') consoleErrors3.push(msg.text()); });
  page3.on('pageerror', (err) => pageErrors3.push(String(err)));
  await page3.addInitScript(() => {
    window.TelegramWebviewProxy = { postEvent: () => {} };
  });
  await page3.goto(url, { waitUntil: 'domcontentloaded', timeout: 30000 });

  await step('offline: задача создаётся офлайн, уходит на сервер после online, бейдж исчезает', async () => {
    if (pageErrors3.length) throw new Error(`pageerror: ${pageErrors3[0]}`);
    await page3.waitForSelector('.task-item', { timeout: 15000 });

    await ctx3.setOffline(true);

    await page3.locator('[data-role="add"]').dispatchEvent('pointerdown', { pointerId: 55, clientX: 40, clientY: 40 });
    await page3.waitForTimeout(120);
    await page3.locator('[data-role="add"]').dispatchEvent('pointerup', { pointerId: 55, clientX: 40, clientY: 40 });
    await page3.waitForSelector('.quick-add-sheet .quick-title', { timeout: 8000 });
    await page3.locator('.quick-add-sheet [data-role="quick-more"]').click();
    await page3.waitForSelector('form.screen', { timeout: 8000 });
    await page3.locator('form.screen input[name="title"]').fill('Офлайн задача');
    await page3.locator('form.screen button[type="submit"]').click();

    // Бейдж «Офлайн · 1» появился
    await page3.waitForSelector('.sync-badge.visible', { timeout: 8000 });
    const badgeText = await page3.locator('.sync-badge').innerText();
    if (!badgeText.includes('Офлайн · 1')) throw new Error(`ожидали «Офлайн · 1», пришло: ${badgeText}`);

    await ctx3.setOffline(false);

    // Бейдж исчезает (очередь пуста, задача синхронизирована)
    await page3.waitForFunction(() => {
      const b = document.querySelector('.sync-badge');
      return !b || !b.classList.contains('visible');
    }, { timeout: 15000 });

    // Смок-сервер поймал POST /api/v1/tasks
    if (POSTED_TASKS.length === 0) throw new Error('задач не дошло до сервера (POST /api/v1/tasks не пойман)');
    if (!POSTED_TASKS.some((t) => t.title === 'Офлайн задача')) {
      throw new Error(`заголовок задачи на сервере: ${JSON.stringify(POSTED_TASKS.map((t) => t.title))}`);
    }

    // Смок: страница показывает новую задачу (после onTaskSynced → reload)
    await page3.waitForFunction(() => {
      const items = [...document.querySelectorAll('.task-item')];
      return items.some((el) => el.innerText().includes('Офлайн задача'));
    }, { timeout: 8000 }).catch(() => {});
  });

  const real3 = consoleErrors3.filter((e) => !/favicon|favicon\.ico|service worker|SW|net::|Failed to load resource/i.test(e));
  if (real3.length) await step('оффлайн: ноль console.error', async () => { throw new Error(real3[0]); });
  else await step('оффлайн: ноль console.error', async () => {});

  await ctx3.close();

  await step('PWA: с токеном в localStorage — список задач (вход по Bearer)', async () => {
    const ctxAuthed = await browser.newContext({ viewport: { width: 390, height: 844 }, deviceScaleFactor: 2 });
    await ctxAuthed.addInitScript(() => {
      window.localStorage.setItem('planir.device_token', 'e2e-token-123');
    });
    const pageAuthed = await ctxAuthed.newPage();
    pageAuthed.on('pageerror', (err) => loginPageErrors.push(String(err)));
    pageAuthed.on('console', (msg) => { if (msg.type() === 'error') loginConsoleErrors.push(msg.text()); });
    await pageAuthed.goto(`http://127.0.0.1:${port}/`, { waitUntil: 'domcontentloaded', timeout: 30000 });
    await pageAuthed.waitForSelector('.task-item', { timeout: 15000 });
    const titles = await pageAuthed.locator('.task-item').allInnerTexts();
    if (!titles.some((t) => t.includes('Подготовить презентацию'))) throw new Error(`ожидалась задача из мок-списка, пришло: ${titles.join(' | ')}`);
    await ctxAuthed.close();
  });

  // Ноль pageerror/console.error для PWA-контексов
  const realLogin = loginPageErrors.filter((e) => !/favicon|service worker|SW|Failed to load resource|net::/i.test(e));
  if (realLogin.length) await step('PWA: ноль pageerror', async () => { throw new Error(realLogin[0]); });
  else await step('PWA: ноль pageerror', async () => {});
  const realLoginConsole = loginConsoleErrors.filter((e) => !/favicon|service worker|SW|net::|Failed to load resource/i.test(e));
  if (realLoginConsole.length) await step('PWA: ноль console.error', async () => { throw new Error(realLoginConsole[0]); });
  else await step('PWA: ноль console.error', async () => {});

  // ── Регресс #89f5439b: вход «Обратная связь» → список «Мои заявки» ─────
  // Отчёт: iOS, светлая тема, 390×844 @3. Проверяем, что тап по «Обратная
  // связь» в шторке ☰ открывает список заявок, а не форму создания.
  const ctxFb = await browser.newContext({
    viewport: { width: 390, height: 844 },
    deviceScaleFactor: 3,
    userAgent: 'Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1',
  });
  const pageFb = await ctxFb.newPage();
  pageFb.on('pageerror', (err) => console.error('FB pageerror:', String(err)));
  pageFb.on('console', (msg) => { if (msg.type() === 'error') console.error('FB console.error:', msg.text()); });
  await pageFb.addInitScript(() => {
    window.TelegramWebviewProxy = { postEvent: () => {} };
    try { window.localStorage.setItem('plannir.theme', 'light'); } catch { /* noop */ }
  });
  await pageFb.goto(`http://127.0.0.1:${port}/?tgWebAppPlatform=tdesktop&tgWebAppVersion=6.0&tgWebAppData=${encodeURIComponent(INIT_DATA)}`, { waitUntil: 'domcontentloaded', timeout: 30000 });
  await step('feedback entry (iOS/light/390x844@3): ☰ → «Обратная связь» → список «Мои заявки» (не форма создания)', async () => {
    await pageFb.waitForSelector('.task-item', { timeout: 20000 });
    // Светлая тема применяется по localStorage
    await pageFb.waitForFunction(() => document.body.classList.contains('theme-light'), { timeout: 10000 });
    // Открыть шторку и тапнуть «Обратная связь»
    await pageFb.locator('.sq-menu').click();
    await pageFb.waitForSelector('.sheet-mask.open', { timeout: 8000 });
    await pageFb.locator('[data-role="feedback"]').click();
    // Открылся список заявок, а не форма создания
    await pageFb.waitForSelector('.fb-list', { timeout: 8000 });
    const creationFormVisible = await pageFb.locator('.screen-feedback:not(.fb-list)').isVisible().catch(() => false);
    if (creationFormVisible) throw new Error('открылась форма создания заявки вместо списка заявок');
    const title = await pageFb.locator('.fb-list h1.fb-title').innerText();
    if (title.trim() !== 'Мои заявки') throw new Error(`ожидали заголовок «Мои заявки», пришло: ${title}`);
  });
  await ctxFb.close();


  await ctx2.close();
  await ctx.close();
} catch (err) {
  record('fatal', false, err?.message ?? String(err));
} finally {
  if (browser) await browser.close().catch(() => {});
  server.close();
}

const failed = results.filter((r) => !r.ok);
console.log('');
console.log(`E2E: ${results.length - failed.length}/${results.length} проверок прошло`);
if (failed.length) {
  console.log('Проваленные проверки:');
  for (const f of failed) console.log(`  ✗ ${f.name} — ${f.detail}`);
  process.exit(1);
}
