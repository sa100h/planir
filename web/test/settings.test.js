//! Проверка значения сдвига напоминания (web/src/screens/settings/index.js).
//!
//! Запускается встроенным раннером Node (`node --test`) без DOM: модуль экрана
//! импортирует `components/dom.js`, `components/states.js` и `components/confirm.js`,
//! но на верхнем уровне они только объявляют функции (в `dom.js` — Intl-форматтеры),
//! а проверяемая `parseReminderOffset` чистая и DOM не трогает.
//!
//! Зачем это испытание: непригодное число минут уходило бы на сервер, и человек
//! видел бы отказ 422 вместо подсказки рядом с полем.

import { test } from 'node:test';
import assert from 'node:assert/strict';

import { OFFSET_MAX, OFFSET_MIN, parseReminderOffset } from '../src/screens/settings/index.js';

test('parseReminderOffset принимает границы и середину диапазона', () => {
  assert.deepEqual(parseReminderOffset('0'), { ok: true, value: 0 });
  assert.deepEqual(parseReminderOffset(60), { ok: true, value: 60 });
  assert.deepEqual(parseReminderOffset(String(OFFSET_MAX)), { ok: true, value: OFFSET_MAX });
});

test('parseReminderOffset игнорирует пробелы вокруг числа', () => {
  assert.deepEqual(parseReminderOffset(' 45 '), { ok: true, value: 45 });
});

test('parseReminderOffset отвергает не-целое, отрицательное и пустое', () => {
  for (const raw of ['', '   ', 'abc', '-5', '1.5', '1e3', null, undefined]) {
    const result = parseReminderOffset(raw);
    assert.equal(result.ok, false, `ожидался отказ для ${JSON.stringify(raw)}`);
    assert.equal(typeof result.message, 'string');
  }
});

test('parseReminderOffset отвергает значение больше недели', () => {
  const result = parseReminderOffset(String(OFFSET_MAX + 1));
  assert.equal(result.ok, false);
  assert.match(result.message, /недели/);
});

test('границы сдвига совпадают с валидацией API', () => {
  assert.equal(OFFSET_MIN, 0);
  assert.equal(OFFSET_MAX, 10080);
});

test('formatDeviceTime: валидная дата форматируется, невалидная → пустая строка', async () => {
  const { formatDeviceTime } = await import('../src/screens/settings/index.js');
  assert.equal(formatDeviceTime(''), '');
  assert.equal(formatDeviceTime(null), '');
  assert.equal(formatDeviceTime(undefined), '');
  assert.equal(formatDeviceTime('not-a-date'), '');
  const formatted = formatDeviceTime('2026-12-18T12:00:00Z');
  assert.notEqual(formatted, '');
  assert.match(formatted, /18/);
});
