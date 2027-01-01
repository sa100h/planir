// E2E живого UI-кита («npm run kit»): поднимает локальный сервер кита
// (`scripts/kit-server.mjs` с Vite в middleware-режиме) и проверяет, что
// доска /kit открывается без ошибок, все 6 живых экранов монтируются в
// iframe, токены/компоненты отрисованы, а переключатель темы синхронизирует
// и доску, и экраны.
//
// Запуск: `npm run test:kit` (из web/). Нужен Chromium для Playwright
// (тот же, что у `npm run test:e2e`).

import { chromium } from 'playwright';
import { startKitServer } from '../scripts/kit-server.mjs';

const SCREEN_MARKERS = [
  { id: 'list', selector: '.task-item' },
  { id: 'matrix', selector: '.matrix, .matrix-cta' },
  { id: 'create', selector: '.screen-create .button-primary, .button-primary' },
  { id: 'edit', selector: '.edit-screen' },
  { id: 'calendar', selector: '.connection-form' },
  { id: 'settings', selector: '.priority-actions' },
];

const SCREENS = SCREEN_MARKERS;

const results = [];
function record(name, ok, detail = '') {
  results.push({ name, ok, detail });
  console.log(`${ok ? '✓' : '✗'} ${name}${detail ? ` — ${detail}` : ''}`);
}
async function step(name, fn) {
  try {
    const detail = await fn();
    record(name, true, detail ?? '');
  } catch (err) {
    record(name, false, err?.message ?? String(err));
  }
}

let server;
let browser;
try {
  server = await startKitServer({ port: 0 });
  const port = server.address().port;
  const base = `http://127.0.0.1:${port}`;

  browser = await chromium.launch({ args: ['--no-sandbox'] });
  const page = await browser.newPage({ viewport: { width: 1440, height: 1000 } });

  const pageErrors = [];
  const consoleErrors = [];
  page.on('pageerror', (e) => pageErrors.push(e.message));
  page.on('console', (m) => {
    if (m.type() === 'error' && !m.text().includes('favicon')) consoleErrors.push(m.text());
  });

  await page.goto(`${base}/kit`, { waitUntil: 'domcontentloaded', timeout: 30000 });
  await page.waitForSelector('.kit-iframe', { timeout: 15000 });

  await step('кит открывается: заголовок доски и 6 артбордов экранов', async () => {
    const title = await page.locator('.kit-topbar h1').innerText();
    if (!title.includes('живой UI-кит')) throw new Error(`неожиданный заголовок: ${title}`);
    const count = await page.locator('.kit-iframe').count();
    if (count !== 6) throw new Error(`ожидали 6 экранов, получили ${count}`);
  });

  await step('токены и компоненты: 13 свотчей, док с меню, шторка «Меню» и превью 0.7.11', async () => {
    const swatches = await page.locator('#kit-tokens .kit-token').count();
    if (swatches !== 13) throw new Error(`ожидали 13 токенов, получили ${swatches}`);
    const cards = await page.locator('#kit-components .kit-card').count();
    if (cards !== 11) throw new Error(`ожидали 11 карточек компонентов, получили ${cards}`);
    const menuBtn = await page.locator('#kit-components .kit-dock-preview .sq-menu').count();
    if (menuBtn !== 1) throw new Error('в превью дока нет кнопки меню ☰');
    const sheet = await page.locator('#kit-components .kit-sheet-preview .sheet-title').first().innerText();
    if (sheet.trim() !== 'Меню') throw new Error(`неожиданный заголовок шторки: ${sheet}`);
    const chips = await page.locator('#kit-components .filter-chip').count();
    if (chips < 3) throw new Error(`в превью фильтров нет чипсов: ${chips}`);
    const quick = await page.locator('#kit-components .quick-add-sheet .quick-title').count();
    if (quick !== 1) throw new Error('в превью быстрого создания нет поля');
    // 0.7.11: undo-тост, матрица с подсветкой, календарь со шторкой месяца/года.
    const undoToast = await page.locator('#kit-components [data-kit-card="undo-toast"] .undo-toast').count();
    if (undoToast !== 1) throw new Error(`в превью нет undo-тоста: ${undoToast}`);
    const undoBtn = await page.locator('#kit-components [data-kit-card="undo-toast"] .undo-toast-btn').first().innerText();
    if (undoBtn.trim() !== 'Вернуть') throw new Error(`кнопка undo-тоста: ожидали «Вернуть», получили «${undoBtn}»`);
    const dropTarget = await page.locator('#kit-components [data-kit-card="matrix"] .quad[data-drop-target]').count();
    if (dropTarget !== 1) throw new Error(`в превью матрицы нет квадранта с data-drop-target: ${dropTarget}`);
    const monthPicker = await page.locator('#kit-components [data-kit-card="calendar"] [data-kit-month-picker] .month-picker-seg').count();
    if (monthPicker !== 1) throw new Error(`в превью календаря нет шторки месяца/года: ${monthPicker}`);
    const calToggle = await page.locator('#kit-components [data-kit-card="calendar"] .cal-seg-btn').count();
    if (calToggle !== 2) throw new Error(`в превью календаря нет переключателя «Месяц/Неделя»: ${calToggle}`);
    // 0.8.0: повтор/чек-лист/права доступа.
    const recurBadges = await page.locator('#kit-components [data-kit-card="recurrence"] .chip-recurrence').count();
    if (recurBadges !== 2) throw new Error(`в превью повтора нет бейджей: ${recurBadges}`);
    const subtaskChips = await page.locator('#kit-components [data-kit-card="recurrence"] .chip-subtasks').count();
    if (subtaskChips !== 2) throw new Error(`в превью повтора нет счётчиков подзадач: ${subtaskChips}`);
    const checklistItems = await page.locator('#kit-components [data-kit-card="checklist"] .subtask-item').count();
    if (checklistItems !== 3) throw new Error(`в превью чек-листа нет строк: ${checklistItems}`);
    const offlineHint = await page.locator('#kit-components [data-kit-card="checklist"] [data-kit-offline-hint]').count();
    if (offlineHint !== 1) throw new Error('в превью чек-листа нет офлайн-подсказки');
    const accessRadios = await page.locator('#kit-components [data-kit-card="access"] .access-mode-radio').count();
    if (accessRadios !== 3) throw new Error(`в превью прав календаря нет радиокнопок: ${accessRadios}`);
    const busyItems = await page.locator('#kit-components [data-kit-card="access"] .cal-busy-item').count();
    if (busyItems !== 2) throw new Error(`в превью прав нет блоков занятости: ${busyItems}`);
    // Поиск по тегам внутри выпадающего меню (компонент в ките).
    const tagsTrigger = page.locator('#kit-components .tags-dropdown-trigger');
    await tagsTrigger.click();
    const tagSearch = page.locator('#kit-components .tags-dropdown-search-input');
    await tagSearch.waitFor({ state: 'visible', timeout: 4000 });
    await tagSearch.fill('фин');
    const visibleTags = await page.locator('#kit-components .tags-dropdown-option:visible').allInnerTexts();
    if (visibleTags.length !== 1 || visibleTags[0].trim() !== 'финансы') {
      throw new Error(`поиск по тегу в ките: ожидали ['финансы'], получили ${JSON.stringify(visibleTags)}`);
    }
    await tagsTrigger.click();
  });

  await step('все 6 экранов монтируются внутри iframe без горизонтальной прокрутки', async () => {
    // Ждём, пока каждый iframe пройдёт bootstrap и screen-boot.js откроет свой экран.
    // Показывать только «загрузку» недостаточно — проверяем характерные узлы экрана.
    await page
      .waitForFunction(
        (markers) =>
          markers.every(({ id, selector }) =>
            Boolean(
              document
                .querySelector(`.kit-iframe[data-kit-screen="${id}"]`)
                ?.contentDocument?.querySelector(selector),
            ),
          ),
        SCREEN_MARKERS,
        { timeout: 25000 },
      )
      .catch(async (err) => {
        const missing = await page
          .evaluate(
            (markers) =>
              markers
                .filter(
                  ({ id, selector }) =>
                    !document
                      .querySelector(`.kit-iframe[data-kit-screen="${id}"]`)
                      ?.contentDocument?.querySelector(selector),
                )
                .map((m) => m.id),
            SCREEN_MARKERS,
          )
          .catch(() => []);
        throw new Error(`экраны не отрисовались: ${missing.join(', ') || err.message}`);
      });
    const report = await page.evaluate(() => {
      const out = {};
      for (const f of document.querySelectorAll('.kit-iframe')) {
        const d = f.contentDocument;
        out[f.dataset.kitScreen] = {
          hscroll: d.documentElement.scrollWidth > d.documentElement.clientWidth,
          textLen: (d.body.innerText || '').trim().length,
        };
      }
      return out;
    });
    for (const s of SCREENS) {
      const r = report[s.id];
      if (!r || r.textLen < 40) throw new Error(`${s.id}: экран пустой (${r?.textLen ?? 0} символов)`);
      if (r.hscroll) throw new Error(`${s.id}: горизонтальная прокрутка`);
    }
    // 0.7.16: кнопка «Обновить» в шапке списка (рядом с поиском).
    const refreshBtn = await page.evaluate(() => {
      const d = document.querySelector('.kit-iframe[data-kit-screen="list"]')?.contentDocument;
      const btn = d?.querySelector('.icon-refresh-btn');
      if (!btn) return null;
      return { label: btn.getAttribute('aria-label'), icon: btn.querySelector('svg')?.getAttribute('data-icon') };
    });
    if (!refreshBtn) throw new Error('в шапке списка нет кнопки «Обновить» (.icon-refresh-btn)');
    if (refreshBtn.label !== 'Обновить') throw new Error(`aria-label кнопки обновления: ${refreshBtn.label}`);
    if (refreshBtn.icon !== 'refresh') throw new Error(`иконка кнопки обновления: ${refreshBtn.icon}`);
  });

  await step('переключатель темы меняет доску и все 6 iframe', async () => {
    await page.locator('[data-kit-theme="light"]').click();
    await page.waitForTimeout(300);
    const res = await page.evaluate(() => ({
      board: document.body.classList.contains('theme-light'),
      frames: [...document.querySelectorAll('.kit-iframe')].map(
        (f) => f.contentDocument?.body?.classList.contains('theme-light') ?? false,
      ),
    }));
    if (!res.board) throw new Error('доска не перешла в светлую тему');
    if (!res.frames.every(Boolean)) throw new Error(`не все iframe светлые: ${JSON.stringify(res.frames)}`);
    await page.locator('[data-kit-theme="dark"]').click();
    await page.waitForTimeout(200);
  });

  await step('переключатель плотности меняет body.compact у экранов', async () => {
    await page.locator('[data-kit-density="compact"]').click();
    await page.waitForTimeout(300);
    const frames = await page.evaluate(() =>
      [...document.querySelectorAll('.kit-iframe')].map(
        (f) => f.contentDocument?.body?.classList.contains('compact') ?? false,
      ),
    );
    if (!frames.every(Boolean)) throw new Error(`compact применился не ко всем: ${JSON.stringify(frames)}`);
    await page.locator('[data-kit-density="normal"]').click();
  });

  await step('ноль console.error и pageerror на доске и в экранах', async () => {
    if (pageErrors.length) throw new Error(`pageerror: ${pageErrors.join(' | ')}`);
    if (consoleErrors.length) throw new Error(`console.error: ${consoleErrors.join(' | ')}`);
  });
} catch (err) {
  record('fatal', false, err?.message ?? String(err));
} finally {
  if (browser) await browser.close().catch(() => {});
  if (server) await new Promise((resolve) => server.close(resolve));
}

const failed = results.filter((r) => !r.ok);
console.log('');
console.log(`UI-KIT: ${results.length - failed.length}/${results.length} проверок прошло`);
if (failed.length) {
  for (const f of failed) console.log(`  ✗ ${f.name} — ${f.detail}`);
  process.exit(1);
}
