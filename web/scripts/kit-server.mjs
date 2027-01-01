// Локальный сервер живого UI-кита («Планир»).
// Запуск: `npm run kit` (из web/). Отдаёт /kit (доску кита), /src (исходные
// стили/модули без пересборки) и мок /api/v1/* для всех 6 экранов.
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const WEB_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const PORT = Number(process.env.KIT_PORT || 5179);
const HOST = process.env.KIT_HOST || '127.0.0.1';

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

const today = new Date().toISOString().slice(0, 10);
const dayOffset = (days) => {
  const d = new Date();
  d.setHours(12, 0, 0, 0);
  d.setDate(d.getDate() + days);
  return d.toISOString().slice(0, 10);
};

const MOCK_PRIORITIES = [
  { position: 0, name: 'срочно', negativeName: 'не срочно', isActive: true },
  { position: 1, name: 'важно', negativeName: 'не важно', isActive: true },
];

const MOCK_TASKS = [
  {
    id: 't-1',
    title: 'Подготовить презентацию',
    description: 'Собрать слайды по архитектуре и метрикам релиза',
    status: 'active',
    priority: 0,
    dueAt: `${today}T18:00:00`,
    dueHasTime: true,
    startAt: `${today}T09:00:00`,
    startHasTime: true,
    tags: ['работа', 'релиз'],
    recurrenceRule: 'weekly:MO,WE,FR',
    recurrenceMode: 'on_due',
    subtaskCounts: { done: 1, total: 3 },
    priorities: [{ position: 0, isSet: true }, { position: 1, isSet: true }],
  },
  {
    id: 't-2',
    title: 'Проверить уведомления календаря',
    description: '',
    status: 'active',
    priority: 1,
    dueAt: `${today}T00:00:00`,
    dueHasTime: false,
    tags: ['дом'],
    recurrenceRule: 'daily',
    recurrenceMode: 'on_complete',
    subtaskCounts: { done: 0, total: 2 },
    priorities: [{ position: 0, isSet: false }, { position: 1, isSet: true }],
  },
  {
    id: 't-3',
    title: 'Обновить сертификат прокси',
    description: '',
    status: 'active',
    priority: 2,
    dueAt: null,
    tags: ['ops'],
    priorities: [{ position: 0, isSet: true }, { position: 1, isSet: false }],
  },
  {
    id: 't-5',
    title: 'Просроченная: продлить доступ',
    description: '',
    status: 'active',
    priority: 0,
    dueAt: `${dayOffset(-1)}T10:00:00`,
    dueHasTime: true,
    startAt: `${dayOffset(-1)}T09:00:00`,
    startHasTime: true,
    tags: ['ops'],
    recurrenceRule: 'weekly:MO,WE,FR',
    recurrenceMode: 'on_due',
    subtaskCounts: { done: 1, total: 3 },
    priorities: [{ position: 0, isSet: true }, { position: 1, isSet: true }],
  },
  {
    id: 't-6',
    title: 'Завтра: созвон с командой',
    description: '',
    status: 'active',
    priority: 1,
    dueAt: `${dayOffset(1)}T11:00:00`,
    dueHasTime: true,
    tags: ['работа'],
    priorities: [{ position: 0, isSet: false }, { position: 1, isSet: true }],
  },
  {
    id: 't-7',
    title: 'На неделе: подготовить релиз',
    description: '',
    status: 'active',
    priority: 1,
    dueAt: `${dayOffset(4)}T00:00:00`,
    dueHasTime: false,
    tags: ['релиз'],
    priorities: [{ position: 0, isSet: false }, { position: 1, isSet: true }],
  },
  {
    id: 't-8',
    title: 'Позже: обновить заметки',
    description: '',
    status: 'active',
    priority: 3,
    dueAt: `${dayOffset(12)}T00:00:00`,
    dueHasTime: false,
    tags: ['дом'],
    priorities: [{ position: 0, isSet: false }, { position: 1, isSet: false }],
  },
  {
    id: 't-4',
    title: 'Закрыть тикет поддержки',
    description: '',
    status: 'done',
    priority: 3,
    dueAt: null,
    tags: ['ops'],
    priorities: [{ position: 0, isSet: false }, { position: 1, isSet: false }],
  },
];

const MOCK_PROFILE = {
  id: 'u1',
  tgUserId: 100000001,
  firstName: 'Owner',
  consentAt: '2026-12-01T10:00:00Z',
  crossBorderConsentAt: '2026-12-01T10:00:00Z',
  reminderOffsetMin: 30,
  notifyEnabled: true,
  tzOffsetMinutes: 180,
};

function json(res, status, body) {
  const text = JSON.stringify(body);
  res.writeHead(status, {
    'Content-Type': 'application/json; charset=utf-8',
    'Content-Length': Buffer.byteLength(text),
  });
  res.end(text);
}

function handleApi(req, res) {
  const url = new URL(req.url, 'http://127.0.0.1');
  const p = url.pathname;
  if (req.method === 'POST' && p === '/api/v1/auth/whoami') return json(res, 200, MOCK_PROFILE);
  if (req.method === 'GET' && p === '/api/v1/me') return json(res, 200, MOCK_PROFILE);
  if (req.method === 'PATCH' && p === '/api/v1/me') return json(res, 200, MOCK_PROFILE);
  if (req.method === 'GET' && p === '/api/v1/tasks') {
    return json(res, 200, { tasks: MOCK_TASKS, hasMore: false, cursor: null });
  }
  if (req.method === 'POST' && p === '/api/v1/tasks') {
    let body = '';
    req.on('data', (chunk) => { body += chunk; });
    req.on('end', () => {
      let payload = {};
      try { payload = JSON.parse(body); } catch { payload = {}; }
      const created = {
        id: `t-kit-${MOCK_TASKS.length + 1}`,
        title: payload.title ?? 'Новая задача',
        description: payload.description ?? '',
        status: 'active',
        priority: payload.priority ?? 1,
        dueAt: payload.dueAt ?? null,
        dueHasTime: payload.dueHasTime ?? false,
        tags: payload.tags ?? [],
        updatedAt: new Date().toISOString(),
      };
      MOCK_TASKS.unshift(created);
      json(res, 201, created);
    });
    return;
  }
  if (req.method === 'GET' && p === '/api/v1/tasks/counts') {
    return json(res, 200, { all: 7, done: 1, p0: 2, p1: 3, p2: 1, p3: 1 });
  }
  if (req.method === 'GET' && p === '/api/v1/priorities') {
    return json(res, 200, { priorities: MOCK_PRIORITIES });
  }
  if (req.method === 'GET' && p === '/api/v1/categories') {
    return json(res, 200, [
      { id: 'c1', name: 'работа' },
      { id: 'c2', name: 'релиз' },
      { id: 'c3', name: 'дом' },
      { id: 'c4', name: 'личное' },
      { id: 'c5', name: 'здоровье' },
      { id: 'c6', name: 'финансы' },
      { id: 'c7', name: 'покупки' },
      { id: 'c8', name: 'учёба' },
      { id: 'c9', name: 'ops' },
    ]);
  }
  if (req.method === 'GET' && p === '/api/v1/me/feedback') {
    return json(res, 200, { data: { items: [], total: 0 } });
  }
  if (req.method === 'GET' && p === '/api/v1/calendars') {
    return json(res, 200, {
      calendars: [
        { id: 'cal-1', provider: 'caldav', folder: 'Личный', accessMode: 'read_write', active: true, lastSyncAt: new Date().toISOString() },
        { id: 'cal-2', provider: 'caldav', folder: 'Задачи', accessMode: 'write', active: true, lastSyncAt: null },
      ],
    });
  }
  if (req.method === 'GET' && p === '/api/v1/calendars/busy') {
    const busy = [
      { id: 'b-1', connectionId: 'cal-1', startsAt: `${today}T10:00:00`, endsAt: `${today}T11:30:00`, isAllDay: false, summary: 'Созвон с командой' },
      { id: 'b-2', connectionId: 'cal-1', startsAt: `${dayOffset(1)}T14:00:00`, endsAt: `${dayOffset(1)}T15:00:00`, isAllDay: false, summary: 'Ревью релиза' },
    ];
    return json(res, 200, busy);
  }
  if (req.method === 'GET' && /^\/api\/v1\/tasks\/[^/]+\/subtasks$/.test(p)) {
    return json(res, 200, {
      subtasks: [
        { id: 's-1', title: 'Собрать метрики', isDone: true, position: 0 },
        { id: 's-2', title: 'Написать текст слайдов', isDone: false, position: 1 },
        { id: 's-3', title: 'Проверить с дизайном', isDone: false, position: 2 },
      ],
    });
  }
  if (req.method === 'GET' && p === '/api/v1/auth/pwa/devices') return json(res, 200, { devices: [] });
  return json(res, 404, { error: { code: 'not_found', message: p } });
}

export async function startKitServer({ port = PORT, host = '127.0.0.1' } = {}) {
  // Vite — devDependency: без `npm ci`/`npm install` в web/ пакета нет, и
  // статический import упал бы стектрейсом ERR_MODULE_NOT_FOUND. Грузим
  // динамически и говорим, что делать.
  let createViteServer;
  try {
    ({ createServer: createViteServer } = await import('vite'));
  } catch {
    throw new Error(
      'Не установлены зависимости web/ (нет пакета vite). Выполните `npm ci` (или `npm install`) в каталоге web/ и повторите `npm run kit`.',
    );
  }
  const vite = await createViteServer({
    root: WEB_DIR,
    server: { middlewareMode: true, hmr: false },
    appType: 'custom',
  });

  const server = createServer(async (req, res) => {
    const url = new URL(req.url, `http://${host}`);
    const p = decodeURIComponent(url.pathname);

    if (p.startsWith('/api/v1/')) return handleApi(req, res);
    if (p === '/favicon.ico') { res.writeHead(204); res.end(); return; }

    if (p === '/kit' || p === '/kit/') {
      const rawHtml = await readFile(path.join(WEB_DIR, 'kit/index.html'), 'utf8');
      const html = await vite.transformIndexHtml('/kit/index.html', rawHtml);
      res.writeHead(200, { 'Content-Type': MIME['.html'] });
      res.end(html);
      return;
    }

    if (p === '/' || p === '/index.html') {
      let rawHtml = await readFile(path.join(WEB_DIR, 'index.html'), 'utf8');
      if (url.searchParams.has('kitScreen')) {
        rawHtml = rawHtml.replace('</body>', '<script src="/kit/screen-boot.js"></script></body>');
      }
      const html = await vite.transformIndexHtml('/', rawHtml);
      res.writeHead(200, { 'Content-Type': MIME['.html'] });
      res.end(html);
      return;
    }

    vite.middlewares(req, res, () => {
      res.writeHead(404);
      res.end('not found');
    });
  });

  server.on('close', () => {
    vite.close().catch(() => {});
  });

  return new Promise((resolve) => {
    server.listen(port, host, () => resolve(server));
  });
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));
if (isMain) {
  try {
    const server = await startKitServer({ host: HOST });
    const { port } = server.address();
    console.log(`Живой UI-кит «Планир»: http://127.0.0.1:${port}/kit`);
  } catch (error) {
    console.error(error?.message ?? String(error));
    process.exit(1);
  }
}
