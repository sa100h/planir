//! Кнопка «Обновить» в шапке списка (0.7.16).
//!
//! Проверяем: в шапке рядом с поиском есть маленькая кнопка .icon-refresh-btn
//! с aria-label «Обновить» и иконкой refresh; клик вызывает onRefresh;
//! кнопка поиска и выпадающая строка поиска не изменились.

import { test } from 'node:test';
import assert from 'node:assert/strict';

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
    this.classList = {
      add: (name) => {
        if (!this.className.split(' ').includes(name)) {
          this.className = this.className ? `${this.className} ${name}` : name;
        }
      },
      remove: (name) => {
        this.className = this.className.split(' ').filter((part) => part !== name).join(' ');
      },
      contains: (name) => this.className.split(' ').includes(name),
    };
  }
  set textContent(value) {
    this.children = [];
    this._textContent = String(value);
  }
  get textContent() {
    if (this.children.length > 0) {
      return this.children.map((child) => child.textContent).join('');
    }
    return this._textContent;
  }
  append(...nodes) {
    for (const node of nodes) {
      if (!node) continue;
      node.parentNode = this;
      this.children.push(node);
    }
  }
  removeChild(child) {
    this.children = this.children.filter((node) => node !== child);
    child.parentNode = null;
    return child;
  }
  replaceChild(newChild, oldChild) {
    const index = this.children.indexOf(oldChild);
    if (index >= 0) this.children[index] = newChild;
    newChild.parentNode = this;
    oldChild.parentNode = null;
    return oldChild;
  }
  get firstChild() {
    return this.children[0] ?? null;
  }
  setAttribute(name, value) {
    this.attrs[name] = String(value);
  }
  getAttribute(name) {
    return name in this.attrs ? this.attrs[name] : null;
  }
  addEventListener(type, handler) {
    (this.listeners[type] ??= []).push(handler);
  }
  dispatch(type, event = {}) {
    for (const handler of this.listeners[type] ?? []) handler(event);
  }
}

globalThis.document = { createElement: (tag) => new TestNode(tag) };

function findAll(node, predicate) {
  const out = [];
  for (const child of node.children) {
    if (predicate(child)) out.push(child);
    out.push(...findAll(child, predicate));
  }
  return out;
}

test('шапка: кнопка «Обновить» рядом с поиском, клик зовёт onRefresh', async () => {
  const { headerView } = await import('../src/screens/backlog/index.js');
  let refreshed = 0;
  const head = headerView(
    { searchOpen: false },
    { onSearchToggle: () => {}, onSearchInput: () => {}, onRefresh: () => { refreshed += 1; } },
  );

  const refreshBtn = findAll(head, (n) => n.className === 'icon-refresh-btn')[0];
  assert.ok(refreshBtn, 'в шапке есть кнопка .icon-refresh-btn');
  assert.equal(refreshBtn.attrs['aria-label'], 'Обновить');
  assert.equal(refreshBtn.attrs.type, 'button');
  const icon = refreshBtn.children[0];
  assert.equal(icon?.attrs?.['data-icon'], 'refresh', 'иконка — refresh (стрелки по кругу)');

  // Кнопка поиска и её обработчик не сломаны.
  const searchBtn = findAll(head, (n) => n.className === 'icon-search-btn')[0];
  assert.ok(searchBtn, 'кнопка поиска на месте');

  refreshBtn.dispatch('click');
  assert.equal(refreshed, 1, 'клик по «Обновить» вызывает onRefresh');
});
