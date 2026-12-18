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
  const client = createApiClient({ fetchImpl, getInitData: () => 'test-init-data' });
  await client.getMe();
  assert.equal(calls.length, 1);
  assert.equal(calls[0].init.method, 'GET');
  assert.equal(calls[0].href, `${BASE}/me`);
});

test('updateMe — PUT /me, тело уходит JSON', async () => {
  const { calls, fetchImpl } = mockFetch(() => okResponse());
  const client = createApiClient({ fetchImpl, getInitData: () => 'test-init-data' });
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
  const client = createApiClient({ fetchImpl, getInitData: () => 'test-init-data' });
  await client.deleteMe();
  assert.equal(calls.length, 1);
  assert.equal(calls[0].init.method, 'DELETE');
  assert.equal(calls[0].href, `${BASE}/me`);
  assert.equal(calls[0].init.body, undefined);
});

test('listCalendars — GET /calendars', async () => {
  const { calls, fetchImpl } = mockFetch(() => okResponse());
  const client = createApiClient({ fetchImpl, getInitData: () => 'test-init-data' });
  await client.listCalendars();
  assert.equal(calls.length, 1);
  assert.equal(calls[0].init.method, 'GET');
  assert.equal(calls[0].href, `${BASE}/calendars`);
});

test('connectCalendar — POST /calendars с body caldav', async () => {
  const { calls, fetchImpl } = mockFetch(() => okResponse());
  const client = createApiClient({ fetchImpl, getInitData: () => 'test-init-data' });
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
  const client = createApiClient({ fetchImpl, getInitData: () => 'test-init-data' });
  await client.syncCalendar('cal_42');
  assert.equal(calls.length, 1);
  assert.equal(calls[0].init.method, 'POST');
  assert.equal(calls[0].href, `${BASE}/calendars/cal_42/sync`);
});

test('deleteCalendar — DELETE /calendars/{id}', async () => {
  const { calls, fetchImpl } = mockFetch(() => okResponse());
  const client = createApiClient({ fetchImpl, getInitData: () => 'test-init-data' });
  await client.deleteCalendar('cal_42');
  assert.equal(calls.length, 1);
  assert.equal(calls[0].init.method, 'DELETE');
  assert.equal(calls[0].href, `${BASE}/calendars/cal_42`);
  assert.equal(calls[0].init.body, undefined);
});

test('отказы 401/403/409/422 пробрасываются ApiError со своим status', async () => {
  for (const status of [401, 403, 409, 422]) {
    const { fetchImpl } = rejectFetch(status);
    const client = createApiClient({ fetchImpl, getInitData: () => 'test-init-data' });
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

// --- Сетевой сбой, 429, 403 с consent, не-JSON, 204, onUnauthorized, upload, PATCH, ApiError ---

test('сетевой сбой: fetch бросает → ApiError status 0 code network_error', async () => {
  const fetchImpl = async () => {
    throw new Error('ECONNRESET');
  };
  const client = createApiClient({ fetchImpl, getInitData: () => 'test-init-data' });
  await assert.rejects(
    () => client.getMe(),
    (err) => {
      assert.ok(err instanceof ApiError);
      assert.equal(err.status, 0);
      assert.equal(err.code, 'network_error');
      assert.equal(err.needsReauth, false);
      return true;
    },
  );
});

test('сетевой сбой: AbortError → код timeout, не network_error', async () => {
  const fetchImpl = async () => {
    const err = new Error('aborted');
    err.name = 'AbortError';
    throw err;
  };
  const client = createApiClient({ fetchImpl, getInitData: () => 'test-init-data' });
  await assert.rejects(
    () => client.getMe(),
    (err) => {
      assert.equal(err.code, 'timeout');
      return true;
    },
  );
});

test('429: Retry-After в заголовке → isRateLimited и retryAfter из числа', async () => {
  const fetchImpl = async () => ({
    ok: false,
    status: 429,
    statusText: '',
    headers: { get: (h) => (h === 'retry-after' ? '30' : null) },
    async text() {
      return '';
    },
    async json() {
      return { error: { code: 'rate_limited' } };
    },
  });
  const client = createApiClient({ fetchImpl, getInitData: () => 'test-init-data' });
  await assert.rejects(
    () => client.getMe(),
    (err) => {
      assert.ok(err instanceof ApiError);
      assert.equal(err.isRateLimited, true);
      assert.equal(err.retryAfter, 30);
      return true;
    },
  );
});

test('403: consentUrl пробрасывается в needsConsent', async () => {
  const fetchImpl = async () => ({
    ok: false,
    status: 403,
    statusText: '',
    headers: { get: () => null },
    async text() {
      return JSON.stringify({ error: { code: 'consent_required', message: 'Нужно согласие', consentUrl: '/privacy' } });
    },
    async json() {
      return { error: { code: 'consent_required', message: 'Нужно согласие', consentUrl: '/privacy' } };
    },
  });
  const client = createApiClient({ fetchImpl, getInitData: () => 'test-init-data' });
  await assert.rejects(
    () => client.getMe(),
    (err) => {
      assert.ok(err instanceof ApiError);
      assert.equal(err.needsConsent, true);
      assert.equal(err.consentUrl, '/privacy');
      return true;
    },
  );
});

test('успех с не-JSON телом → ApiError invalid_json', async () => {
  const fetchImpl = async () => ({
    ok: true,
    status: 200,
    statusText: 'OK',
    headers: { get: () => null },
    async text() {
      return 'not-json{{';
    },
    async json() {
      throw new Error('parse');
    },
  });
  const client = createApiClient({ fetchImpl, getInitData: () => 'test-init-data' });
  await assert.rejects(
    () => client.getMe(),
    (err) => {
      assert.equal(err.code, 'invalid_json');
      return true;
    },
  );
});

test('204: пустое тело → null', async () => {
  const fetchImpl = async () => ({
    ok: true,
    status: 204,
    statusText: 'No Content',
    headers: { get: () => null },
    async text() {
      return '';
    },
    async json() {
      return {};
    },
  });
  const client = createApiClient({ fetchImpl, getInitData: () => 'test-init-data' });
  assert.equal(await client.deleteMe(), null);
});

test('content-length: 0 → null', async () => {
  const fetchImpl = async () => ({
    ok: true,
    status: 200,
    statusText: 'OK',
    headers: { get: (h) => (h === 'content-length' ? '0' : null) },
    async text() {
      return '';
    },
    async json() {
      return {};
    },
  });
  const client = createApiClient({ fetchImpl, getInitData: () => 'test-init-data' });
  assert.equal(await client.getMe(), null);
});

test('401: onUnauthorized вызывается один раз, и запрос НЕ повторяется', async () => {
  // Находка 9 ревью t_af17e8b3: имя пробы обещало «запрос не повторяется»,
  // а считались только вызовы onUnauthorized — повтор fetch не проверялся.
  let calls = 0;
  let fetches = 0;
  const fetchImpl = async () => {
    fetches += 1;
    return {
      ok: false,
      status: 401,
      statusText: '',
      headers: { get: () => null },
      async text() {
        return '';
      },
      async json() {
        return { error: { code: 'unauthorized' } };
      },
    };
  };
  const onUnauthorized = () => {
    calls += 1;
  };
  const client = createApiClient({ fetchImpl, getInitData: () => 'test-init-data', onUnauthorized });
  await assert.rejects(() => client.getMe());
  assert.equal(calls, 1, 'onUnauthorized — ровно один раз');
  assert.equal(fetches, 1, 'повтора запроса нет: fetch вызван один раз');
});

test('upload: тело — FormData, без content-type вручную (boundary ставит браузер)', async () => {
  const { calls, fetchImpl } = mockFetch(() => okResponse());
  const client = createApiClient({ fetchImpl, getInitData: () => 'test-init-data' });
  const fakeForm = { __isForm: true };
  await client.upload('/voice', fakeForm);
  assert.equal(calls.length, 1);
  assert.equal(calls[0].init.method, 'POST');
  assert.equal(calls[0].init.body, fakeForm);
  assert.ok(!('content-type' in calls[0].init.headers), 'content-type не ставим руками');
});

test('patch: метод PATCH уходит как есть, тело — JSON', async () => {
  const { calls, fetchImpl } = mockFetch(() => okResponse());
  const client = createApiClient({ fetchImpl, getInitData: () => 'test-init-data' });
  await client.patch('/me', { notifyEnabled: false });
  assert.equal(calls[0].init.method, 'PATCH');
  assert.deepEqual(JSON.parse(calls[0].init.body), { notifyEnabled: false });
});

test('ApiError: геттеры по коду ответа и userMessage по фоллбеку', () => {
  const mk = (status) => new ApiError({ status, code: `http_${status}`, message: '' });
  assert.equal(mk(401).needsReauth, true);
  assert.equal(mk(403).needsConsent, true);
  assert.equal(mk(429).isRateLimited, true);
  assert.equal(mk(422).isValidation, true);
  assert.equal(mk(503).isServerFault, true);
  assert.equal(mk(200).isServerFault, false);
  // userMessage: при пустом сообщении — разбор по коду/состоянию.
  assert.equal(mk(401).userMessage, 'Сессия Mini App недействительна: откройте приложение заново.');
  assert.equal(mk(0).userMessage, 'Сервер недоступен: проверьте соединение.');
});

test('getMyFeedback и postFeedback разворачивают { data: ... } конверт сервера (0.5.1)', async () => {
  const jsonResp = (obj) => ({
    ok: true,
    status: 200,
    statusText: 'OK',
    headers: { get: () => 'application/json' },
    async text() {
      return JSON.stringify(obj);
    },
  });
  const { fetchImpl } = mockFetch((url, init) => {
    if (init.method === 'GET' && url.href.includes('/me/feedback')) {
      return jsonResp({ data: { items: [{ id: 'f1', title: 'Баг' }], total: 1 } });
    }
    return jsonResp({ data: { id: 'f2', status: 'new' } });
  });
  const client = createApiClient({ fetchImpl, getInitData: () => 'test-init-data' });
  const list = await client.getMyFeedback({ limit: 10, offset: 0 });
  assert.equal(list.total, 1);
  assert.equal(list.items[0].id, 'f1');

  globalThis.FormData = class {
    constructor() { this.fields = []; }
    append(k, v) { this.fields.push([k, v]); }
  };
  const created = await client.postFeedback({ kind: 'bug', screen: 'backlog', title: 'Тест', body: 'Описание достаточной длины' });
  assert.equal(created.id, 'f2');
});
