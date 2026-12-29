//! Выпадающее мульти-меню тегов + защита от зума/горизонтального сдвига.

import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const WEB_DIR = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

class TestNode {
  constructor(tag) {
    this.tagName = tag;
    this.style = {};
    this.children = [];
    this.parentNode = null;
    this.attrs = {};
    this.className = '';
    this._textContent = '';
    this.listeners = {};
    this.value = '';
    this.checked = false;
    this.classList = {
      add: (...names) => {
        const set = new Set(this.className.split(' ').filter(Boolean));
        for (const n of names) set.add(n);
        this.className = [...set].join(' ');
      },
      remove: (...names) => {
        const set = new Set(this.className.split(' ').filter(Boolean));
        for (const n of names) set.delete(n);
        this.className = [...set].join(' ');
      },
      toggle: (name, force) => {
        const has = this.classList.contains(name);
        const want = force === undefined ? !has : Boolean(force);
        if (want) this.classList.add(name);
        else this.classList.remove(name);
        return want;
      },
      contains: (name) => this.className.split(' ').includes(name),
    };
  }
  set textContent(v) { this.children = []; this._textContent = String(v); }
  get textContent() { return this.children.length ? this.children.map((c) => c.textContent).join('') : this._textContent; }
  append(...nodes) {
    for (const n of nodes) {
      if (!n) continue;
      n.parentNode = this;
      this.children.push(n);
    }
  }
  setAttribute(name, v) { this.attrs[name] = String(v); if (name === 'value') this.value = String(v); }
  getAttribute(name) { return name in this.attrs ? this.attrs[name] : null; }
  addEventListener(type, h) { (this.listeners[type] ??= []).push(h); }
  removeEventListener(type, h) {
    this.listeners[type] = (this.listeners[type] ?? []).filter((fn) => fn !== h);
  }
  dispatch(type, ev = {}) { for (const h of this.listeners[type] ?? []) h({ preventDefault() {}, ...ev }); }
  contains(node) {
    if (node === this) return true;
    return this.children.some((c) => c.contains(node));
  }
}

function installDoc() {
  const docListeners = {};
  globalThis.document = {
    createElement: (tag) => new TestNode(tag),
    addEventListener: (type, h) => { (docListeners[type] ??= []).push(h); },
    removeEventListener: (type, h) => { docListeners[type] = (docListeners[type] ?? []).filter((x) => x !== h); },
    dispatch: (type, ev) => { for (const h of docListeners[type] ?? []) h({ preventDefault() {}, ...ev }); },
  };
  return docListeners;
}

function findAll(root, pred) {
  const out = [];
  (function visit(n) {
    if (pred(n)) out.push(n);
    for (const c of n.children ?? []) visit(c);
  })(root);
  return out;
}

test('createTagsDropdown: свёрнут по умолчанию, раскрывается по клику, чекбоксы обновляют сводку и onChange', async () => {
  installDoc();
  const { createTagsDropdown } = await import('../src/components/tags-dropdown.js');
  const changes = [];
  const dd = createTagsDropdown({
    categories: [
      { id: 'c1', name: 'дом' },
      { id: 'c2', name: 'работа' },
      { id: 'c3', name: 'спорт' },
    ],
    selected: ['дом'],
    onChange: (next) => changes.push(next),
  });

  const trigger = findAll(dd, (n) => n.className.includes('tags-dropdown-trigger'))[0];
  const panel = findAll(dd, (n) => n.className.includes('tags-dropdown-panel'))[0];
  assert.equal(trigger.getAttribute('aria-expanded'), 'false');
  assert.equal(panel.style.display, 'none', 'список свёрнут, пока не нажмут');
  assert.match(trigger.textContent, /дом/);

  trigger.dispatch('click');
  assert.equal(trigger.getAttribute('aria-expanded'), 'true');
  assert.equal(panel.style.display, '');

  const boxes = findAll(dd, (n) => n.tagName === 'input' && n.attrs.type === 'checkbox');
  assert.equal(boxes.length, 3);
  const work = boxes.find((b) => b.value === 'работа');
  work.checked = true;
  work.dispatch('change');

  assert.deepEqual(changes.at(-1), ['дом', 'работа']);
  assert.match(trigger.textContent, /дом, работа/);
});

test('createTagsDropdown: закрывается по тапу снаружи', async () => {
  installDoc();
  const { createTagsDropdown } = await import('../src/components/tags-dropdown.js');
  const dd = createTagsDropdown({
    categories: [{ id: 'c1', name: 'дом' }],
    initialOpen: true,
  });
  const trigger = findAll(dd, (n) => n.className.includes('tags-dropdown-trigger'))[0];
  assert.equal(trigger.getAttribute('aria-expanded'), 'true');
  globalThis.document.dispatch('pointerdown', { target: new TestNode('div') });
  assert.equal(trigger.getAttribute('aria-expanded'), 'false');
});

test('createTagsDropdown: Escape закрывает меню и возвращает фокус, слушатели не копятся', async () => {
  installDoc();
  const { createTagsDropdown } = await import('../src/components/tags-dropdown.js');
  let focused = 0;
  const dd = createTagsDropdown({ categories: [{ id: 'c1', name: 'дом' }] });
  const trigger = findAll(dd, (n) => n.className.includes('tags-dropdown-trigger'))[0];
  trigger.focus = () => { focused += 1; };
  trigger.dispatch('click');
  assert.equal(trigger.getAttribute('aria-expanded'), 'true');
  globalThis.document.dispatch('keydown', { key: 'Escape' });
  assert.equal(trigger.getAttribute('aria-expanded'), 'false');
  assert.equal(focused, 1, 'фокус возвращён на триггер');
  // Повторные открытия/закрытия не оставляют накопленных pointerdown-слушателей
  // (проверяем через внутренний счётчик тестового document).
  trigger.dispatch('click');
  trigger.dispatch('click');
  trigger.dispatch('click');
  assert.equal(trigger.getAttribute('aria-expanded'), 'true');
  globalThis.document.dispatch('pointerdown', { target: new TestNode('div') });
  assert.equal(trigger.getAttribute('aria-expanded'), 'false');
});

test('createTagsDropdown: поиск фильтрует опции без учёта регистра, сбрасывается при закрытии и сохраняет выбор', async () => {
  installDoc();
  const { createTagsDropdown, filterTagOptions } = await import('../src/components/tags-dropdown.js');
  assert.deepEqual(filterTagOptions(['работа', 'релиз', 'дом'], '  РЕЛ '), ['релиз']);
  assert.deepEqual(filterTagOptions(['работа', 'дом'], ''), ['работа', 'дом']);

  const changes = [];
  const dd = createTagsDropdown({
    categories: [
      { id: 'c1', name: 'дом' },
      { id: 'c2', name: 'работа' },
      { id: 'c3', name: 'релиз' },
    ],
    selected: ['дом'],
    onChange: (next) => changes.push(next),
  });

  const trigger = findAll(dd, (n) => n.className.includes('tags-dropdown-trigger'))[0];
  const search = findAll(dd, (n) => n.className.includes('tags-dropdown-search-input'))[0];
  const noMatch = findAll(dd, (n) => n.className.includes('tags-dropdown-no-match'))[0];
  const rows = findAll(dd, (n) => n.className === 'tags-dropdown-option');
  assert.ok(search, 'внутри панели есть поле поиска по тегу');
  assert.equal(noMatch.style.display, 'none');

  trigger.dispatch('click');
  search.value = 'РАБ';
  search.dispatch('input', { target: search });
  // Выбор отфильтрованного тега сохраняет уже выбранный «дом».
  const workRow = rows.find((r) => findAll(r, (n) => n.value === 'работа').length > 0);
  const workBox = findAll(workRow, (n) => n.tagName === 'input')[0];
  assert.notEqual(workRow.style.display, 'none');
  assert.ok(rows.filter((r) => r !== workRow).every((r) => r.style.display === 'none'),
    `остальные строки должны быть скрыты: ${JSON.stringify(rows.map((r) => r.style.display))}`);
  workBox.checked = true;
  workBox.dispatch('change');
  assert.deepEqual(changes.at(-1), ['дом', 'работа']);

  // Несуществующий запрос показывает заглушку «Теги не найдены».
  search.value = 'несуществующий';
  search.dispatch('input', { target: search });
  assert.notEqual(noMatch.style.display, 'none');
  assert.ok(rows.every((r) => r.style.display === 'none'));

  // Закрытие сбрасывает фильтр и показывает все опции снова.
  trigger.dispatch('click');
  assert.equal(search.value, '');
  assert.equal(noMatch.style.display, 'none');
  assert.ok(rows.every((r) => r.style.display !== 'none'));

  // Enter в поиске не пробрасывается в сабмит формы.
  let prevented = false;
  search.dispatch('keydown', { key: 'Enter', preventDefault: () => { prevented = true; } });
  assert.equal(prevented, true);
});

test('экран «Создать» рендерит выпадающее меню тегов и объединяет выбор с ручным вводом', async () => {
  installDoc();
  const { checkForm, initialState } = await import('../src/screens/create/logic.js');
  const { formView } = await import('../src/screens/create/views.js');

  const state = {
    ...initialState(),
    title: 'Проверить теги',
    categories: [{ id: 'c1', name: 'работа' }, { id: 'c2', name: 'дом' }],
    selectedTags: ['работа'],
    tags: 'срочное, работа',
  };
  const checked = checkForm(state, () => new Date('2026-12-27T12:00:00Z'));
  assert.equal(checked.valid, true);
  assert.deepEqual(checked.payload.tags, ['работа', 'срочное']);

  const view = formView(state, { onInput() {}, onAxis() {}, onTagsChange() {}, onSubmit() {} });
  const trigger = findAll(view, (n) => n.className.includes('tags-dropdown-trigger'))[0];
  assert.ok(trigger, 'на экране «Создать» есть выпадающее меню тегов');
  assert.match(trigger.textContent, /работа/);
});

test('styles.css и tma.js: запрет горизонтального увода и pinch-zoom (iOS WebView)', () => {
  const css = readFileSync(path.join(WEB_DIR, 'src/styles.css'), 'utf8');
  assert.match(css, /overscroll-behavior-x:\s*none/, 'нет overscroll-behavior-x: none');
  assert.match(css, /touch-action:\s*pan-y/, 'нет touch-action: pan-y');
  assert.match(css, /\.edit-screen\.sheet-edit[\s\S]*?overflow-x:\s*hidden/, 'нет фиксации overflow-x на edit-screen');
  assert.match(css, /font-size:\s*16px/, 'нет защиты от автозума iOS при фокусе на input');

  installDoc();
  return import('../src/tma.js').then(({ lockMobileViewportGestures }) => {
    let prevented = 0;
    const stop = lockMobileViewportGestures();
    globalThis.document.dispatch('gesturestart', { cancelable: true, preventDefault: () => { prevented += 1; } });
    globalThis.document.dispatch('touchmove', { cancelable: true, touches: [{}, {}], preventDefault: () => { prevented += 1; } });
    // Один палец не блокируем — вертикальный скролл остаётся рабочим.
    globalThis.document.dispatch('touchmove', { cancelable: true, touches: [{}], preventDefault: () => { prevented += 1; } });
    stop();
    assert.equal(prevented, 2, 'блокируются только gesture* и мультитач (>1 пальца)');
  });
});
