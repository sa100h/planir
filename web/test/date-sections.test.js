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

test('uniqueTags: уникальные теги по алфавиту, пустые отбрасываются', () => {
  assert.deepEqual(
    uniqueTags([{ tags: ['работа', 'дом'] }, { tags: ['работа', '  '] }, { tags: null }]),
    ['дом', 'работа'],
  );
});
