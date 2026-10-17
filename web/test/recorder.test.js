// P7-T2 — голосовой ввод: чистые хелперы записи (web/src/screens/voice/recorder.js).
//
// createRecorder привязан к MediaRecorder/getUserMedia — об этом пишет экран
// (index.js), а не строка. Здесь проверяем чистые функции: выбор MIME из
// белого списка и человекское объяснение отказа микрофона.

import test from 'node:test';
import assert from 'node:assert/strict';

import { pickMimeType, microphoneErrorText, MAX_DURATION_SECS } from '../src/screens/voice/recorder.js';

// --- pickMimeType: выбор MIME из белого списка сервера --------------------

test('pickMimeType: первый поддерживаемый тип из белого списка', () => {
  // Ставим fake, который «поддерживает» только ogg — pickMimeType должен
  // вернуть первый из белого списка, который браузер принял.
  globalThis.MediaRecorder = { isTypeSupported: (t) => t === 'audio/ogg' };
  assert.equal(pickMimeType(), 'audio/ogg');
});

test('pickMimeType: audio/webm поддерживается — берём первый (opus)', () => {
  globalThis.MediaRecorder = { isTypeSupported: (t) => t.startsWith('audio/webm') };
  assert.equal(pickMimeType(), 'audio/webm;codecs=opus');
});

test('pickMimeType: ничего не поддерживается — null (оставляем выбор браузеру)', () => {
  globalThis.MediaRecorder = { isTypeSupported: () => false };
  assert.equal(pickMimeType(), null);
});

test('pickMimeType: нет isTypeSupported — null', () => {
  globalThis.MediaRecorder = {};
  assert.equal(pickMimeType(), null);
});

// --- microphoneErrorText: объяснение отказа микрофона ----------------------

test('microphoneErrorText: NotAllowedError — запрос разрешения', () => {
  assert.equal(
    microphoneErrorText({ name: 'NotAllowedError' }),
    'Доступ к микрофону запрещён. Разрешите его в настройках Telegram и попробуйте снова.',
  );
});

test('microphoneErrorText: SecurityError — тот же текст', () => {
  assert.equal(
    microphoneErrorText({ name: 'SecurityError' }),
    'Доступ к микрофону запрещён. Разрешите его в настройках Telegram и попробуйте снова.',
  );
});

test('microphoneErrorText: NotFoundError — микрофон не найден', () => {
  assert.equal(
    microphoneErrorText({ name: 'NotFoundError' }),
    'Микрофон не найден: запишите голосовое прямо в чате с ботом.',
  );
});

test('microphoneErrorText: OverconstrainedError — та же ветка «микрофон не найден»', () => {
  // Находка 6 ревью t_af17e8b3: ветка с двумя именами (NotFoundError |
  // OverconstrainedError) проверялась только первым именем.
  assert.equal(
    microphoneErrorText({ name: 'OverconstrainedError' }),
    'Микрофон не найден: запишите голосовое прямо в чате с ботом.',
  );
});

test('microphoneErrorText: NotReadableError — микрофон занят другим приложением', () => {
  assert.equal(
    microphoneErrorText({ name: 'NotReadableError' }),
    'Микрофон занят другим приложением. Закройте его и попробуйте снова.',
  );
});

test('microphoneErrorText: UnknownError — общий текст без обрыва', () => {
  assert.equal(
    microphoneErrorText({ name: 'UnknownError' }),
    'Не удалось начать запись. Попробуйте ещё раз или отправьте голосовое боту.',
  );
});

test('microphoneErrorText: без поля name — общий текст', () => {
  assert.equal(
    microphoneErrorText({}),
    'Не удалось начать запись. Попробуйте ещё раз или отправьте голосовое боту.',
  );
});

// --- константы ------------------------------------------------------------

test('MAX_DURATION_SECS = 900 с (литерал, а не выражение из кода)', () => {
  // Находка 8 ревью t_af17e8b3: `15 * 60` повторяло выражение модуля, поэтому
  // проба ловила только совпадение формулировки. Предел пишем числом.
  assert.equal(MAX_DURATION_SECS, 900);
});
