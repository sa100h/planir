// 0.6.0-2 · Unit-проверки standalone-режима (ТЗ §4.3).

import test from 'node:test';
import assert from 'node:assert/strict';
import { initTelegram, getDeviceToken, DEVICE_TOKEN_KEY } from '../src/tma.js';

test('initTelegram без Telegram SDK: mode=standalone, не падает', async () => {
  // В Node нет window.Telegram — SDK init() не успевает залить параметры.
  // Глобальные заглушки не выставляем: проверяем настоящую деградацию.
  const state = await initTelegram();
  assert.equal(state.inTelegram, false);
  assert.equal(state.hasInitData, false);
  assert.equal(state.mode, 'standalone');
  assert.equal(typeof state.cleanup, 'function');
  assert.equal(typeof state.deviceToken, 'string'); // null до первого сохранения токена
});

test('getDeviceToken: без localStorage — null, не бросает', () => {
  // В Node globalThis.localStorage не определён — функция обязана вернуть null.
  assert.equal(DEVICE_TOKEN_KEY, 'planir.device_token');
  assert.equal(getDeviceToken(), null);
});

test('getDeviceToken: читает сохранённый токен, trim-нет', () => {
  // Подменяем localStorage только на время проверки.
  const store = new Map();
  const prevLocalStorage = globalThis.localStorage;
  globalThis.localStorage = {
    getItem: (key) => (store.has(key) ? store.get(key) : null),
    setItem: (key, value) => store.set(key, value),
    removeItem: (key) => store.delete(key),
  };
  try {
    store.set(DEVICE_TOKEN_KEY, 'device-token-123');
    assert.equal(getDeviceToken(), 'device-token-123');
    store.set(DEVICE_TOKEN_KEY, '');
    assert.equal(getDeviceToken(), null);
  } finally {
    globalThis.localStorage = prevLocalStorage;
  }
});

test('initTelegram: cleanup не бросает без Telegram', async () => {
  const state = await initTelegram();
  state.cleanup?.(); // не должно бросить
});
