//! Statische проверки 0.4.6: viewport-ограничения в разметке, touch-action
//! у корневых интерактивных элементов и отсутствие жёстко заданных ширин
//! у корневых контейнеров (страница не должна расползаться вьюпорт).
//!
//! Проверка намеренно статическая (node --test, без jsdom/браузера): читает
//! index.html и styles.css как текст и ищет ожидаемые декларации. Это
//! закрывает контракт «разметка содержит viewport-ограничения», который иначе
//! ловил бы только E2E.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const WEB_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const html = readFileSync(path.join(WEB_DIR, 'index.html'), 'utf8');
const css = readFileSync(path.join(WEB_DIR, 'src', 'styles.css'), 'utf8');

test('index.html: meta viewport ограничивает масштаб', () => {
  const m = html.match(/<meta\s+name="viewport"\s+content="([^"]+)"/i);
  assert.ok(m, 'meta name="viewport" отсутствует');
  const content = m[1];
  assert.match(content, /width=device-width/, 'нет width=device-width');
  assert.match(content, /initial-scale=1/, 'нет initial-scale=1');
  assert.match(content, /maximum-scale=1/, 'нет maximum-scale=1');
  assert.match(content, /minimum-scale=1/, 'нет minimum-scale=1');
  assert.match(content, /user-scalable=no/, 'нет user-scalable=no');
  assert.match(content, /viewport-fit=cover/, 'нет viewport-fit=cover');
});

test('styles.css: html/body не расползаются вбок', () => {
  // Правило может быть объединённым ("html,\nbody { ... }") или раздельным.
  const bodyRule = css.match(/(?:html,?\s*\n\s*)?body\s*\{([^}]*)\}/i);
  assert.ok(bodyRule, 'нет правила body');
  assert.match(bodyRule[1], /overflow-x:\s*(hidden|clip)/i, 'body: нет overflow-x: hidden/clip');
  const htmlRule = css.match(/html\s*\{([^}]*)\}/i);
  if (htmlRule && !/overflow-x:\s*(hidden|clip)/i.test(htmlRule[1])) {
    // допускается объединённое правило "html, body { overflow-x: ... }" — тогда
    // отдельного правила html нет. Спавннёмся в объединённого.
  }
  assert.match(css, /html(?:\s*,\s*body|\s*\{[^}]*overflow-x)[\s\S]{0,200}overflow-x:\s*(hidden|clip)/i);
});

test('styles.css: touch-action: manipulation у корневых интерактивных элементов', () => {
  // Ищем правило touch-action с нужными селекторами.
  const rules = [...css.matchAll(/([^{}]+)\{([^}]*touch-action[^}]*)\}/g)];
  const manipulation = rules.filter((r) => /touch-action:\s*manipulation/.test(r[2]));
  assert.ok(manipulation.length > 0, 'нет правила touch-action: manipulation');
  const combined = manipulation.map((r) => r[1]).join('\n');
  for (const sel of ['button', 'a', '[role="button"]', '.task-item', '.q-item', '.cal-day', '.chip-ico', '.sq-btn', '.v-btn']) {
    assert.ok(combined.includes(sel), `touch-action: manipulation не покрывает ${sel}`);
  }
});

test('styles.css: корневые контейнеры не имеют жёстко заданных ширин в px', () => {
  // html/body/main/.shell — контейнеры на всю ширину; установка width: <px>
  // на них — признак расползания вьюпорта.
  const rules = [...css.matchAll(/([^{}]+)\{([^}]*)\}/g)];
  const roots = /(?:^|[,\s])(html|body|main|\.shell|\.shell-body)(?:\s|,|\{|$)/;
  for (const [, sel, body] of rules) {
    if (!roots.test(sel.trim())) continue;
    const widthMatch = body.match(/\bwidth:\s*(\d+)px/);
    assert.ok(!widthMatch, `${sel.trim()} — жёсткая ширина ${widthMatch?.[1]}px`);
  }
});

test('styles.css: overflow-x: clip-fallback присутствует (sticky-док не ломается)', () => {
  assert.match(css, /@supports\s*\(\s*overflow\s*:\s*clip\s*\)/, 'нет @supports (overflow: clip)');
});

test('styles.css: top shell padding and gantt sticky header clear the iOS notch', () => {
  // iOS: viewport-fit=cover lets the page run under the status bar; the shell
  // must add env(safe-area-inset-top) to the top padding instead.
  const bodyRule = css.match(/(?:^|\n)body\s*\{(?=[^}]*margin:\s*0)([^}]*)\}/im);
  assert.ok(bodyRule, 'нет правила body');
  assert.match(bodyRule[1], /padding:\s*calc\(\s*12px\s*\+\s*env\(\s*safe-area-inset-top/i, 'body padding-top не учитывает safe-area-inset-top');

  const shellRule = css.match(/\.shell\s*\{([^}]*)\}/im);
  assert.ok(shellRule, 'нет правила .shell');
  assert.match(shellRule[1], /min-height:\s*calc\(\s*100vh[^)]*env\(\s*safe-area-inset-top/i, '.shell min-height не вычитает safe-area-inset-top');

  const ganttHead = css.match(/\.gantt-head\s*\{([^}]*)\}/im);
  assert.ok(ganttHead, 'нет правила .gantt-head');
  assert.match(ganttHead[1], /top:\s*env\(\s*safe-area-inset-top/i, '.gantt-head sticky top не учитывает safe-area-inset-top');

  // compact компактный режим — тот же паттерн (calc с env и 8px).
  const compactBody = css.match(/body\.compact\s*\{([^}]*)\}/im);
  assert.ok(compactBody, 'нет правила body.compact');
  assert.match(compactBody[1], /padding:\s*calc\(\s*8px\s*\+\s*env\(\s*safe-area-inset-top/i, 'body.compact padding-top не учитывает safe-area-inset-top');
});
