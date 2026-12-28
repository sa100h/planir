//! Юнит-тесты: календарь — граница дня недели в weekView (требование 2 ТЗ).
//! Локальный день недели не сдвигается в UTC+3 и UTC−5 (регресс toISOString).
//! Запускается в дочерних процессах с TZ=Europe/Moscow и TZ=America/New_York.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { join } from 'node:path';

const fixturePath = join(
  fileURLToPath(new URL('.', import.meta.url)),
  'fixtures',
  'tz-boundary.mjs',
);

/** Запустить фикстуру с заданным TZ и вернуть {ok, detail, tz}. */
function runFixture(tz) {
  const result = spawnSync(process.execPath, [fixturePath, tz], {
    encoding: 'utf8',
    timeout: 15000,
  });
  if (result.error) throw result.error;
  const line = result.stdout.trim().split('\n').pop();
  return JSON.parse(line);
}

test('граница дня weekView: UTC+3 (Europe/Moscow) — сетка строится по локальным дням', () => {
  const r = runFixture('Europe/Moscow');
  assert.ok(r.ok, `фикстура упала: ${r.detail}`);
  assert.equal(r.tz, 'Europe/Moscow');
});

test('граница дня weekView: UTC−4/−5 (America/New_York) — сетка строится по локальным дням', () => {
  const r = runFixture('America/New_York');
  assert.ok(r.ok, `фикстура упала: ${r.detail}`);
  assert.equal(r.tz, 'America/New_York');
});

test('граница дня: ISO-строка ≠ локальный день (кейс UTC−4, регресс toISOString)', () => {
  // Прямая проверка: 2026-06-11T03:30Z — в NY это ещё 10-е (UTC−4 DST),
  // но toISOString() вернул бы '2026-06-11'.
  const tzProcess = spawnSync(
    process.execPath,
    ['--input-type=module', '-e', `
      const d = new Date('2026-06-11T03:30:00.000Z');
      const local = \`\${d.getFullYear()}-\${String(d.getMonth() + 1).padStart(2, '0')}-\${String(d.getDate()).padStart(2, '0')}\`;
      const utc = d.toISOString().slice(0, 10);
      console.log(JSON.stringify({ local, utc }));
    `],
    { encoding: 'utf8', timeout: 10000, env: { ...process.env, TZ: 'America/New_York' } },
  );
  const r = JSON.parse(tzProcess.stdout.trim());
  assert.equal(r.local, '2026-06-10');
  assert.equal(r.utc, '2026-06-11');
  assert.notEqual(r.local, r.utc);
});

test('граница дня: UTC+3 обратный кейс — 22:00 UTC 10-го = 01:00 11-го MSK', () => {
  const tzProcess = spawnSync(
    process.execPath,
    ['--input-type=module', '-e', `
      const d = new Date('2026-06-10T22:00:00.000Z');
      const local = \`\${d.getFullYear()}-\${String(d.getMonth() + 1).padStart(2, '0')}-\${String(d.getDate()).padStart(2, '0')}\`;
      const utc = d.toISOString().slice(0, 10);
      console.log(JSON.stringify({ local, utc }));
    `],
    { encoding: 'utf8', timeout: 10000, env: { ...process.env, TZ: 'Europe/Moscow' } },
  );
  const r = JSON.parse(tzProcess.stdout.trim());
  assert.equal(r.local, '2026-06-11');
  assert.equal(r.utc, '2026-06-10');
  assert.notEqual(r.local, r.utc);
});

test('день недели для фиксированной даты: getDay() не зависит от toISOString', () => {
  // 2026-06-10 — среда (3). В UTC−5 локально это всё ещё среда,
  // в UTC+3 — тоже среда. Проверяем getDay() на локально созданных датах.
  const tzProcess = spawnSync(
    process.execPath,
    ['--input-type=module', '-e', `
      const d1 = new Date(2026, 5, 10); // 10 июня 2026, локально
      const d2 = new Date(2026, 5, 14); // 14 июня 2026, воскресенье
      console.log(JSON.stringify({
        wed: d1.getDay(),
        sun: d2.getDay(),
        wedStr: d1.toISOString().slice(0, 10),
        sunStr: d2.toISOString().slice(0, 10),
      }));
    `],
    { encoding: 'utf8', timeout: 10000, env: { ...process.env, TZ: 'America/New_York' } },
  );
  const r = JSON.parse(tzProcess.stdout.trim());
  assert.equal(r.wed, 3);  // среда
  assert.equal(r.sun, 0);  // воскресенье
  // toISOString может сдвинуть дату — getDay() не должен.
  // (В NY UTC−4 10 июня 00:00 локального = 04:00Z → ISO-дата та же,
  //  но это не гарантия для всех TZ — проверяем именно getDay().)
});

test('список дней недели для выбранного дня: 7 дней, Пн–Вс, локальные YYYY-MM-DD', () => {
  // Неделя 8–14 июня 2026: Пн=8 … Вс=14. Собираем локальные даты.
  const tzProcess = spawnSync(
    process.execPath,
    ['--input-type=module', '-e', `
      const days = [];
      for (let i = 0; i < 7; i++) {
        const d = new Date(2026, 5, 8 + i);
        days.push(\`\${d.getFullYear()}-\${String(d.getMonth() + 1).padStart(2, '0')}-\${String(d.getDate()).padStart(2, '0')}\`);
      }
      console.log(JSON.stringify(days));
    `],
    { encoding: 'utf8', timeout: 10000, env: { ...process.env, TZ: 'Europe/Moscow' } },
  );
  const days = JSON.parse(tzProcess.stdout.trim());
  assert.equal(days.length, 7);
  assert.equal(days[0], '2026-06-08');
  assert.equal(days[6], '2026-06-14');
});