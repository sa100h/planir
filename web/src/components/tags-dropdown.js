//! Выпадающее мульти-меню тегов (категорий) для форм создания и редактирования.
//!
//! Обычный чекбокс-список при большом справочнике `GET /categories` растягивал
//! форму на несколько экранов. Этот компонент держит компактную кнопку-триггер
//! («Выберите теги» или «Выбрано: работа, дом») и раскрываемую панель с поиском/
//! списком чекбоксов — в едином стиле темы и с тач-таргетами ≥44px.

import { el } from './dom.js';
import { renderIcon } from './icons.js';

/** Привести список тегов к уникальному массиву непустых строк. */
export function normalizeSelectedTags(tags) {
  if (!Array.isArray(tags)) return [];
  const seen = new Set();
  const out = [];
  for (const tag of tags) {
    if (typeof tag !== 'string') continue;
    const name = tag.trim();
    if (!name || seen.has(name)) continue;
    seen.add(name);
    out.push(name);
  }
  return out;
}

/** Собрать отсортированный список имён из справочника и уже выбранных тегов. */
export function collectTagOptions(categories = [], selected = []) {
  const fromCatalog = new Set();
  for (const category of Array.isArray(categories) ? categories : []) {
    if (category && typeof category.name === 'string' && category.name.trim()) {
      fromCatalog.add(category.name.trim());
    }
  }
  const cleanSelected = normalizeSelectedTags(selected);
  const extra = cleanSelected.filter((name) => !fromCatalog.has(name));
  return [
    ...[...fromCatalog].sort((a, b) => a.localeCompare(b, 'ru')),
    ...extra.sort((a, b) => a.localeCompare(b, 'ru')),
  ];
}

/** Краткая подпись на кнопке закрытого меню. */
export function formatTagsSummary(selected = []) {
  const clean = normalizeSelectedTags(selected);
  if (clean.length === 0) return 'Выберите теги';
  if (clean.length <= 2) return clean.join(', ');
  return `${clean[0]}, ${clean[1]} +${clean.length - 2}`;
}

/**
 * Отфильтровать список тегов по поисковому запросу (подстрока без учёта регистра).
 * Пустой запрос возвращает весь исходный список.
 */
export function filterTagOptions(options = [], query = '') {
  const needle = String(query ?? '').trim().toLowerCase();
  if (!needle) return Array.isArray(options) ? [...options] : [];
  return (Array.isArray(options) ? options : []).filter((name) =>
    String(name).toLowerCase().includes(needle),
  );
}

/**
 * Создать выпадающее меню с чекбоксами тегов.
 *
 * @param {object} options
 * @param {Array<{id?: string, name: string}>} [options.categories] справочник GET /categories.
 * @param {string[]} [options.selected] уже выбранные теги.
 * @param {boolean} [options.initialOpen] открыть сразу (тесты / кит).
 * @param {(nextTags: string[]) => void} [options.onChange] колбэк при переключении галочки.
 * @param {(open: boolean) => void} [options.onToggle] колбэк при открытии/закрытии.
 * @param {string} [options.emptyText] текст при пустом справочнике.
 * @returns {HTMLElement}
 */
export function createTagsDropdown({
  categories = [],
  selected = [],
  initialOpen = false,
  onChange = null,
  onToggle = null,
  emptyText = 'В справочнике нет тегов',
} = {}) {
  let open = Boolean(initialOpen);
  let current = normalizeSelectedTags(selected);
  const options = collectTagOptions(categories, current);

  const summaryEl = el('span', {
    className: `tags-dropdown-summary${current.length === 0 ? ' is-placeholder' : ''}`,
    text: formatTagsSummary(current),
  });
  const countEl = el('span', {
    className: 'tags-dropdown-count',
    text: current.length > 0 ? String(current.length) : '',
  });
  if (current.length === 0 && countEl.style) {
    countEl.style.display = 'none';
  }
  const arrowEl = el('span', {
    className: 'tags-dropdown-arrow',
    attrs: { 'aria-hidden': 'true' },
    children: [renderIcon('chevron-down')],
  });

  const trigger = el('button', {
    className: 'tags-dropdown-trigger',
    attrs: {
      type: 'button',
      'aria-haspopup': 'true',
      'aria-expanded': open ? 'true' : 'false',
      'aria-label': 'Выбор тегов',
    },
    children: [
      summaryEl,
      el('span', { className: 'tags-dropdown-meta', children: [countEl, arrowEl] }),
    ],
  });

  const panel = el('div', {
    className: 'tags-dropdown-panel',
    attrs: { role: 'group', 'aria-label': 'Теги' },
  });
  if (!open && panel.style) {
    panel.style.display = 'none';
  }

  let query = '';
  let searchInput = null;
  let listHost = null;
  let emptySearchEl = null;
  const optionRows = [];

  function syncSummary() {
    summaryEl.textContent = formatTagsSummary(current);
    if (current.length === 0) {
      summaryEl.classList.add('is-placeholder');
      countEl.textContent = '';
      if (countEl.style) countEl.style.display = 'none';
    } else {
      summaryEl.classList.remove('is-placeholder');
      countEl.textContent = String(current.length);
      if (countEl.style) countEl.style.display = '';
    }
  }

  function applyFilter() {
    const visibleSet = new Set(filterTagOptions(options, query));
    let shown = 0;
    for (const row of optionRows) {
      const match = visibleSet.has(row.name);
      if (row.node.style) {
        row.node.style.display = match ? '' : 'none';
      }
      if (match) shown += 1;
    }
    if (emptySearchEl?.style) {
      emptySearchEl.style.display = shown === 0 ? '' : 'none';
    }
  }

  function setOpen(nextOpen) {
    const wasOpen = open;
    open = Boolean(nextOpen);
    root.classList.toggle('is-open', open);
    trigger.setAttribute('aria-expanded', open ? 'true' : 'false');
    if (panel.style) {
      panel.style.display = open ? '' : 'none';
    }
    if (open && !wasOpen) {
      bindDocumentListeners();
      // В прокручиваемых формах скроллим в видимую область всю панель целиком,
      // чтобы нижние пункты не обрезались прилипающей панелью действий.
      if (typeof panel.scrollIntoView === 'function') {
        queueMicrotask(() => {
          try { panel.scrollIntoView({ block: 'nearest' }); } catch { /* noop */ }
        });
      }
      // На длинных/непрокручиваемых карточках или в тестах скроллить лучше после раскладки.
      if (typeof searchInput?.focus === 'function' && typeof window !== 'undefined') {
        queueMicrotask(() => {
          try { searchInput.focus({ preventScroll: true }); } catch { /* noop */ }
        });
      }
    } else if (!open && wasOpen) {
      unbindDocumentListeners();
      if (query) {
        query = '';
        if (searchInput) searchInput.value = '';
        applyFilter();
      }
    }
    onToggle?.(open);
  }

  trigger.addEventListener('click', () => setOpen(!open));

  if (options.length === 0) {
    panel.append(el('span', { className: 'sheet-tags-empty', text: emptyText }));
  } else {
    searchInput = el('input', {
      className: 'tags-dropdown-search-input',
      attrs: {
        type: 'search',
        name: 'tagSearch',
        placeholder: 'Поиск по тегу…',
        'aria-label': 'Поиск по тегу',
        autocomplete: 'off',
      },
      on: {
        input: (event) => {
          query = event?.target?.value ?? searchInput.value ?? '';
          applyFilter();
        },
        keydown: (event) => {
          // Enter в строке поиска внутри form.screen не должен отправлять форму.
          if (event?.key === 'Enter') event.preventDefault?.();
        },
      },
    });
    const searchRow = el('div', {
      className: 'tags-dropdown-search',
      children: [searchInput],
    });
    listHost = el('div', { className: 'tags-dropdown-list' });
    emptySearchEl = el('span', {
      className: 'sheet-tags-empty tags-dropdown-no-match',
      text: 'Теги не найдены',
    });
    if (emptySearchEl.style) {
      emptySearchEl.style.display = 'none';
    }

    const selectedSet = new Set(current);
    for (const name of options) {
      const checkbox = el('input', {
        className: 'sheet-tag-checkbox',
        attrs: { type: 'checkbox', name: 'tags', value: name },
        on: {
          change: () => {
            const nextSet = new Set(current);
            if (checkbox.checked) nextSet.add(name);
            else nextSet.delete(name);
            current = [...nextSet];
            syncSummary();
            onChange?.([...current]);
          },
        },
      });
      checkbox.checked = selectedSet.has(name);
      const optionNode = el('label', {
        className: 'tags-dropdown-option',
        children: [checkbox, el('span', { className: 'tags-dropdown-option-name', text: name })],
      });
      optionRows.push({ name, node: optionNode });
      listHost.append(optionNode);
    }
    listHost.append(emptySearchEl);
    panel.append(searchRow, listHost);
  }

  const root = el('div', {
    className: `tags-dropdown${open ? ' is-open' : ''}`,
    children: [trigger, panel],
  });

  // Закрытие при клике/тапе вне выпадающего меню и по Escape. Слушатели живут
  // только пока панель открыта: каждая перерисовка формы создаёт новый экземпляр
  // компонента, и вечные document-слушатели копились бы за долгую сессию.
  const onOutside = (event) => {
    if (typeof root.contains === 'function' && !root.contains(event?.target)) {
      setOpen(false);
    }
  };
  const onKeydown = (event) => {
    if (event?.key === 'Escape') {
      setOpen(false);
      if (typeof trigger.focus === 'function') trigger.focus();
    }
  };
  function bindDocumentListeners() {
    if (typeof document === 'undefined' || typeof document.addEventListener !== 'function') return;
    document.addEventListener('pointerdown', onOutside);
    document.addEventListener('keydown', onKeydown);
  }
  function unbindDocumentListeners() {
    if (typeof document === 'undefined' || typeof document.removeEventListener !== 'function') return;
    document.removeEventListener('pointerdown', onOutside);
    document.removeEventListener('keydown', onKeydown);
  }
  if (open) bindDocumentListeners();

  return root;
}
