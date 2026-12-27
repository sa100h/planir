// Живой UI-кит «Планир»: рендерит токены, компоненты из web/src и 6 живых экранов.
import { el } from '/src/components/dom.js';
import { createDock } from '/src/components/nav.js';
import { createTagsDropdown } from '/src/components/tags-dropdown.js';
import { createFilterChips } from '/src/components/filters.js';
import { createQuickAddSheet } from '/src/components/quick-add.js';

const COLOR_TOKENS = [
  ['--bg', 'bg'],
  ['--bg-secondary', 'bg-secondary'],
  ['--text', 'text'],
  ['--hint', 'hint'],
  ['--link', 'link'],
  ['--accent', 'accent'],
  ['--danger', 'danger'],
  ['--success', 'success'],
  ['--p0', 'p0'],
  ['--p1', 'p1'],
  ['--p2', 'p2'],
  ['--p3', 'p3'],
  ['--done', 'done'],
];

const SCREENS = [
  { id: 'list', title: '01-list · Список задач' },
  { id: 'matrix', title: '02-matrix · Матрица' },
  { id: 'create', title: '03-create · Создание задачи' },
  { id: 'edit', title: '04-edit · Редактирование задачи' },
  { id: 'calendar', title: '05-calendar · Календарь и CalDAV' },
  { id: 'settings', title: '06-settings · Настройки профиля' },
];

let currentTheme = 'dark';
let currentDensity = 'normal';

function applyBoardPrefs() {
  document.body.classList.toggle('theme-light', currentTheme === 'light');
  document.body.classList.toggle('compact', currentDensity === 'compact');

  document.querySelectorAll('[data-kit-theme]').forEach((btn) => {
    btn.classList.toggle('active', btn.dataset.kitTheme === currentTheme);
  });
  document.querySelectorAll('[data-kit-density]').forEach((btn) => {
    btn.classList.toggle('active', btn.dataset.kitDensity === currentDensity);
  });

  // Синхронизируем тему/плотность со всеми iframe экранов
  document.querySelectorAll('.kit-iframe').forEach((frame) => {
    try {
      const body = frame.contentDocument?.body;
      if (!body) return;
      body.classList.toggle('theme-light', currentTheme === 'light');
      body.classList.toggle('compact', currentDensity === 'compact');
    } catch {
      // iframe ещё грузится
    }
  });
  renderTokens();
}

function renderTokens() {
  const tokensRoot = document.querySelector('#kit-tokens');
  const cs = getComputedStyle(document.body);
  tokensRoot.replaceChildren(
    ...COLOR_TOKENS.map(([cssVar, label]) => {
      const val = cs.getPropertyValue(cssVar).trim();
      return el('div', {
        className: 'kit-token',
        children: [
          el('span', { className: 'kit-swatch', attrs: { style: `background: var(${cssVar})` } }),
          el('span', { className: 'kit-token-name', text: label }),
          el('code', { className: 'kit-token-var', text: `${cssVar} (${val || '—'})` }),
        ],
      });
    }),
  );

  const typeRoot = document.querySelector('#kit-typography');
  typeRoot.replaceChildren(
    el('div', {
      className: 'kit-type-item',
      children: [
        el('span', { className: 'kit-tag', text: 'Заголовок экрана · 20px / 600' }),
        el('div', { className: 'screen-title', text: 'Планир' }),
      ],
    }),
    el('div', {
      className: 'kit-type-item',
      children: [
        el('span', { className: 'kit-tag', text: 'Заголовок секции · 16px / 600' }),
        el('h3', { text: 'Настройки' }),
      ],
    }),
    el('div', {
      className: 'kit-type-item',
      children: [
        el('span', { className: 'kit-tag', text: 'Основной текст · 15px / 400' }),
        el('div', { text: 'Подготовить презентацию' }),
      ],
    }),
    el('div', {
      className: 'kit-type-item',
      children: [
        el('span', { className: 'kit-tag', text: 'Подпись поля · 12px / 600' }),
        el('span', { className: 'field-label', text: 'Срок' }),
      ],
    }),
  );
}

function taskPreviewCard(cls, title, due, chips = []) {
  return el('div', {
    className: `task-item ${cls}`,
    children: [
      el('div', {
        className: 'task-item-card',
        children: [
          el('div', {
            className: 'task-item-row',
            children: [
              el('span', { className: 'task-title', text: title }),
              due ? el('span', { className: 'task-due', text: due }) : null,
            ].filter(Boolean),
          }),
          chips.length
            ? el('div', {
                className: 'task-meta',
                children: chips.map((c) => el('span', { className: 'chip', text: c })),
              })
            : null,
        ].filter(Boolean),
      }),
    ],
  });
}

function renderComponents() {
  const root = document.querySelector('#kit-components');

  const buttonsCard = el('div', {
    className: 'kit-card',
    children: [
      el('h3', { text: 'Кнопки' }),
      el('div', {
        className: 'kit-col',
        children: [
          el('button', { className: 'button button-primary', text: 'Создать задачу', attrs: { type: 'button' } }),
          el('button', { className: 'button button-ghost', text: 'Отмена', attrs: { type: 'button' } }),
          el('button', { className: 'button button-danger', text: 'Удалить', attrs: { type: 'button' } }),
          el('button', {
            className: 'button button-primary',
            text: 'Сохраняю…',
            attrs: { type: 'button', disabled: 'disabled' },
          }),
        ],
      }),
    ],
  });

  const fieldsCard = el('div', {
    className: 'kit-card',
    children: [
      el('h3', { text: 'Поля ввода и состояния' }),
      el('div', {
        className: 'kit-col',
        children: [
          el('label', {
            className: 'field',
            children: [
              el('span', { className: 'field-label', text: 'Заголовок' }),
              el('input', { className: 'input', attrs: { type: 'text', placeholder: 'Что сделать' } }),
            ],
          }),
          el('label', {
            className: 'field',
            children: [
              el('span', { className: 'field-label', text: 'Срок' }),
              el('input', {
                className: 'input',
                attrs: { type: 'date', value: new Date().toISOString().slice(0, 10) },
              }),
            ],
          }),
          el('label', {
            className: 'field',
            children: [
              el('span', { className: 'field-label', text: 'Ошибка' }),
              el('input', {
                className: 'input kit-input-error',
                attrs: { type: 'text', value: 'Неверный срок' },
              }),
              el('span', { className: 'field-error', text: 'Дата начала не раньше срока.' }),
            ],
          }),
          el('label', {
            className: 'field field-inline',
            children: [
              el('input', { attrs: { type: 'checkbox', checked: '' } }),
              el('span', { text: 'Присылать уведомления о сроках' }),
            ],
          }),
          el('div', {
            className: 'field',
            children: [
              el('span', { className: 'field-label', text: 'Теги (выпадающее меню)' }),
              createTagsDropdown({
                categories: [
                  { id: 'c1', name: 'работа' },
                  { id: 'c2', name: 'релиз' },
                  { id: 'c3', name: 'дом' },
                  { id: 'c4', name: 'здоровье' },
                  { id: 'c5', name: 'финансы' },
                ],
                selected: ['работа', 'релиз'],
              }),
            ],
          }),
        ],
      }),
    ],
  });

  const cardsCard = el('div', {
    className: 'kit-card',
    children: [
      el('h3', { text: 'Карточки задач и чипы' }),
      el('div', {
        className: 'kit-col',
        children: [
          taskPreviewCard('task-item-p0', 'срочно + важно', '18:00 сегодня', ['работа', 'релиз']),
          taskPreviewCard('task-item-p1', 'не срочно + важно', '24 дек.'),
          taskPreviewCard('task-item-p2', 'срочно, не важно'),
          taskPreviewCard('task-item-done', 'Выполненная задача'),
        ],
      }),
    ],
  });

  const quickPreview = createQuickAddSheet({ onCreate: () => {} });
  quickPreview.root.classList.add('kit-quick-mask');
  const quickCard = el('div', {
    className: 'kit-card',
    children: [
      el('h3', { text: '0.7.10: секции, фильтры, быстрое создание' }),
      el('div', {
        className: 'kit-col',
        children: [
          createFilterChips({
            value: { filter: 'all', q: '', due: 'today', tag: '', sort: 'due' },
            tags: ['дом', 'работа', 'релиз'],
            onChange: () => {},
          }),
          el('div', { className: 'kit-sheet-preview kit-col', children: [quickPreview.root] }),
        ],
      }),
    ],
  });

  const dock = createDock({ view: 'list' });
  dock.root.classList.add('kit-dock-preview');

  const navCard = el('div', {
    className: 'kit-card',
    children: [
      el('h3', { text: 'Нижний док и шторка меню' }),
      el('div', {
        className: 'kit-col',
        children: [
          dock.root,
          el('div', {
            className: 'sheet kit-sheet-preview',
            children: [
              el('div', { className: 'sheet-bar' }),
              el('div', { className: 'sheet-title', text: 'Меню' }),
              el('button', { className: 'button button-ghost', text: 'Настройки', attrs: { type: 'button' } }),
              el('button', { className: 'button button-ghost', text: 'Календарь', attrs: { type: 'button' } }),
            ],
          }),
          el('div', {
            className: 'kit-tag',
            text: 'Радиусы: 10 / 9 / 8 · отступы: 4 · 8 · 12 · 16 · 24 · 32',
          }),
        ],
      }),
    ],
  });

  root.replaceChildren(buttonsCard, fieldsCard, cardsCard, navCard, quickCard);
}

function screenUrl(id) {
  const initData = `auth_date=${Math.floor(Date.now() / 1000)}&hash=kit&signature=kit`;
  return `/?tgWebAppPlatform=tdesktop&tgWebAppVersion=6.0&tgWebAppData=${encodeURIComponent(initData)}&kitScreen=${encodeURIComponent(id)}`;
}

function renderScreens() {
  const root = document.querySelector('#kit-screens');
  root.replaceChildren(
    ...SCREENS.map((s) => {
      const url = screenUrl(s.id);
      const iframe = el('iframe', {
        className: 'kit-iframe',
        attrs: { src: url, title: s.title, 'data-kit-screen': s.id },
      });
      iframe.addEventListener('load', () => {
        try {
          const win = iframe.contentWindow;
          if (!win) return;
          win.TelegramWebviewProxy = { postEvent: () => {} };
          const body = iframe.contentDocument?.body;
          if (body) {
            body.classList.toggle('theme-light', currentTheme === 'light');
            body.classList.toggle('compact', currentDensity === 'compact');
          }
        } catch {
          // ignore
        }
      });
      return el('div', {
        className: 'kit-artboard',
        children: [
          el('div', {
            className: 'kit-artboard-head',
            children: [
              el('span', { className: 'kit-artboard-title', text: s.title }),
              el('a', {
                className: 'kit-artboard-open',
                text: 'Открыть отдельно ↗',
                attrs: { href: url, target: '_blank', rel: 'noopener noreferrer' },
              }),
            ],
          }),
          iframe,
        ],
      });
    }),
  );
}

document.querySelectorAll('[data-kit-theme]').forEach((btn) => {
  btn.addEventListener('click', () => {
    currentTheme = btn.dataset.kitTheme;
    applyBoardPrefs();
  });
});

document.querySelectorAll('[data-kit-density]').forEach((btn) => {
  btn.addEventListener('click', () => {
    currentDensity = btn.dataset.kitDensity;
    applyBoardPrefs();
  });
});

renderTokens();
renderComponents();
renderScreens();
