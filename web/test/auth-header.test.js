// 0.6.0-2 · Unit-проверки выборки заголовка авторизации (ТЗ §4.3).

import test from 'node:test';
import assert from 'node:assert/strict';
import { pickAuthHeader, INIT_DATA_HEADER, DEVICE_TOKEN_HEADER } from '../src/api.js';

test('initData побеждает Bearer-токен', () => {
  const auth = pickAuthHeader({ initData: 'init-data-value', deviceToken: 'token-value' });
  assert.equal(auth.name, INIT_DATA_HEADER);
  assert.equal(auth.value, 'init-data-value');
});

test('без initData — Bearer-токен', () => {
  const auth = pickAuthHeader({ initData: null, deviceToken: 'token-value' });
  assert.equal(auth.name, DEVICE_TOKEN_HEADER);
  assert.equal(auth.value, 'Bearer token-value');
});

test('пустые/пробельные значения счищаются', () => {
  const auth = pickAuthHeader({ initData: '   ', deviceToken: '   ' });
  assert.equal(auth, null);
});

test('оба пути отсутствуют — null (сигнал «нужен вход»)', () => {
  assert.equal(pickAuthHeader({ initData: null, deviceToken: null }), null);
  assert.equal(pickAuthHeader({}), null);
});

test('initData передаётся как есть (без обрезки), token — trim', () => {
  const auth = pickAuthHeader({ initData: '  init-data  ', deviceToken: '  token  ' });
  assert.equal(auth.name, INIT_DATA_HEADER);
  assert.equal(auth.value, 'init-data');
});
