//! Чистая логика голосового экрана (web/src/screens/voice/logic.js).
//!
//! Модуль без DOM и без клиента API: только решения. Здесь закрепляем то, что
//! раньше жило внутри конструктора `createVoiceScreen` и не проверялось вовсе
//! (карта t_5c4354b1).

import { test } from 'node:test';
import assert from 'node:assert/strict';

import {
  attemptsHint,
  clock,
  confidenceText,
  confirmRows,
  extensionFor,
  idleHint,
  initialState,
  isNearLimit,
  pollOutcome,
  progressText,
  sttFailureText,
  UNKNOWN_ATTEMPTS,
  voiceErrors,
} from '../src/screens/voice/logic.js';

/** Поддельные зависимости форматирования для `confirmRows`. */
const format = { formatFull: (value) => `full:${value}`, priorityLabel: (value) => `p${value}` };

test('clock: секунды в «минуты:секунды»', () => {
  assert.equal(clock(0), '0:00');
  assert.equal(clock(9), '0:09');
  assert.equal(clock(65), '1:05');
  assert.equal(clock(600), '10:00');
});

test('clock: мусор на входе не даёт «NaN»', () => {
  assert.equal(clock(null), '0:00');
  assert.equal(clock(undefined), '0:00');
  assert.equal(clock('abc'), '0:00');
  assert.equal(clock(-5), '0:00');
});

test('confidenceText: доля переводится в проценты, проценты не удваиваются', () => {
  assert.equal(confidenceText(0.91), '91 %');
  assert.equal(confidenceText(1), '100 %');
  assert.equal(confidenceText(87), '87 %');
  assert.equal(confidenceText(0), '0 %');
});

test('confidenceText: без числа — подписи нет', () => {
  // Поле отсутствует в ответе сервера → `undefined` (не `null`: `Number(null)`
  // даёт 0, и подпись «0 %» показывается — поведение исходного экрана).
  assert.equal(confidenceText(undefined), null);
  assert.equal(confidenceText('abc'), null);
  assert.equal(confidenceText(NaN), null);
});

test('extensionFor: известные MIME и запасной вариант', () => {
  assert.equal(extensionFor('audio/webm'), 'webm');
  assert.equal(extensionFor('audio/mp4'), 'm4a');
  assert.equal(extensionFor('audio/ogg'), 'ogg');
  assert.equal(extensionFor('audio/x-m4a'), 'm4a');
  assert.equal(extensionFor('application/octet-stream'), 'webm');
  assert.equal(extensionFor(null), 'webm');
});

test('sttFailureText: пустой транскрипт — подсказка про микрофон и шум', () => {
  const text = sttFailureText('постоянный отказ обработчика: провайдер вернул пустой транскрипт');
  assert.match(text, /микрофон/i);
  assert.match(text, /ещё раз/i);
});

test('sttFailureText: короткая запись и таймаут распознаются по-разному', () => {
  const short = sttFailureText('запись слишком короткая');
  const timeout = sttFailureText('сервис недоступен: timeout');
  assert.match(short, /короткая/i);
  assert.match(timeout, /не ответил/i);
  assert.notEqual(short, timeout);
});

test('sttFailureText: неизвестная причина — общая фраза, а не пустая строка', () => {
  const text = sttFailureText('что-то пошло не так');
  assert.equal(typeof text, 'string');
  assert.ok(text.length > 0);
});

test('confirmRows: заполненные поля попадают в строки, пустые — с подсказкой', () => {
  const rows = confirmRows(
    { title: 'Позвонить маме', due_at: '2026-11-01T10:00:00Z', tags: ['дом'], priority: 2 },
    format,
  );
  const byLabel = Object.fromEntries(rows.map((row) => [row.label, row.value]));
  assert.equal(byLabel['Заголовок'], 'Позвонить маме');
  assert.equal(byLabel['Срок'], 'full:2026-11-01T10:00:00Z');
  assert.equal(byLabel['Напомнить'], 'по настройкам профиля');
  assert.equal(byLabel['Приоритет'], 'p2');
  assert.equal(byLabel['Теги'], '#дом');
});

test('confirmRows: уверенность и расшифровка добавляются только при наличии', () => {
  const withExtras = confirmRows({ title: 'T', confidence: 0.9, transcript: 'позвонить маме' }, format);
  const labels = withExtras.map((row) => row.label);
  assert.ok(labels.includes('Уверенность разбора'));
  assert.ok(labels.includes('Распознано'));

  const without = confirmRows({ title: 'T' }, format);
  const plain = without.map((row) => row.label);
  assert.ok(!plain.includes('Уверенность разбора'));
  assert.ok(!plain.includes('Распознано'));
});

test('confirmRows: пустые поля не роняют разметку', () => {
  const rows = confirmRows(null, format);
  const byLabel = Object.fromEntries(rows.map((row) => [row.label, row.value]));
  assert.equal(byLabel['Заголовок'], '—');
  assert.equal(byLabel['Срок'], 'без срока');
  assert.equal(byLabel['Теги'], 'нет');
});

test('pollOutcome: done с подтверждением ведёт на экран подтверждения', () => {
  assert.deepEqual(pollOutcome({ status: 'done', pendingId: 'p1' }), { kind: 'confirm' });
});

test('pollOutcome: done без подтверждения — разбор протух', () => {
  const outcome = pollOutcome({ status: 'done', pendingId: null });
  assert.equal(outcome.kind, 'failed');
  assert.equal(outcome.error.code, 'expired');
});

test('pollOutcome: failed отдаёт понятную причину', () => {
  const outcome = pollOutcome({ status: 'failed', error: 'провайдер вернул пустой транскрипт' });
  assert.equal(outcome.kind, 'failed');
  assert.equal(outcome.error.code, 'stt_failed');
  assert.match(outcome.error.userMessage, /микрофон/i);
});

test('pollOutcome: серия unknown копится и в пределе даёт «не найдено»', () => {
  const first = pollOutcome({ status: 'unknown', unknownStreak: 0 });
  assert.deepEqual(first, { kind: 'wait', streak: 1 });

  const last = pollOutcome({ status: 'unknown', unknownStreak: UNKNOWN_ATTEMPTS - 1 });
  assert.equal(last.kind, 'failed');
  assert.equal(last.error.code, 'not_found');
});

test('pollOutcome: работающий разбор ждёт и сбрасывает серию unknown', () => {
  assert.deepEqual(pollOutcome({ status: 'running', unknownStreak: 3 }), { kind: 'wait', streak: 0 });
});

test('initialState: старт с простоя и без ошибок', () => {
  const state = initialState();
  assert.equal(state.phase, 'idle');
  assert.equal(state.error, null);
  assert.equal(state.jobId, null);
  assert.equal(state.busy, false);
});

test('isNearLimit: предупреждение включается на пороге', () => {
  assert.equal(isNearLimit(0, 840), false);
  assert.equal(isNearLimit(839, 840), false);
  assert.equal(isNearLimit(840, 840), true);
});

test('idleHint: предел записи в минутах, а не в секундах', () => {
  assert.match(idleHint(900), /15 минут/);
});

test('progressText: фазы загрузки и разбора называют себя', () => {
  assert.match(progressText('uploading', { size: 4096 }), /4 КБ/);
  assert.equal(progressText('processing', { jobStatus: 'running' }), 'Распознаю запись…');
  assert.equal(progressText('processing', { jobStatus: 'queued' }), 'Разбор в очереди…');
});

test('attemptsHint: остаток и исчерпание говорят разное', () => {
  assert.match(attemptsHint(2), /2/);
  assert.match(attemptsHint(0), /исчерпаны/i);
  assert.equal(attemptsHint(null), null);
});

test('voiceErrors: у каждой ошибки есть код и текст для человека', () => {
  for (const key of ['noJob', 'notFound', 'expired', 'timeout', 'editLimit']) {
    const error = voiceErrors[key]();
    assert.equal(typeof error.code, 'string');
    assert.ok(error.message.length > 0);
  }
  assert.equal(voiceErrors.microphone(null).code, 'microphone');
});
