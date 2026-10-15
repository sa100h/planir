//! Испытание текста отказа формы подключения (web/src/screens/calendar/index.js).
//!
//! Проверяется чистая часть потока подключения — разбор отказа в текст, который
//! человек видит рядом с формой. Сам `connect()` и перерисовка экрана здесь не
//! испытываются: они идут через `components/dom.js`, а DOM в Node нет — та же
//! причина, что и в `dom.test.js` (`el`/`clear`/`mount` там тоже не покрыты).
//!
//! Зачем это испытание: отказ сервера без внятного тела (422/409/401 с пустым
//! ответом или сетевое падение) раньше оставлял форму молчащей — `state.connectError`
//! хранил сырое значение, ложно для пустого отказа, и текст не показывался.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import { connectMessage } from '../src/screens/calendar/index.js';

test('connectMessage берёт userMessage клиента, если он есть', () => {
  assert.equal(
    connectMessage({ userMessage: 'Такой календарь уже подключён.', message: 'HTTP 409' }),
    'Такой календарь уже подключён.',
  );
});

test('connectMessage откатывается на message ошибки', () => {
  assert.equal(connectMessage(new Error('Сервер недоступен')), 'Сервер недоступен');
  assert.equal(connectMessage({ message: 'Неверный логин или пароль' }), 'Неверный логин или пароль');
});

test('connectMessage не оставляет форму молчащей без объекта ошибки', () => {
  // Отказ без тела, пустая строка, ноль, false, пустой объект — текст всё равно есть.
  for (const raw of [undefined, null, '', 0, false, {}, { message: '' }]) {
    const text = connectMessage(raw);
    assert.equal(typeof text, 'string', `не строка для ${JSON.stringify(raw)}`);
    assert.ok(text.length > 0, `пустой текст отказа для ${JSON.stringify(raw)}`);
  }
});
