//! Испитания API-клиента для PWA-контрактов (0.6.0-5, ТЗ §6):
//! 1. `startPwaLogin` — POST без Authorization (публичный роут),
//!    даже если устройство уже авторизовано.
//! 2. `getPwaStatus` — GET с query `request_id`, тоже без Authorization.
//! 3. `logoutPwa`/`listDevices`/`deleteDevice` — обычный API с Bearer-токеном.
//! 4. 401 на любом запросе → `onUnauthorized` вызывает один раз.
//! 5. `deleteDevice` — 204 → `null`.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import { createApiClient } from '../src/api.js';

function makeFetch(handler) {
  const calls = [];
  const fetchImpl = async (input, init = {}) => {
    const url = new URL(input, 'http://localhost');
    calls.push({
      method: init.method ?? 'GET',
      url: url.pathname + url.search,
      headers: Object.fromEntries(new Headers(init.headers)),
      body: init.body ?? null,
    });
    return handler({ method: init.method ?? 'GET', url, headers: init.headers });
  };
  return { calls, fetchImpl };
}

function json(status, body) {
  return {
    ok: status >= 200 && status < 300,
    status,
    headers: new Headers({ 'content-type': 'application/json' }),
    json: async () => body,
    text: async () => JSON.stringify(body),
  };
}

test('startPwaLogin: POST без Authorization, даже при сохранённом Bearer-токене', async () => {
  const { calls, fetchImpl } = makeFetch(() => json(201, {
    request_id: 'r1', code: '482913', deep_link: 'tg://bot', expires_in: 600, poll_interval: 2,
  }));
  const client = createApiClient({
    fetchImpl,
    getDeviceToken: () => 'tok-secret',
    getInitData: () => null,
  });
  const data = await client.startPwaLogin('iOS · Safari');
  assert.equal(data.code, '482913');
  assert.equal(calls[0].method, 'POST');
  assert.equal(calls[0].url, '/api/v1/auth/pwa/start');
  assert.equal(calls[0].headers.authorization, undefined);
  assert.equal(JSON.parse(calls[0].body).device_name, 'iOS · Safari');
});

test('startPwaLogin без device_name: тело не содержит device_name', async () => {
  const { calls, fetchImpl } = makeFetch(() => json(201, { request_id: 'r1', code: '482913', deep_link: 'x', expires_in: 600, poll_interval: 2 }));
  const client = createApiClient({ fetchImpl, getDeviceToken: () => 'tok-secret' });
  await client.startPwaLogin();
  assert.deepEqual(JSON.parse(calls[0].body), {});
});

test('getPwaStatus: GET с request_id, без Authorization', async () => {
  const { calls, fetchImpl } = makeFetch(() => json(200, { status: 'pending' }));
  const client = createApiClient({ fetchImpl, getDeviceToken: () => 'tok-secret' });
  const data = await client.getPwaStatus('rid-9');
  assert.equal(data.status, 'pending');
  assert.equal(calls[0].method, 'GET');
  assert.match(calls[0].url, /^\/api\/v1\/auth\/pwa\/status\?request_id=/);
  assert.equal(calls[0].headers.authorization, undefined);
});

test('logoutPwa: POST с Bearer-токеном', async () => {
  const { calls, fetchImpl } = makeFetch(() => json(204, null));
  const client = createApiClient({ fetchImpl, getDeviceToken: () => 'tok-secret' });
  const data = await client.logoutPwa();
  assert.equal(calls[0].method, 'POST');
  assert.equal(calls[0].url, '/api/v1/auth/pwa/logout');
  assert.equal(calls[0].headers.authorization, 'Bearer tok-secret');
  assert.equal(data, null);
});

test('listDevices: GET с Bearer-токеном', async () => {
  const { calls, fetchImpl } = makeFetch(() => json(200, {
    devices: [{ id: 'd1', device_name: 'iOS · Safari', created_at: '2026-12-18T00:00:00Z', last_seen_at: '2026-12-18T01:00:00Z', current: true }],
  }));
  const client = createApiClient({ fetchImpl, getDeviceToken: () => 'tok-secret' });
  const data = await client.listDevices();
  assert.equal(data.devices[0].current, true);
  assert.equal(calls[0].method, 'GET');
  assert.equal(calls[0].url, '/api/v1/auth/pwa/devices');
  assert.equal(calls[0].headers.authorization, 'Bearer tok-secret');
});

test('deleteDevice: DELETE по id с Bearer-токеном', async () => {
  const { calls, fetchImpl } = makeFetch(() => json(204, null));
  const client = createApiClient({ fetchImpl, getDeviceToken: () => 'tok-secret' });
  await client.deleteDevice('d1');
  assert.equal(calls[0].method, 'DELETE');
  assert.equal(calls[0].url, '/api/v1/auth/pwa/devices/d1');
  assert.equal(calls[0].headers.authorization, 'Bearer tok-secret');
});

test('401 на любом запросе → onUnauthorized вызывается один раз', async () => {
  const { fetchImpl } = makeFetch(() => json(401, { error: { code: 'expired_token', message: 'Сессия завершена' } }));
  const unauthorizedCalls = [];
  const client = createApiClient({
    fetchImpl,
    getDeviceToken: () => 'tok-secret',
    onUnauthorized: () => { unauthorizedCalls.push('x'); },
  });
  await assert.rejects(
    () => client.listDevices(),
    (error) => error.status === 401 && error.code === 'expired_token',
  );
  assert.equal(unauthorizedCalls.length, 1);
});

test('getPwaStatus не ломается на 404 (неизвестный request_id)', async () => {
  const { fetchImpl } = makeFetch(() => json(404, { error: { code: 'not_found', message: 'Заявка не найдена' } }));
  const client = createApiClient({ fetchImpl });
  await assert.rejects(
    () => client.getPwaStatus('rid-unknown'),
    (error) => error.status === 404 && error.code === 'not_found',
  );
});
