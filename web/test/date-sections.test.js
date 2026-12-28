//! Секции списка по датам (web/src/screens/backlog/logic.js, 0.7.10).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { groupTasksByDate, uniqueTags } from '../src/screens/backlog/logic.js';

const NOW = new Date(2027, 0, 10, 15, 30, 0); // 10 января 2027, 15:30 локально
const day = (offset, hour = 10) => new Date(2027, 0, 10 + offset, hour, 0, 0, 0).toISOString();

test('groupTasksByDate: порядок секций и границы дня', () => {
  const tasks = [
    { id: 'nodate', title: 'n' },
    { id: 'later', title: 'l', dueAt: day(8) },
    { id: 'week', title: 'w', dueAt: day(7) },
    { id: 'tomorrow', title: 't', dueAt: day(1, 23) },
    { id: 'today', title: 'd', dueAt: day(0, 0) },
    { id: 'overdue', title: 'o', dueAt: day(-1, 23) },
  ];
  const sections = groupTasksByDate(tasks, NOW);
  assert.deepEqual(sections.map((s) => s.id), ['overdue', 'today', 'tomorrow', 'week', 'later', 'nodate']);
  assert.deepEqual(sections.map((s) => s.tasks.length), [1, 1, 1, 1, 1, 1]);
  assert.equal(sections[0].title, 'Просрочено');
  assert.equal(sections[5].title, 'Без даты');
});

test('groupTasksByDate: пустые секции не выводятся, внутри — по сроку', () => {
  const tasks = [
    { id: 'late', title: 'late', dueAt: day(0, 20) },
    { id: 'early', title: 'early', dueAt: day(0, 9) },
  ];
  const sections = groupTasksByDate(tasks, NOW);
  assert.equal(sections.length, 1);
  assert.equal(sections[0].id, 'today');
  assert.deepEqual(sections[0].tasks.map((t) => t.id), ['early', 'late']);
});

test('groupTasksByDate: +7 дней — ещё «На этой неделе», +8 — «Позже»', () => {
  const s = groupTasksByDate([{ id: 'a', dueAt: day(7) }, { id: 'b', dueAt: day(8) }], NOW);
  assert.deepEqual(s.map((x) => x.id), ['week', 'later']);
});

// ── Сортировка внутри секций (доводка 0.7.12, п.3) ────────────────────────

const mkTask = (id, extra = {}) => ({ id, title: id, ...extra });

test('groupTasksByDate: sort="due" (дефолт) — поведение прежнее, по сроку', () => {
  const tasks = [
    mkTask('late', { dueAt: day(0, 20) }),
    mkTask('early', { dueAt: day(0, 9) }),
    mkTask('mid', { dueAt: day(0, 12) }),
  ];
  const sections = groupTasksByDate(tasks, NOW, 'due');
  assert.deepEqual(sections[0].tasks.map((t) => t.id), ['early', 'mid', 'late']);
  // Явный 'due' эквивалентен дефолту.
  assert.deepEqual(
    groupTasksByDate(tasks, NOW).map((s) => s.tasks.map((t) => t.id)),
    sections.map((s) => s.tasks.map((t) => t.id)),
  );
});

test('groupTasksByDate: sort="priority" — приоритет 0→3, затем срок', () => {
  const tasks = [
    mkTask('p3-early', { dueAt: day(0, 9), priority: 3 }),
    mkTask('p1-late', { dueAt: day(0, 20), priority: 1 }),
    mkTask('p0', { dueAt: day(0, 12), priority: 0 }),
    mkTask('p2', { dueAt: day(0, 10), priority: 2 }),
  ];
  const sections = groupTasksByDate(tasks, NOW, 'priority');
  assert.deepEqual(sections[0].tasks.map((t) => t.id), ['p0', 'p1-late', 'p2', 'p3-early']);
});

test('groupTasksByDate: sort="priority" — приоритет важнее срока (p3 раньше p0 по сроку — нет)', () => {
  // p3 с ранним сроком НЕ может обойти p0: приоритет первичен.
  const tasks = [
    mkTask('p3-early', { dueAt: day(0, 8), priority: 3 }),
    mkTask('p0-late', { dueAt: day(0, 22), priority: 0 }),
  ];
  const sections = groupTasksByDate(tasks, NOW, 'priority');
  assert.deepEqual(sections[0].tasks.map((t) => t.id), ['p0-late', 'p3-early']);
});

test('groupTasksByDate: sort="priority" — без приоритета — после задач с приоритетом', () => {
  // В одной секции («Сегодня»): задача с приоритетом идёт раньше задачи без него.
  const tasks = [
    mkTask('noprio', { dueAt: day(0, 10) }), // срок есть, приоритета нет → rank 99
    mkTask('p1', { dueAt: day(0, 9), priority: 1 }),
  ];
  const sections = groupTasksByDate(tasks, NOW, 'priority');
  assert.equal(sections.length, 1);
  assert.deepEqual(sections[0].tasks.map((t) => t.id), ['p1', 'noprio']);
  // Задача вообще без срока уходит в «Без дату» и не смешивается с сегодняшними.
  const withNoDate = groupTasksByDate(
    [mkTask('nodue'), mkTask('p1', { dueAt: day(0, 9), priority: 1 })],
    NOW,
    'priority',
  );
  assert.deepEqual(withNoDate.map((s) => s.id), ['today', 'nodate']);
});

test('groupTasksByDate: sort="priority" — одинаковый приоритет → по сроку', () => {
  const tasks = [
    mkTask('b', { dueAt: day(0, 20), priority: 2 }),
    mkTask('a', { dueAt: day(0, 9), priority: 2 }),
  ];
  const sections = groupTasksByDate(tasks, NOW, 'priority');
  assert.deepEqual(sections[0].tasks.map((t) => t.id), ['a', 'b']);
});

test('groupTasksByDate: sort="created" — новые сверху', () => {
  const tasks = [
    mkTask('old', { createdAt: '2027-01-01T10:00:00.000Z', dueAt: day(0, 9) }),
    mkTask('new', { createdAt: '2027-01-09T10:00:00.000Z', dueAt: day(0, 20) }),
    mkTask('mid', { createdAt: '2027-01-05T10:00:00.000Z', dueAt: day(0, 12) }),
  ];
  const sections = groupTasksByDate(tasks, NOW, 'created');
  assert.deepEqual(sections[0].tasks.map((t) => t.id), ['new', 'mid', 'old']);
});

test('groupTasksByDate: sort="created" — без createdAt — в конец', () => {
  const tasks = [
    mkTask('with-ts', { createdAt: '2027-01-09T10:00:00.000Z', dueAt: day(0, 9) }),
    mkTask('no-ts', { dueAt: day(0, 12) }),
    mkTask('older-ts', { createdAt: '2027-01-01T10:00:00.000Z', dueAt: day(0, 20) }),
  ];
  const sections = groupTasksByDate(tasks, NOW, 'created');
  assert.deepEqual(sections[0].tasks.map((t) => t.id), ['with-ts', 'older-ts', 'no-ts']);
});

test('groupTasksByDate: сортировка применяется внутри каждой секции', () => {
  const tasks = [
    mkTask('today-late', { dueAt: day(0, 20), priority: 3 }),
    mkTask('today-early', { dueAt: day(0, 9), priority: 0 }),
    mkTask('tomorrow-late', { dueAt: day(1, 20), priority: 3 }),
    mkTask('tomorrow-early', { dueAt: day(1, 9), priority: 1 }),
  ];
  const sections = groupTasksByDate(tasks, NOW, 'priority');
  const byId = Object.fromEntries(sections.map((s) => [s.id, s.tasks.map((t) => t.id)]));
  assert.deepEqual(byId.today, ['today-early', 'today-late']);
  assert.deepEqual(byId.tomorrow, ['tomorrow-early', 'tomorrow-late']);
});

test('groupTasksByDate: неизвестный sort → поведение по сроку (дефолт)', () => {
  const tasks = [
    mkTask('late', { dueAt: day(0, 20) }),
    mkTask('early', { dueAt: day(0, 9) }),
  ];
  const sections = groupTasksByDate(tasks, NOW, 'nonsense');
  assert.deepEqual(sections[0].tasks.map((t) => t.id), ['early', 'late']);
});

test('uniqueTags: уникальные теги по алфавиту, пустые отбрасываются', () => {
  assert.deepEqual(
    uniqueTags([{ tags: ['работа', 'дом'] }, { tags: ['работа', '  '] }, { tags: null }]),
    ['дом', 'работа'],
  );
});
