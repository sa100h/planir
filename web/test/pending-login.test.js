//! Юнит-тесты утилиты web/src/lib/pending-login.js (ТЗ §3.3.1, P-06).
//!
//! Покрываем:
//! - safeStorage при падающих/отсутствующих методах (private mode Safari);
//! - цикл save → read → clear;
//! - просроченный expires_at → null + очистка записи;
//! - битый JSON в storage → null, без исключений.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  PENDING_LOGIN_KEY,
  safeStorage,
  savePendingLogin,
  readPendingLogin,
  clearPendingLogin,
} from '../src/lib/pending-login.js';

function makeStorage() {
  let data = {};
  return {
    getItem: (k) => (k in data ? data[k] : null),
    setItem: (k, v) => { data[k] = String(v); },
    removeItem: (k) => { delete data[k]; },
    _dump: () => ({ ...data }),
  };
}

function makeThrowingStorage(methods = ['getItem', 'setItem', 'removeItem']) {
  return {
    getItem: () => { if (methods.includes('getItem')) throw new Error('private mode'); return null; },
    setItem: () => { if (methods.includes('setItem')) throw new Error('private mode'); },
    removeItem: () => { if (methods.includes('removeItem')) throw new Error('private mode'); },
  };
}

test('safeStorage: null/отсутствующий storage → null', () => {
  assert.equal(safeStorage(null), null);
  assert.equal(safeStorage(undefined), null);
  assert.equal(safeStorage({}), null); // нет методов
});

test('safeStorage: хранилище с тремя методами → возвращает его', () => {
  const s = makeStorage();
  assert.equal(safeStorage(s), s);
});

test('safeStorage: отсутствие отдельных методов → null', () => {
  assert.equal(safeStorage({ getItem: () => null, setItem: () => {} }), null);
  assert.equal(safeStorage({ getItem: () => null, removeItem: () => {} }), null);
  assert.equal(safeStorage({ setItem: () => {}, removeItem: () => {} }), null);
});

test('safeStorage: getItem/setItem/removeItem, бросающие ошибку — не роняют (private mode)', () => {
  const s = makeThrowingStorage(['getItem', 'setItem', 'removeItem']);
  // safeStorage проверяет только наличие методов — само хранилище возвращается.
  assert.equal(safeStorage(s), s);
  // read/save/clear через бросающее хранилище не должны падать.
  assert.equal(readPendingLogin(s), null);
  assert.equal(savePendingLogin(s, { requestId: 'rid', code: '482913' }), false);
  assert.doesNotThrow(() => clearPendingLogin(s));

  const s2 = makeThrowingStorage(['setItem']);
  assert.equal(savePendingLogin(s2, { requestId: 'rid', code: '482913' }), false);
  assert.equal(readPendingLogin(s2), null);
  assert.doesNotThrow(() => clearPendingLogin(s2));

  const s3 = makeThrowingStorage(['removeItem']);
  // снятие записи не роняет, даже если removeItem бросает
  const store = makeStorage();
  savePendingLogin(store, { requestId: 'rid', code: '482913', expiresAt: Date.now() + 1000 });
  // подставляем бросающий removeItem поверх записи
  const flaky = {
    getItem: store.getItem,
    setItem: store.setItem,
    removeItem: () => { throw new Error('private mode'); },
  };
  assert.doesNotThrow(() => clearPendingLogin(flaky));
  // истёкшая запись: removeItem бросает — read всё равно возвращает null
  const expired = makeStorage();
  savePendingLogin(expired, { requestId: 'rid', code: '482913', expiresAt: Date.now() - 1 });
  const flaky2 = {
    getItem: expired.getItem,
    setItem: expired.setItem,
    removeItem: () => { throw new Error('private mode'); },
  };
  assert.equal(readPendingLogin(flaky2), null);
});

test('save → read → clear: цикл работает, запись исчезает', () => {
  const s = makeStorage();
  const ok = savePendingLogin(s, {
    requestId: 'rid-1',
    code: '482913',
    botUsername: 'plannir_bot',
    deepLink: 'https://t.me/plannir_bot?start=pwa_rid-1',
    expiresAt: Date.now() + 60_000,
    pollInterval: 2,
  });
  assert.equal(ok, true);
  const rec = readPendingLogin(s);
  assert.equal(rec.requestId, 'rid-1');
  assert.equal(rec.code, '482913');
  assert.equal(rec.botUsername, 'plannir_bot');
  assert.equal(rec.deepLink, 'https://t.me/plannir_bot?start=pwa_rid-1');
  assert.ok(rec.expiresAt > Date.now());
  assert.equal(rec.pollInterval, 2);
  clearPendingLogin(s);
  assert.equal(readPendingLogin(s), null);
  assert.equal(s.getItem(PENDING_LOGIN_KEY), null);
});

test('read: отсутствие записи → null', () => {
  const s = makeStorage();
  assert.equal(readPendingLogin(s), null);
});

test('read: просроченный expires_at → null и очистка записи', () => {
  const s = makeStorage();
  savePendingLogin(s, {
    requestId: 'rid-stale',
    code: '111111',
    botUsername: 'plannir_bot',
    expiresAt: Date.now() - 1,
    pollInterval: 2,
  });
  assert.ok(s.getItem(PENDING_LOGIN_KEY));
  const rec = readPendingLogin(s);
  assert.equal(rec, null);
  assert.equal(s.getItem(PENDING_LOGIN_KEY), null, 'просроченная запись должна быть удалена');
});

test('read: битый JSON → null, без исключений', () => {
  const s = makeStorage();
  s.setItem(PENDING_LOGIN_KEY, '{not json');
  assert.equal(readPendingLogin(s), null);
});

test('read: запись без request_id/code → null', () => {
  const s = makeStorage();
  s.setItem(PENDING_LOGIN_KEY, JSON.stringify({ request_id: 'rid-1' })); // без code
  assert.equal(readPendingLogin(s), null);
  s.setItem(PENDING_LOGIN_KEY, JSON.stringify({ code: '482913' })); // без request_id
  assert.equal(readPendingLogin(s), null);
  s.setItem(PENDING_LOGIN_KEY, JSON.stringify({ request_id: '', code: '' })); // пустые
  assert.equal(readPendingLogin(s), null);
});

test('save: неполная запись → false, запись не создана', () => {
  const s = makeStorage();
  assert.equal(savePendingLogin(s, null), false);
  assert.equal(savePendingLogin(s, { requestId: 'rid' }), false); // без code
  assert.equal(savePendingLogin(s, { code: '482913' }), false); // без requestId
  assert.equal(s.getItem(PENDING_LOGIN_KEY), null);
});

test('save: отсутствие storage → false (Node-окружение)', () => {
  assert.equal(savePendingLogin(null, { requestId: 'rid', code: '482913' }), false);
});

test('read: record без expires_at — не считается просроченной', () => {
  const s = makeStorage();
  s.setItem(PENDING_LOGIN_KEY, JSON.stringify({ request_id: 'rid-1', code: '482913' }));
  const rec = readPendingLogin(s);
  assert.ok(rec);
  assert.equal(rec.expiresAt, null);
});
