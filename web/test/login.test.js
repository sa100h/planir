//! Испитания экрана входа (web/src/screens/login/index.js).
//!
//! Запускаются раннером Node без DOM: контроллер не трогает DOM и `window`,
//! только `navigator` (по умолчанию — `undefined`) и `setTimeout`/`clearTimeout`.
//! Таймеры подменяются синхронным массивом, часы — мутируемым счётчиком.
//!
//! Что проверяется — то, что разрушает экран при поломке:
//! 1. Формат кода «482 913».
//! 2. Классификация статусов (pending/approved/rejected/expired/consumed).
//! 3. Тайтл `deriveDeviceName` для iOS/Android/неизвестного UA.
//! 4. Контроллер: старт → pending (с кодом и deep-link), опрос → approved
//!    (токен сохранён, `onApproved` вызван), отклонение/истечение → терминальные
//!    состояния без дальнейшего опроса; истечение по таймеру; ошибка эфира →
//!    повторный опрос; `restart` — новый запрос; `destroy` — чистка таймера.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  classifyStatus,
  createLoginController,
  deriveDeviceName,
  formatCode,
} from '../src/screens/login/index.js';

function makeClock(start = 1_000_000) {
  const state = { t: start };
  return {
    now: () => state.t,
    advance: (ms) => { state.t += ms; },
  };
}

function makeFakeTimers() {
  let nextId = 1;
  const timers = new Map();
  return {
    setTimeoutImpl: (fn, ms) => {
      const id = nextId++;
      timers.set(id, { fn, ms });
      return id;
    },
    clearTimeoutImpl: (id) => { timers.delete(id); },
    fire: (id) => {
      const entry = timers.get(id);
      if (entry) {
        timers.delete(id);
        entry.fn();
      }
    },
    get pending() { return timers.size; },
    get entries() { return [...timers.entries()]; },
  };
}

function makeClient({ startData = {}, statusList = [], startError = null, statusError = null } = {}) {
  const calls = { start: [], status: [] };
  return {
    calls,
    startPwaLogin: async (name) => {
      calls.start.push(name);
      if (startError) throw startError;
      return startData;
    },
    getPwaStatus: async (id) => {
      calls.status.push(id);
      if (statusError) throw statusError;
      return statusList[calls.status.length - 1] ?? { status: 'pending' };
    },
  };
}

const drain = () => new Promise((resolve) => setTimeout(resolve, 5));

test('formatCode разбивает 6 цифр на две группы', () => {
  assert.equal(formatCode('482913'), '482 913');
  assert.equal(formatCode('123456'), '123 456');
});

test('formatCode отдаёт короткие и отсутствующие значения', () => {
  assert.equal(formatCode('12'), '12');
  assert.equal(formatCode(''), '');
  assert.equal(formatCode(null), '');
  assert.equal(formatCode(undefined), '');
});

test('classifyStatus строит состояние и текст для каждого статуса', () => {
  assert.equal(classifyStatus('pending').kind, 'pending');
  assert.equal(classifyStatus('approved').kind, 'approved');
  assert.equal(classifyStatus('rejected').kind, 'rejected');
  assert.equal(classifyStatus('expired').kind, 'expired');
  assert.equal(classifyStatus('consumed').kind, 'stale');
  assert.equal(classifyStatus('nonsense').kind, 'error');
  for (const [status, { kind, message }] of [
    ['pending', classifyStatus('pending')],
    ['approved', classifyStatus('approved')],
    ['rejected', classifyStatus('rejected')],
    ['expired', classifyStatus('expired')],
    ['consumed', classifyStatus('consumed')],
    ['junk', classifyStatus('junk')],
  ]) {
    assert.ok(message.length > 0, `${status} должен иметь текст состояния`);
  }
});

test('deriveDeviceName определяет iOS и Android по user-agent', () => {
  const ios = deriveDeviceName({ userAgent: 'Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) Version/17.0 Mobile/15E148 Safari/604.1' });
  assert.match(ios, /iOS/);
  assert.match(ios, /Safari/);
  const android = deriveDeviceName({ userAgent: 'Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 Chrome/120.0.0.0 Mobile Safari/537.36' });
  assert.match(android, /Android/);
  assert.match(android, /Chrome/);
});

test('deriveDeviceName отдаёт безопасное название для неизвестного клиента', () => {
  assert.equal(deriveDeviceName({ userAgent: 'Curio bot' }), 'Устройство');
  assert.equal(deriveDeviceName(null), 'Устройство');
  assert.equal(deriveDeviceName({}), 'Устройство');
});

test('контроллер: старт → pending с кодом, deep-link и poll_interval', async () => {
  const client = makeClient({
    startData: {
      code: '482913',
      deep_link: 'tg://bot?start=a',
      request_id: 'rid-1',
      poll_interval: 2,
      expires_in: 600,
    },
  });
  const clock = makeClock();
  const timers = makeFakeTimers();
  const persist = [];
  const approved = [];
  const controller = createLoginController({
    client,
    now: clock.now,
    setTimeoutImpl: timers.setTimeoutImpl,
    clearTimeoutImpl: timers.clearTimeoutImpl,
    persistToken: (token) => { persist.push(token); },
    onApproved: (payload) => { approved.push(payload); },
  });
  const snap = await controller.start({ deviceName: 'iOS · Safari' });
  assert.equal(snap.phase, 'pending');
  assert.equal(snap.code, '482913');
  assert.equal(snap.deepLink, 'tg://bot?start=a');
  assert.equal(snap.requestId, 'rid-1');
  assert.equal(snap.pollMs, 2000);
  assert.equal(client.calls.start[0], 'iOS · Safari');
  assert.equal(timers.pending, 1);
  controller.destroy();
});

test('контроллер: approved — токен сохранён, onApproved вызван, опрос остановлен', async () => {
  const client = makeClient({
    startData: {
      code: '482913',
      deep_link: 'tg://bot',
      request_id: 'rid-1',
      poll_interval: 2,
      expires_in: 600,
    },
    statusList: [{ status: 'approved', token: 'tok-sc-123' }],
  });
  const clock = makeClock();
  const timers = makeFakeTimers();
  const persist = [];
  const approved = [];
  const controller = createLoginController({
    client,
    now: clock.now,
    setTimeoutImpl: timers.setTimeoutImpl,
    clearTimeoutImpl: timers.clearTimeoutImpl,
    persistToken: (token) => { persist.push(token); },
    onApproved: (payload) => { approved.push(payload); },
  });
  await controller.start();
  const timerId = timers.entries[0][0];
  timers.fire(timerId);
  await drain();
  assert.deepEqual(persist, ['tok-sc-123']);
  assert.equal(approved.length, 1);
  assert.equal(approved[0].token, 'tok-sc-123');
  assert.equal(controller.state.phase, 'approved');
  assert.equal(timers.pending, 0);
  controller.destroy();
});

test('контроллер: rejected — терминальное состояние, без опроса', async () => {
  const client = makeClient({
    startData: { code: '482913', deep_link: 'tg://bot', request_id: 'rid-1', poll_interval: 2, expires_in: 600 },
    statusList: [{ status: 'rejected' }],
  });
  const clock = makeClock();
  const timers = makeFakeTimers();
  const controller = createLoginController({
    client,
    now: clock.now,
    setTimeoutImpl: timers.setTimeoutImpl,
    clearTimeoutImpl: timers.clearTimeoutImpl,
  });
  await controller.start();
  timers.fire(timers.entries[0][0]);
  await drain();
  assert.equal(controller.state.phase, 'rejected');
  assert.match(controller.state.message, /отменён/);
  assert.equal(timers.pending, 0);
  controller.destroy();
});

test('контроллер: expired — терминальное состояние, без опроса', async () => {
  const client = makeClient({
    startData: { code: '482913', deep_link: 'tg://bot', request_id: 'rid-1', poll_interval: 2, expires_in: 600 },
    statusList: [{ status: 'expired' }],
  });
  const clock = makeClock();
  const timers = makeFakeTimers();
  const controller = createLoginController({
    client,
    now: clock.now,
    setTimeoutImpl: timers.setTimeoutImpl,
    clearTimeoutImpl: timers.clearTimeoutImpl,
  });
  await controller.start();
  timers.fire(timers.entries[0][0]);
  await drain();
  assert.equal(controller.state.phase, 'expired');
  assert.equal(timers.pending, 0);
  controller.destroy();
});

test('контроллер: истечение по таймеру при pending-статусе', async () => {
  const client = makeClient({
    startData: { code: '482913', deep_link: 'tg://bot', request_id: 'rid-1', poll_interval: 1, expires_in: 2 },
    statusList: [{ status: 'pending' }],
  });
  const clock = makeClock();
  const timers = makeFakeTimers();
  const controller = createLoginController({
    client,
    now: clock.now,
    setTimeoutImpl: timers.setTimeoutImpl,
    clearTimeoutImpl: timers.clearTimeoutImpl,
  });
  await controller.start();
  // Тик 1: pending → планируется повторный тик.
  timers.fire(timers.entries[0][0]);
  await drain();
  assert.equal(controller.state.phase, 'pending');
  assert.equal(timers.pending, 1);
  // Полный срок прошёл, а ответ всё ещё pending — истечение.
  clock.advance(2500);
  timers.fire(timers.entries[0][0]);
  await drain();
  assert.equal(controller.state.phase, 'expired');
  assert.equal(timers.pending, 0);
  controller.destroy();
});

test('контроллер: ошибка опроса не роняет экран, планирует повтор', async () => {
  const client = makeClient({
    startData: { code: '482913', deep_link: 'tg://bot', request_id: 'rid-1', poll_interval: 2, expires_in: 600 },
    statusError: new Error('network down'),
  });
  const clock = makeClock();
  const timers = makeFakeTimers();
  const controller = createLoginController({
    client,
    now: clock.now,
    setTimeoutImpl: timers.setTimeoutImpl,
    clearTimeoutImpl: timers.clearTimeoutImpl,
  });
  await controller.start();
  timers.fire(timers.entries[0][0]);
  await drain();
  assert.equal(controller.state.phase, 'pending');
  assert.match(controller.state.message, /Нет ответа/);
  assert.equal(timers.pending, 1);
  controller.destroy();
});

test('контроллер: start-ошибка → error, без таймера', async () => {
  // userMessage (user-facing) wins over raw error.message.
  const client = makeClient({
    startError: Object.assign(new Error('boom'), { userMessage: 'Сетевая ошибка канала' }),
  });
  const clock = makeClock();
  const timers = makeFakeTimers();
  const controller = createLoginController({
    client,
    now: clock.now,
    setTimeoutImpl: timers.setTimeoutImpl,
    clearTimeoutImpl: timers.clearTimeoutImpl,
  });
  const snap = await controller.start();
  assert.equal(snap.phase, 'error');
  assert.match(snap.message, /Сетевая ошибка канала/);
  assert.equal(timers.pending, 0);
  controller.destroy();

  // Без userMessage — честный fallback, а не голое сообщение ошибки.
  const plainClient = makeClient({ startError: new Error('boom') });
  const plainTimer = makeFakeTimers();
  const plainClock = makeClock();
  const plain = createLoginController({
    client: plainClient,
    now: plainClock.now,
    setTimeoutImpl: plainTimer.setTimeoutImpl,
    clearTimeoutImpl: plainTimer.clearTimeoutImpl,
  });
  const snap2 = await plain.start();
  assert.equal(snap2.phase, 'error');
  assert.equal(snap2.message, 'Не удалось начать вход.');
  plain.destroy();
});

test('контроллер: restart — новый запрос, notice сохраняется', async () => {
  const client = makeClient({
    startData: { code: '482913', deep_link: 'tg://bot', request_id: 'rid-1', poll_interval: 2, expires_in: 600 },
  });
  const clock = makeClock();
  const timers = makeFakeTimers();
  const controller = createLoginController({
    client,
    now: clock.now,
    setTimeoutImpl: timers.setTimeoutImpl,
    clearTimeoutImpl: timers.clearTimeoutImpl,
  });
  await controller.start({ notice: 'Сессия завершена' });
  assert.equal(controller.state.notice, 'Сессия завершена');
  await controller.restart();
  assert.equal(client.calls.start.length, 2);
  assert.equal(controller.state.notice, 'Сессия завершена');
  assert.equal(controller.state.phase, 'pending');
  controller.destroy();
});

test('контроллер: destroy отменяет таймер и не реагирует на tick', async () => {
  const client = makeClient({
    startData: { code: '482913', deep_link: 'tg://bot', request_id: 'rid-1', poll_interval: 2, expires_in: 600 },
    statusList: [{ status: 'approved', token: 'tok-x' }],
  });
  const clock = makeClock();
  const timers = makeFakeTimers();
  const controller = createLoginController({
    client,
    now: clock.now,
    setTimeoutImpl: timers.setTimeoutImpl,
    clearTimeoutImpl: timers.clearTimeoutImpl,
  });
  await controller.start();
  controller.destroy();
  assert.equal(timers.pending, 0);
  // tick после destroy — no-op, state не меняется.
  const timerId = timers.entries[0]?.[0];
  if (timerId) timers.fire(timerId);
  await drain();
  assert.equal(controller.state.phase, 'pending');
});

// ── 0.6.1-4: возобновление заявки на вход (iOS) ─────────────────────────────

function makeStorage() {
  let data = {};
  return {
    getItem: (k) => (k in data ? data[k] : null),
    setItem: (k, v) => { data[k] = String(v); },
    removeItem: (k) => { delete data[k]; },
    _dump: () => ({ ...data }),
  };
}

const PENDING_KEY = 'planir.pwa_pending';

function savePending(storage, record) {
  storage.setItem(PENDING_KEY, JSON.stringify({
    request_id: record.requestId,
    code: record.code,
    bot_username: record.botUsername ?? null,
    deep_link: record.deepLink ?? null,
    expires_at: record.expiresAt ?? null,
    poll_interval: record.pollInterval ?? null,
  }));
}

test('resume: сохранённая заявка продолжит опрос, start НЕ вызывается', async () => {
  const client = makeClient({ startData: { code: '482913', request_id: 'rid-new' } });
  const storage = makeStorage();
  const clock = makeClock();
  const timers = makeFakeTimers();
  savePending(storage, {
    requestId: 'rid-saved',
    code: '482913',
    botUsername: 'plannir_bot',
    deepLink: 'https://t.me/plannir_bot?start=pwa_rid-saved',
    expiresAt: Date.now() + 600_000,
    pollInterval: 2,
  });
  const controller = createLoginController({
    client,
    now: clock.now,
    setTimeoutImpl: timers.setTimeoutImpl,
    clearTimeoutImpl: timers.clearTimeoutImpl,
    storage,
    isStandalone: true,
  });
  await controller.start();
  await drain();
  assert.equal(client.calls.start.length, 0, 'start не должен вызываться при resume');
  assert.equal(controller.state.phase, 'pending');
  assert.equal(controller.state.requestId, 'rid-saved');
  assert.equal(controller.state.code, '482913');
  // standalone: tg://resolve, не https
  assert.ok(controller.state.deepLink.startsWith('tg://resolve'), `ожидался tg:// link, пришло: ${controller.state.deepLink}`);
  const tg = new URL(controller.state.deepLink);
  assert.equal(tg.searchParams.get('domain'), 'plannir_bot');
  assert.equal(tg.searchParams.get('start'), 'pwa_rid-saved');
});

test('resume: approved подхватывается после «перезагрузки» — вход без нового start', async () => {
  const client = makeClient({
    startData: { code: '482913', request_id: 'rid-new' },
    statusList: [{ status: 'approved', token: 'tok-resumed' }],
  });
  const storage = makeStorage();
  const clock = makeClock();
  const timers = makeFakeTimers();
  savePending(storage, {
    requestId: 'rid-saved',
    code: '482913',
    botUsername: 'plannir_bot',
    deepLink: 'https://t.me/plannir_bot?start=pwa_rid-saved',
    expiresAt: Date.now() + 600_000,
    pollInterval: 2,
  });
  const persisted = [];
  let onApprovedCalls = 0;
  // «перезагрузка»: новый контроллер с тем же хранилищем
  const controller = createLoginController({
    client,
    now: clock.now,
    setTimeoutImpl: timers.setTimeoutImpl,
    clearTimeoutImpl: timers.clearTimeoutImpl,
    storage,
    isStandalone: true,
    persistToken: (t) => { persisted.push(t); },
    onApproved: () => { onApprovedCalls++; },
  });
  await controller.start();
  assert.equal(client.calls.start.length, 0, 'resume не вызывает start');
  await drain();
  timers.fire(timers.entries[0][0]);
  await drain();
  assert.equal(persisted[0], 'tok-resumed', 'токен подхватил resume');
  assert.equal(controller.state.phase, 'approved');
  assert.equal(onApprovedCalls, 1);
  assert.equal(storage.getItem(PENDING_KEY), null, 'заявка очищена после входа');
  controller.destroy();
});

test('resume: истёкшая заявка — очищается, start вызывается заново', async () => {
  const client = makeClient({
    startData: { code: '000000', request_id: 'rid-fresh' },
  });
  const storage = makeStorage();
  const clock = makeClock();
  const timers = makeFakeTimers();
  savePending(storage, {
    requestId: 'rid-stale',
    code: '111111',
    botUsername: 'plannir_bot',
    expiresAt: Date.now() - 1, // истекла ещё до старта
    pollInterval: 2,
  });
  const controller = createLoginController({
    client,
    now: clock.now,
    setTimeoutImpl: timers.setTimeoutImpl,
    clearTimeoutImpl: timers.clearTimeoutImpl,
    storage,
  });
  await controller.start();
  await drain();
  assert.equal(client.calls.start.length, 1, 'истёкшая заявка → новый start');
  const saved = JSON.parse(storage.getItem(PENDING_KEY));
  assert.equal(saved.request_id, 'rid-fresh', 'сохранена новая заявка');
  assert.equal(saved.code, '000000');
  controller.destroy();
});

test('resume: терминальный статус — очистить и начать новую заявку', async () => {
  // rejected — резюме должно уйти в новый start
  const client = makeClient({
    startData: { code: '222222', request_id: 'rid-fresh' },
    statusList: [{ status: 'rejected' }],
  });
  const storage = makeStorage();
  const clock = makeClock();
  const timers = makeFakeTimers();
  savePending(storage, {
    requestId: 'rid-saved',
    code: '482913',
    botUsername: 'plannir_bot',
    expiresAt: Date.now() + 600_000,
    pollInterval: 2,
  });
  const controller = createLoginController({
    client,
    now: clock.now,
    setTimeoutImpl: timers.setTimeoutImpl,
    clearTimeoutImpl: timers.clearTimeoutImpl,
    storage,
  });
  await controller.start();
  assert.equal(client.calls.start.length, 0);
  timers.fire(timers.entries[0][0]);
  await drain();
  // вход через resume завершён — start вызван для новой заявки
  assert.equal(client.calls.start.length, 1, 'rejected → новый start');
  const saved = JSON.parse(storage.getItem(PENDING_KEY));
  assert.equal(saved.request_id, 'rid-fresh');
  controller.destroy();
});

test('resume: истечение по локальному таймеру — новый start', async () => {
  const client = makeClient({
    startData: { code: '222222', request_id: 'rid-fresh' },
  });
  const storage = makeStorage();
  // readPendingLogin смотрит на Date.now() — остальные часы тест может
  // считать на настоящей шкале времени.
  const timers = makeFakeTimers();
  savePending(storage, {
    requestId: 'rid-saved',
    code: '482913',
    botUsername: 'plannir_bot',
    expiresAt: Date.now() + 50, // истекает через 50 мс
    pollInterval: 2,
  });
  const controller = createLoginController({
    client,
    setTimeoutImpl: timers.setTimeoutImpl,
    clearTimeoutImpl: timers.clearTimeoutImpl,
    storage,
  });
  await controller.start();
  assert.equal(client.calls.start.length, 0);
  await new Promise((r) => setTimeout(r, 80)); // реальные 80 мс — заявка истекла
  timers.fire(timers.entries[0][0]);
  await drain();
  assert.equal(client.calls.start.length, 1, 'истёкшая (и resume=false) → новый start');
  controller.destroy();
});

test('fresh start: заявка сохраняется, токен после approved чистит её', async () => {
  const client = makeClient({
    startData: { code: '482913', request_id: 'rid-new', poll_interval: 2, expires_in: 600 },
    statusList: [{ status: 'approved', token: 'tok-fresh' }],
  });
  const storage = makeStorage();
  const clock = makeClock();
  const timers = makeFakeTimers();
  const persisted = [];
  const controller = createLoginController({
    client,
    now: clock.now,
    setTimeoutImpl: timers.setTimeoutImpl,
    clearTimeoutImpl: timers.clearTimeoutImpl,
    storage,
    isStandalone: true,
    persistToken: (t) => { persisted.push(t); },
  });
  await controller.start();
  await drain();
  const saved = JSON.parse(storage.getItem(PENDING_KEY));
  assert.equal(saved.request_id, 'rid-new');
  assert.equal(saved.code, '482913');
  assert.ok(saved.expires_at > clock.now());
  timers.fire(timers.entries[0][0]);
  await drain();
  assert.equal(persisted[0], 'tok-fresh');
  assert.equal(storage.getItem(PENDING_KEY), null);
  controller.destroy();
});

test('restart (forceFresh): очищает сохранённую заявку, start вызывается заново', async () => {
  const client = makeClient({
    startData: { code: '111111', request_id: 'rid-fresh' },
  });
  const storage = makeStorage();
  const clock = makeClock();
  const timers = makeFakeTimers();
  savePending(storage, {
    requestId: 'rid-saved',
    code: '482913',
    botUsername: 'plannir_bot',
    expiresAt: Date.now() + 600_000,
    pollInterval: 2,
  });
  const controller = createLoginController({
    client,
    now: clock.now,
    setTimeoutImpl: timers.setTimeoutImpl,
    clearTimeoutImpl: timers.clearTimeoutImpl,
    storage,
  });
  await controller.start(); // resume — start не вызывается
  assert.equal(client.calls.start.length, 0);
  await controller.restart();
  await drain();
  assert.equal(client.calls.start.length, 1, 'restart создаёт новую заявку');
  const saved = JSON.parse(storage.getItem(PENDING_KEY));
  assert.equal(saved.request_id, 'rid-fresh');
  controller.destroy();
});

test('buildDeepLink: standalone → tg://resolve; иначе https; нет username → null', async () => {
  const { buildDeepLink } = await import('../src/lib/pending-login.js');
  const tg = buildDeepLink({ requestId: 'rid-1', botUsername: 'plannir_bot', standalone: true });
  assert.ok(tg.startsWith('tg://resolve?'));
  assert.ok(tg.includes('domain=plannir_bot'));
  assert.ok(tg.includes('start=pwa_rid-1'));
  const https = buildDeepLink({ requestId: 'rid-1', botUsername: 'plannir_bot', standalone: false });
  assert.ok(https.startsWith('https://t.me/plannir_bot'));
  assert.equal(buildDeepLink({ requestId: 'rid-1' }), null);
});
