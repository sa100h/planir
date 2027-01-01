// Живой UI-кит «Планир»: рендерит токены, компоненты из web/src и 6 живых экранов.
// 0.7.11: добавлены карточки превью undo-тоста, матрицы и календаря (8 карточек компонентов).
import { el } from '/src/components/dom.js';
import { createDock } from '/src/components/nav.js';
import { createTagsDropdown } from '/src/components/tags-dropdown.js';
import { createFilterChips } from '/src/components/filters.js';
import { createQuickAddSheet } from '/src/components/quick-add.js';
import { showUndoToast } from '/src/components/undo-toast.js';
import { createMonthPickerSheet } from '/src/components/month-picker-sheet.js';
import { createTaskMenuSheet } from '/src/components/task-menu-sheet.js';
import { calendarView } from '/src/screens/backlog/calendar-view.js';
import { matrixView } from '/src/screens/backlog/matrix-view.js';
import { defaultFilters } from '/src/components/filters.js';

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
                children: chips.map((c) => {
                  let chipClass = 'chip';
                  if (c.startsWith('↻')) chipClass = 'chip chip-recurrence';
                  else if (c.startsWith('☑')) chipClass = 'chip chip-subtasks';
                  else if (c.startsWith('#')) chipClass = 'chip chip-tag';
                  return el('span', { className: chipClass, text: c });
                }),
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

  const swipeCard = buildUndoToastCard();
  const matrixCard = buildMatrixCard();
  const calendarCard = buildCalendarCard();
  const recurrenceCard = buildRecurrenceCard();
  const checklistCard = buildChecklistCard();
  const accessCard = buildCalendarAccessCard();

  root.replaceChildren(
    buttonsCard, fieldsCard, cardsCard, navCard, quickCard,
    swipeCard, matrixCard, calendarCard,
    recurrenceCard, checklistCard, accessCard,
  );
}

/* ---------------------------------------------------------------------------
 * 0.7.11: превью свайпов, матрицы и календаря.
 * ------------------------------------------------------------------------- */

/** Мок-задачи для превью 0.7.11 (детерминированные, относительно «сегодня»). */
function kitMockTasks() {
  const now = new Date();
  const iso = (days, hour = 12) => {
    const d = new Date(now.getFullYear(), now.getMonth(), now.getDate() + days, hour, 0, 0);
    const pad = (n) => String(n).padStart(2, '0');
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(hour)}:00:00`;
  };
  return [
    { id: 'kit-1', title: 'Свайп вправо: выполнено', status: 'active', priority: 0, dueAt: iso(0, 18), dueHasTime: true, startAt: iso(0, 9), startHasTime: true, tags: ['kit'] },
    { id: 'kit-2', title: 'Свайп влево: меню действий', status: 'active', priority: 1, dueAt: iso(0), dueHasTime: false, tags: ['kit'] },
    { id: 'kit-3', title: 'Перетащить в квадрант', status: 'active', priority: 0, dueAt: iso(1), dueHasTime: false, tags: ['kit', 'матрица'] },
  ];
}

const KIT_PRIORITIES = [
  { position: 0, name: 'срочно', negativeName: 'не срочно', isActive: true },
  { position: 1, name: 'важно', negativeName: 'не важно', isActive: true },
];

/**
 * Превью undo-тоста (живой `undo-toast.js`): «Задача выполнена» + «Вернуть».
 * Тост рендерится статически внутри карточки (ms=0 — без автоскрытия),
 * чтобы доска не мигала тостом каждые 5 секунд.
 */
function buildUndoToastCard() {
  const host = el('div', { className: 'kit-toast-preview', attrs: { 'data-kit-undo-host': 'true' } });
  // showUndoToast append'ит в document.body; для превью нужен статичный узел —
  // строим тот же DOM вручную из реальных классов компонента.
  const toast = el('div', {
    className: 'undo-toast',
    attrs: { role: 'status', 'aria-live': 'polite', 'data-kit-undo-static': 'true' },
    children: [
      el('span', { className: 'undo-toast-text', text: 'Задача выполнена' }),
      el('button', {
        className: 'undo-toast-btn',
        text: 'Вернуть',
        attrs: { type: 'button', 'aria-label': 'Вернуть' },
        on: {
          click: () => {
            // Демонстрация: показываем тост ещё раз (живой показ через showUndoToast).
            showUndoToast({ text: 'Задача выполнена (демо)', onUndo: () => {}, ms: 1500 });
          },
        },
      }),
      el('button', {
        className: 'undo-toast-close',
        text: '×',
        attrs: { type: 'button', 'aria-label': 'Закрыть' },
        on: { click: () => toast.remove() },
      }),
    ],
  });
  host.append(toast);
  // И сразу показываем живой тост на 1.5 с — чтобы было видно реальное поведение.
  showUndoToast({ text: 'Задача выполнена', onUndo: () => {}, ms: 1500 });

  return el('div', {
    className: 'kit-card',
    attrs: { 'data-kit-card': 'undo-toast' },
    children: [
      el('h3', { text: '0.7.11: undo-тост (свайп вправо / кнопка)' }),
      el('div', {
        className: 'kit-col',
        children: [
          host,
          el('div', {
            className: 'kit-tag',
            text: 'Право ≥ ⅓ ширины — выполнено + тост «Вернуть» (5 с, один активный); влево — меню «Перенести на завтра» / «Выполнено»; < порога — отмена.',
          }),
        ],
      }),
    ],
  });
}

/** Превью меню действий задачи (свайп влево): «Перенести на завтра» / «Выполнено». */
function buildTaskMenuCard() {
  const menu = createTaskMenuSheet({
    task: kitMockTasks()[1],
    onEdit: () => {},
    onPriority: () => {},
    onTomorrow: () => {},
    onDone: () => {},
    onDelete: () => {},
    onClose: () => {},
    priorities: KIT_PRIORITIES,
  });
  menu.root.classList.add('kit-quick-mask');

  return el('div', {
    className: 'kit-card',
    attrs: { 'data-kit-card': 'task-menu' },
    children: [
      el('h3', { text: '0.7.11: меню действий (свайп влево / «⇄»)' }),
      el('div', {
        className: 'kit-col',
        children: [
          el('div', { className: 'kit-sheet-preview kit-col', children: [menu.root] }),
          el('div', {
            className: 'kit-tag',
            text: 'В свайпе влево и в кнопке «⇄» на карточке матрицы — одинаковое меню: квадранты, «Перенести на завтра», «Выполнено».',
          }),
        ],
      }),
    ],
  });
}

/** Превью матрицы: квадрант-цель с подсветкой (data-drop-target) + карточка в drag-состоянии. */
function buildMatrixCard() {
  const tasks = kitMockTasks();
  const state = { tasks, filters: defaultFilters() };
  // matrixView возвращает HTMLElement (см. JSDoc @returns {HTMLElement}).
  const matrixEl = matrixView(state, {
    onOpen: () => {},
    onDragAction: () => {},
    onMoveTo: () => {},
    priorities: KIT_PRIORITIES,
  });

  // Подсветка квадранта-цели: атрибут, который ставит drag-overlay.js при drag.
  const targetQuad = matrixEl.querySelector('.quad[data-quad="0"]');
  targetQuad?.setAttribute('data-drop-target', 'true');
  // Карточка в drag-состоянии: класс, который даёт attachTaskDrag.
  const dragItem = matrixEl.querySelector('.quad[data-quad="0"] .q-item');
  dragItem?.classList.add('q-item-dragging');

  const preview = el('div', {
    className: 'kit-matrix-preview',
    children: [matrixEl],
  });

  return el('div', {
    className: 'kit-card',
    attrs: { 'data-kit-card': 'matrix' },
    children: [
      el('h3', { text: '0.7.11: матрица — подсветка цели и undo' }),
      el('div', {
        className: 'kit-col',
        children: [
          preview,
          el('div', {
            className: 'kit-tag',
            text: 'Долгое нажатие → перетаскивание: квадрант-цель получает data-drop-target (контур accent); после переноса — undo-тост «Приоритет изменён». Перестановка внутри квадранта не реализована: API порядок не хранит (известное ограничение).',
          }),
        ],
      }),
    ],
  });
}

/** Превью календаря: «Месяц/Неделя», шторка месяца/года, «Сегодня». */
function buildCalendarCard() {
  const now = new Date();
  const tasks = kitMockTasks();
  const pad = (n) => String(n).padStart(2, '0');
  const todayIso = `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;

  const calState = {
    tasks,
    filters: defaultFilters(),
    calYear: now.getFullYear(),
    calMonth: now.getMonth(),
    calDay: todayIso,
    calendarView: 'month',
  };

  const busySlots = [
    { id: 'b-1', startsAt: `${todayIso}T10:00:00`, endsAt: `${todayIso}T11:30:00`, isAllDay: false, summary: 'Созвон с командой' },
    { id: 'b-2', startsAt: `${todayIso}T14:00:00`, endsAt: `${todayIso}T15:00:00`, isAllDay: false, summary: 'Ревью релиза' },
    { id: 'b-3', startsAt: `${todayIso}T00:00:00`, endsAt: `${todayIso}T00:00:00`, isAllDay: true, summary: 'Отпуск' },
  ];

  const calEl = calendarView(calState, {
    onOpen: () => {},
    onSelectDay: () => {},
    onMonthChange: () => {},
    onCalendarView: () => {},
    onMonthPicker: () => {},
    now,
    priorities: KIT_PRIORITIES,
    busySlots,
  });
  calEl.classList.add('kit-calendar-preview');

  // Шторка месяца/года — реальный компонент, внутри .kit-sheet-preview.
  const picker = createMonthPickerSheet({
    year: now.getFullYear(),
    month: now.getMonth(),
    onConfirm: () => {},
    onClose: () => {},
  });

  const pickerHost = el('div', {
    className: 'kit-sheet-preview kit-col',
    attrs: { 'data-kit-month-picker': 'true' },
    children: [picker.root],
  });

  return el('div', {
    className: 'kit-card',
    attrs: { 'data-kit-card': 'calendar' },
    children: [
      el('h3', { text: '0.7.11: календарь — «Месяц/Неделя» + шторка месяца/года' }),
      el('div', {
        className: 'kit-col',
        children: [
          calEl,
          pickerHost,
          el('div', {
            className: 'kit-tag',
            text: 'Заголовок месяца — кнопка: открывает шторку (сегменты «Месяц/Год», сетки, «Сегодня»). Недельный вид — локальные дни без UTC-сдвига. prefers-reduced-motion — мгновенно.',
          }),
        ],
      }),
    ],
  });
}

/* ── 0.8.0: превью повтора, чек-листа и прав календаря ───────────────────── */

/** Превью: бейджи повтора и счётчика подзадач в карточке задачи. */
function buildRecurrenceCard() {
  return el('div', {
    className: 'kit-card',
    attrs: { 'data-kit-card': 'recurrence' },
    children: [
      el('h3', { text: '0.8.0: повтор и счётчик подзадач в карточке' }),
      el('div', {
        className: 'kit-col',
        children: [
          taskPreviewCard('task-item-p1', 'Созвон с командой', 'сегодня 11:00', ['↻ по пн/ср/пт', '☑ 1/3', '#работа']),
          taskPreviewCard('task-item-p0', 'Зарядка', 'сегодня', ['↻ каждый день', '☑ 0/2']),
          el('div', {
            className: 'kit-tag',
            text: 'Бейдж «↻ …» — правило повтора; «☑ done/total» — подзадачи. Оба появляются из subtaskCounts/recurrenceRule и пропадают без них.',
          }),
        ],
      }),
    ],
  });
}

/** Превью: чек-лист в редактировании задачи. */
function buildChecklistCard() {
  const rows = [
    { id: 's-1', title: 'Собрать метрики', isDone: true },
    { id: 's-2', title: 'Написать текст слайдов', isDone: false },
    { id: 's-3', title: 'Проверить с дизайном', isDone: false },
  ];
  const list = el('ul', {
    className: 'subtask-list',
    children: rows.map((sub, index) => {
      const checkbox = el('input', {
        className: 'sheet-checkbox subtask-checkbox',
        attrs: { type: 'checkbox', 'aria-label': sub.title },
      });
      checkbox.checked = sub.isDone;
      return el('li', {
        className: `subtask-item${sub.isDone ? ' subtask-done' : ''}`,
        children: [
          el('label', { className: 'subtask-label', children: [checkbox, el('span', { className: 'subtask-title', text: sub.title })] }),
          el('div', {
            className: 'subtask-actions',
            children: [
              el('button', { className: 'subtask-icon-btn', text: '↑', attrs: { type: 'button', 'aria-label': 'Выше', disabled: index === 0 ? 'disabled' : null } }),
              el('button', { className: 'subtask-icon-btn', text: '↓', attrs: { type: 'button', 'aria-label': 'Ниже', disabled: index === rows.length - 1 ? 'disabled' : null } }),
              el('button', { className: 'subtask-icon-btn subtask-remove', text: '×', attrs: { type: 'button', 'aria-label': 'Удалить шаг' } }),
            ],
          }),
        ],
      });
    }),
  });

  return el('div', {
    className: 'kit-card',
    attrs: { 'data-kit-card': 'checklist' },
    children: [
      el('h3', { text: '0.8.0: чек-лист в редактировании' }),
      el('div', {
        className: 'kit-col',
        children: [
          el('div', {
            className: 'checklist-head',
            children: [
              el('span', { className: 'sheet-field-label', text: 'Чек-лист' }),
              el('span', { className: 'chip chip-subtasks', text: '☑ 1/3' }),
            ],
          }),
          list,
          el('div', {
            className: 'subtask-add-row',
            children: [
              el('input', { className: 'sheet-input subtask-add-input', attrs: { type: 'text', placeholder: 'Новый шаг', 'aria-label': 'Новый шаг' } }),
              el('button', { className: 'button button-ghost subtask-add-btn', text: '+', attrs: { type: 'button', 'aria-label': 'Добавить шаг' } }),
            ],
          }),
          el('div', { className: 'kit-tag', text: 'Офлайн: карточка не открывалась онлайн — показывается счётчик ☑ и подпись «список шагов загрузится при появлении сети».', attrs: { 'data-kit-offline-hint': 'true' } }),
        ],
      }),
    ],
  });
}

/** Превью: права доступа календаря и блоки занятости. */
function buildCalendarAccessCard() {
  const modes = [
    { id: 'read', label: 'Только чтение занятости', hint: 'Планир не меняет и не удаляет события в этом календаре.' },
    { id: 'write', label: 'Только запись задач', hint: 'Задачи пишутся в календарь; занятость не читается.' },
    { id: 'read_write', label: 'Чтение и запись', hint: 'Занятость читается, задачи пишутся.' },
  ];
  const radios = modes.map((item) => {
    const radio = el('input', {
      className: 'access-mode-radio',
      attrs: { type: 'radio', name: 'kit-access', value: item.id },
    });
    radio.checked = item.id === 'read_write';
    return el('label', {
      className: `access-mode-option${item.id === 'read_write' ? ' active' : ''}`,
      children: [
        radio,
        el('span', {
          className: 'access-mode-text',
          children: [
            el('span', { className: 'access-mode-title', text: item.label }),
            el('span', { className: 'access-mode-hint', text: item.hint }),
          ],
        }),
      ],
    });
  });

  return el('div', {
    className: 'kit-card',
    attrs: { 'data-kit-card': 'access' },
    children: [
      el('h3', { text: '0.8.0: права календаря и «Занято: …»' }),
      el('div', {
        className: 'kit-col',
        children: [
          el('div', {
            className: 'access-mode-field',
            attrs: { role: 'radiogroup', 'aria-label': 'Права доступа к календарю' },
            children: [el('span', { className: 'field-label', text: 'Права доступа' }), ...radios],
          }),
          el('ul', {
            className: 'cal-busy-list',
            children: [
              el('li', { className: 'cal-busy-item', text: 'Занято: Созвон с командой' }),
              el('li', { className: 'cal-busy-item', text: 'Занято: Ревью релиза' }),
            ],
          }),
          el('div', {
            className: 'kit-tag',
            text: 'Пользователь выбирает права сам: read — только чтение занятости, write — только запись задач, read_write — оба. Названия встреч — только владельцу (textContent, без innerHTML).',
          }),
        ],
      }),
    ],
  });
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
