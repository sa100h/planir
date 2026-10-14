//! Испитания именованных методов клиента (web/src/api.js).
//!
//! Запускаются раннером Node без DOM: `api.js` на верхнем уровне ничего не
//! делает (`new URL` вызывается уже внутри `request`, когда `location` ещё не
//! нужен — в Node это `http://localhost`). `fetch` подменяется через seam
//! `fetchImpl`, поэтому интеграция с `globalThis` не трогается и тесты не
//! мешают друг другу при паралельном прогоне `node --test test/`.
//!
//! Правilo, которое делает проверку честной:
//! 1. `method` должен пройти **первым аргументом** в `request`. Если методов
//!    вызывают без него (как раньше, `request('/me', {query:{}})`), `method`
//!    уходит в `options` и `fetch` получает путь вместо метода — assert по
//!    `init.method` падает.
//! 2. Тело PUT/POST уходит **JSON-строкой** — парсим и сверяем содержимое, а не
//!    факт наличия поля.
//! 3. Отказы 401/403/409/422 пробрасываются `ApiError` со своим `status`.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import { createApiClient, ApiError } from '../src/api.js';

// Base URL по умолчанию `/api/v1`, а `globalThis.location` в Node не задан —
// buildUrl резолвит базовый хост в `http://localhost`.
const BASE = 'http://localhost/api/v1';

/** OK-ответ с пустым телом (request вернёт null). */
function okResponse() {
  return {
    ok: true,
    status: 200,
    statusText: 'OK',
    headers: { get: () => null },
    async text() {
      return '';
    },
    async json() {
      return {};
    },
  };
}

/** FAKE-fetch, который ловит вызовы и отвечает `resolver`. */
function mockFetch(resolver) {
  const calls = [];
  const fetchImpl = async (url, init) => {
    calls.push({ href: url.href, init });
    return resolver(url, init);
  };
  return { calls, fetchImpl };
}

/** FAKE-fetch, который отвечает отказом с данным `status`. */
function rejectFetch(status) {
  const calls = [];
  const fetchImpl = async (url, init) => {
    calls.push({ href: url.href, init });
    return {
      ok: status >= 200 && status < 300,
      status,
      statusText: '',
      headers: { get: () => null },
      async text() {
        return '';
      },
      async json() {
        return { error: { code: 'test_error', message: 'nope' } };
      },
    };
  };
  return { calls, fetchImpl };
}

test('getMe — GET /me', async () => {
  const { calls, fetchImpl } = mockFetch(() => okResponse());
  const client = createApiClient({ fetchImpl });
  await client.getMe();
  assert.equal(calls.length, 1);
  assert.equal(calls[0].init.method, 'GET');
  assert.equal(calls[0].href, `${BASE}/me`);
});

test('updateMe — PUT /me, тело уходит JSON', async () => {
  const { calls, fetchImpl } = mockFetch(() => okResponse());
  const client = createApiClient({ fetchImpl });
  await client.updateMe({ reminderOffsetMin: 30, notifyEnabled: true });
  assert.equal(calls.length, 1);
  assert.equal(calls[0].init.method, 'PUT');
  assert.equal(calls[0].href, `${BASE}/me`);
  assert.equal(calls[0].init.headers['content-type'], 'application/json');
  assert.deepEqual(JSON.parse(calls[0].init.body), {
    reminderOffsetMin: 30,
    notifyEnabled: true,
  });
});

test('deleteMe — DELETE /me', async () => {
  const { calls, fetchImpl } = mockFetch(() => okResponse());
  const client = createApiClient({ fetchImpl });
  await client.deleteMe();
  assert.equal(calls.length, 1);
  assert.equal(calls[0].init.method, 'DELETE');
  assert.equal(calls[0].href, `${BASE}/me`);
  assert.equal(calls[0].init.body, undefined);
});

test('listCalendars — GET /calendars', async () => {
  const { calls, fetchImpl } = mockFetch(() => okResponse());
  const client = createApiClient({ fetchImpl });
  await client.listCalendars();
  assert.equal(calls.length, 1);
  assert.equal(calls[0].init.method, 'GET');
  assert.equal(calls[0].href, `${BASE}/calendars`);
});

test('connectCalendar — POST /calendars с body caldav', async () => {
  const { calls, fetchImpl } = mockFetch(() => okResponse());
  const client = createApiClient({ fetchImpl });
  await client.connectCalendar({
    provider: 'caldav',
    baseUrl: 'https://ical.example.com/caldav',
    username: 'user',
    password: 'pass',
  });
  assert.equal(calls.length, 1);
  assert.equal(calls[0].init.method, 'POST');
  assert.equal(calls[0].href, `${BASE}/calendars`);
  assert.equal(calls[0].init.headers['content-type'], 'application/json');
  assert.deepEqual(JSON.parse(calls[0].init.body), {
    provider: 'caldav',
    baseUrl: 'https://ical.example.com/caldav',
    username: 'user',
    password: 'pass',
  });
});

test('syncCalendar — POST /calendars/{id}/sync', async () => {
  const { calls, fetchImpl } = mockFetch(() => okResponse());
  const client = createApiClient({ fetchImpl });
  await client.syncCalendar('cal_42');
  assert.equal(calls.length, 1);
  assert.equal(calls[0].init.method, 'POST');
  assert.equal(calls[0].href, `${BASE}/calendars/cal_42/sync`);
});

test('deleteCalendar — DELETE /calendars/{id}', async () => {
  const { calls, fetchImpl } = mockFetch(() => okResponse());
  const client = createApiClient({ fetchImpl });
  await client.deleteCalendar('cal_42');
  assert.equal(calls.length, 1);
  assert.equal(calls[0].init.method, 'DELETE');
  assert.equal(calls[0].href, `${BASE}/calendars/cal_42`);
  assert.equal(calls[0].init.body, undefined);
});

test('отказы 401/403/409/422 пробрасываются ApiError со своим status', async () => {
  for (const status of [401, 403, 409, 422]) {
    const { fetchImpl } = rejectFetch(status);
    const client = createApiClient({ fetchImpl });
    await assert.rejects(
      () => client.listCalendars(),
      (err) => {
        assert.ok(err instanceof ApiError);
        assert.equal(err.status, status);
        return true;
      },
    );
  }
});
