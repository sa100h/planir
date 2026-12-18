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
