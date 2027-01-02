// web/src/components/app-shell.js — оболочка Mini App (0.6.6-4).
//
// Вынесено из tma.js: сборка оболочки/навигации/меню. index/tma.js остаётся
// контроллером запуска: initTelegram, диагностика, выбор путей.
//
// Все эффекты (localStorage, DOM, глобалы) — через инъекцию состояний и
// callback-ов; экраны не знают друг о друге, переходы — через `show()`.

import { el, mount } from './dom.js';
import { createDock } from './nav.js';
import { createMenuSheet } from './menu-sheet.js';
import { createQuickAddSheet } from './quick-add.js';
import { attachAddGesture } from './add-gesture.js';
import { createBacklogScreen, VIEW_IDS } from '../screens/backlog/index.js';
import { createCreateScreen } from '../screens/create/index.js';
import { createVoiceScreen } from '../screens/voice/index.js';
import { createCalendarScreen } from '../screens/calendar/index.js';
import { createSettingsScreen } from '../screens/settings/index.js';
import { createFeedbackScreen } from '../screens/feedback/index.js';
import { createFeedbackListScreen } from '../screens/feedback/list.js';
import { createActionBuffer } from '../screens/feedback/logic.js';
import { createSyncBadge } from './sync-badge.js';
import { createSyncRunner } from '../offline/sync.js';
import { conflictAction } from './conflict.js';
import { networkGuard, NETWORK_GUARD_SCREENS } from './network-guard.js';
import { clearDeviceToken } from '../lib/device-token.js';
import { clearPendingLogin } from '../lib/pending-login.js';

export const THEME_KEY = 'plannir.theme';
export const VIEW_KEY = 'plannir.view';

/** Сопоставить id вида док-переключателя с id экрана для автозаполнения «Где». */
export function screenIdFromView(view) {
  if (view === 'matrix') return 'matrix';
  if (view === 'cal') return 'calendar';
  if (view === 'gantt' || view === 'list') return 'backlog';
  return 'backlog';
}

/** Прочитать сохранённую тему (или `null`, если пользователь ничего не выбрал). */
export function loadSavedTheme() {
  try {
    return globalThis.localStorage?.getItem(THEME_KEY) ?? null;
  } catch {
    return null;
  }
}

/** Прочитать сохранённую тему/вид. Вне localStorage (SSR, старые вкладки) — дефолты. */
export function loadPrefs() {
  try {
    return {
      theme: globalThis.localStorage?.getItem(THEME_KEY) ?? 'dark',
      view: globalThis.localStorage?.getItem(VIEW_KEY) ?? 'list',
    };
  } catch {
    return { theme: 'dark', view: 'list' };
  }
}

export function savePref(key, value) {
  try {
    globalThis.localStorage?.setItem(key, value);
  } catch {
    // Хранилище недоступно (приватный режим) — тема/вид просто не сохраняются.
  }
}

/** Применить тему к body (класс `theme-light`) и сохранить её. */
export function applyTheme(mode) {
  if (typeof document === 'undefined' || !document.body) return;
  document.body.classList.remove('theme-light', 'compact');
  if (mode === 'light') document.body.classList.add('theme-light');
  if (mode === 'compact') document.body.classList.add('compact');
  savePref(THEME_KEY, mode);
}

export function isValidView(id) {
  // Единый источник правды — VIEW_IDS из экрана «Задачи» (nav.js лишь рисует кнопки).
  return VIEW_IDS.includes(id);
}


/**
 * Построить все экраны оболочки — вынесено из createAppShell (задача P-05).
 *
 * @param {object} args
 * @param {object} args.client клиент API.
 * @param {object} args.dataLayer read-through слой данных.
 * @param {object} args.offlineStore офлайн-хранилище.
 * @param {object} args.outbox очередь действий.
 * @param {boolean} args.isStandalone standalone (PWA).
 * @param {string} args.view сохранённый вид (уже валидирован).
 * @param {object} args.actionBuffer буфер последних действий (общий для экранов).
 * @param {HTMLElement} args.body контейнер body оболочки.
 * @param {() => void} args.show переход по экрану (hoisted в createAppShell).
 * @param {() => object|null} args.getDeferredPrompt задержанное beforeinstallprompt.
 */
function createScreens({ client, dataLayer, offlineStore, outbox, isStandalone, view, actionBuffer, body, show, getDeferredPrompt, getTheme, viewRef }) {
  return {
    backlog: createBacklogScreen({
      client,
      data: dataLayer,
      container: body,
      outbox,
      offlineStore,
      view,
    }),
    // После создания задачи показываем список: он и есть ответ на «что
    // получилось» (и обновление тянет свежие данные).
    create: createCreateScreen({ client, data: dataLayer, container: body, outbox, onCreated: () => show('backlog') }),
    voice: createVoiceScreen({ client, container: body, onApproved: () => show('backlog') }),
    calendar: createCalendarScreen({ client, data: dataLayer, container: body }),
    settings: createSettingsScreen({
      client,
      data: dataLayer,
      container: body,
      onFeedback: () => show('feedback-list'),
      standalone: isStandalone,
      getDeferredPrompt,
      onLogout: async () => {
        clearDeviceToken();
        // 0.6.1-4: выход — заявка на вход тоже не нужна.
        clearPendingLogin();
        try {
          void offlineStore?.clear?.();
        } catch {
          // Очистка кэша — best effort.
        }
        if (typeof window !== 'undefined' && typeof window.location?.reload === 'function') {
          window.location.reload();
        }
      },
    }),
    feedback: createFeedbackScreen({
      client,
      mountNode: body,
      getCurrentScreen: () => screenIdFromView(viewRef?.() ?? view),
      currentRoute: () => `#${screenIdFromView(viewRef?.() ?? view)}`,
      getTheme: () => getTheme?.(),
      getViewport: () => ({
        w: globalThis.innerWidth ?? 0,
        h: globalThis.innerHeight ?? 0,
        dpr: globalThis.devicePixelRatio ?? 1,
      }),
      recentActions: actionBuffer,
      onBack: () => show('feedback-list'),
      onShowList: () => show('feedback-list'),
    }),
    'feedback-list': createFeedbackListScreen({
      client,
      mountNode: body,
      onBack: () => show('backlog'),
      onNew: () => show('feedback'),
    }),
  };
}

/**
 * Построить и смонтировать оболочку: док, меню-лист, жесты, бейдж синхронизации.
 *
 * @param {object} options
 * @param {object} options.client клиент API (для экранов).
 * @param {object} options.dataLayer read-through слой данных (0.6.0-3).
 * @param {object} options.offlineStore офлайн-хранилище (0.6.0-3).
 * @param {object} options.outbox очередь действий (ТЗ §5.4).
 * @param {boolean} options.isStandalone standalone (PWA).
 * @param {string} options.mode 'telegram' | 'standalone'.
 * @param {() => void} [options.onBack] ?
 * @returns {{show: Function, screens: object, actionBuffer: object,
 *   get view(): string, get screen(): object}}
 */
export function createAppShell({ client, dataLayer, offlineStore, outbox, isStandalone, mode, refs = null }) {
  const app = document.querySelector('#app');
  if (!app) {
    return null;
  }

  const { view: savedView } = loadPrefs();
  const savedTheme = loadSavedTheme();
  const prefersDark = globalThis.matchMedia?.('(prefers-color-scheme: dark)')?.matches;
  let currentTheme = savedTheme ?? (mode === 'standalone' ? (prefersDark === false ? 'light' : 'dark') : 'dark');
  applyTheme(currentTheme);
  let view = isValidView(savedView) ? savedView : 'list';

  // Буфер последних 5 действий (§4) — общий для экрана обратной связи
  // и оболочки; оболочка пишет переходы, сам экран — свои действия.
  const actionBuffer = createActionBuffer(5);

  // Кнопка установки PWA (card t_5fcec58f): Chromium/Android генерирует
  // beforeinstallprompt, который оболочка перехватывает, а экран настроек
  // вызывает prompt() по кнопке. iOS событие не отдаёт — там подсказка
  // Share → Add to Home Screen (см. settings/index.js).
  let deferredInstallPrompt = null;
  if (typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
    window.addEventListener('beforeinstallprompt', (event) => {
      if (event && typeof event.preventDefault === 'function') {
        event.preventDefault();
      }
      deferredInstallPrompt = event;
    });
    window.addEventListener('appinstalled', () => {
      deferredInstallPrompt = null;
    });
  }

  const body = el('div', { className: 'shell-body' });
  const screens = createScreens({
    client,
    dataLayer,
    offlineStore,
    outbox,
    isStandalone,
    view,
    actionBuffer,
    body,
    show: (id) => show(id),
    getDeferredPrompt: () => deferredInstallPrompt,
    getTheme: () => currentTheme,
    viewRef: () => view,
  });

  // Листь — по одному на сессию: onClose и переходы в экраны закрывают его.
  let sheet = null;
  let quickSheet = null;
  function closeSheet() {
    if (sheet) {
      sheet.close();
      sheet = null;
    }
    if (quickSheet) {
      quickSheet.close();
      quickSheet = null;
    }
  }

  // «Подробнее…» → фокус на поле Title полной формы (ревью 0.7.10, п.1).
  // Форма монтируется асинхронно (`mount()` рендерит после prefill), поэтому
  // ждём появления поля с ограничением по времени; stub-DOM focus не имеет.
  function focusCreateTitle(attempt = 0) {
    const focus = (node) => {
      if (!node || typeof node.focus !== 'function') return false;
      node.focus();
      return true;
    };
    const found = body.querySelector?.('form.screen input[name="title"]');
    if (focus(found) || attempt >= 10) return;
    setTimeout(() => focusCreateTitle(attempt + 1), 50);
  }

  // Быстрое создание задачи по «+» (0.7.10): лист с заголовком и сроком.
  function openQuickAdd() {
    closeSheet();
    const created = createQuickAddSheet({
      // Фокус при закрытии — на кнопку «+» в доке (ревью 0.7.10, п.1).
      returnFocus: dock.root.querySelector('[data-role="add"]'),
      onCreate: async (payload) => {
        const created = await client.post('/tasks', payload);
        // Офлайн-кэш: быстросозданная задача — в кэш (0.7.17), чтобы при
        // холодном старте она не пропала из кэша до первого ответного запроса.
        dataLayer?.putTask?.(created);
        quickSheet = null;
        if (currentScreenId === 'backlog') {
          await screens.backlog?.reload();
        } else {
          await show('backlog');
        }
      },
      onMore: (draft) => {
        // Лист закроет show() → closeSheet(); сначала открываем форму с предзаполнением.
        screens.create?.prefill?.({ title: draft.title, dueDate: draft.dueDate });
        show('create');
        // «Подробнее…» — фокус получает поле Title полной формы (ревью 0.7.10, п.1):
        // форма монтируется асинхронно, поэтому ждём появления поля.
        focusCreateTitle();
      },
      onClose: () => {
        quickSheet = null;
      },
    });
    quickSheet = created;
    document.body.append(created.root);
    created.focus?.();
  }

  function openMenuSheet() {
    closeSheet();
    const created = createMenuSheet({
      theme: currentTheme,
      onTheme: (mode) => {
        currentTheme = mode;
        applyTheme(mode);
      },
      onProfile: () => {
        closeSheet();
        show('settings');
      },
      onEmail: () => {
        closeSheet();
        show('calendar');
      },
      onFeedback: () => {
        closeSheet();
        show('feedback-list');
      },
      onClose: () => {
        sheet = null;
      },
    });
    sheet = created;
    document.body.append(created.root);
  }

  // R6: жесты кнопки «+» (тап / удержание 🎙 + пульс / свайп вверх 🔒).
  // Сперва пробный док, затем жесты — док нужна ссылка на жесты, а
  // жесты — ссылка на док (переключение режима «Отмена»).
  let gesture = null;
  const dock = createDock({
    view,
    onMenu: () => openMenuSheet(),
    onSelectView: (id) => {
      view = id;
      savePref(VIEW_KEY, id);
      dock.refresh(id);
      const backlog = screens.backlog;
      if (currentScreenId === 'backlog') {
        // Уже на backlog: переключить вид внутри экрана (no-op, если вид прежний).
        backlog?.setView?.(id);
        return;
      }
      // Экран backlog не активен (например, «Настройки»): синхронизируем вид
      // внутри экрана, если он отличается, затем показываем его — он отрисуется
      // с актуальным state.view.
      if (backlog && backlog.view !== id) {
        backlog.setView?.(id);
      }
      show('backlog').catch(() => {});
    },
    // Кнопка «+» открывается жестом (onText → show('create')), а НЕ через
    // dock-onAdd: нативный click по кнопке после записи/отмены открывать
    // экран не должен (регресс 0.4.3).
    onCancel: () => gesture?.cancel(),
  });

  const addButton = dock.root.querySelector('[data-role="add"]');
  if (addButton) {
    gesture = attachAddGesture(addButton, {
      onText: () => openQuickAdd(),
      onVoiceRecorded: (result) => screens.voice.feedRecording(result),
      onUnsupported: () => show('voice'),
      onStateChange: (state) => dock.setRecording(state !== 'idle'),
    });
  }

  // ── Оффлайн-бейдж и FIFO-синхронизация (ТЗ §5.4–5.5) ───────────────
  const syncBadge = createSyncBadge();
  const syncRunner = createSyncRunner({
    store: offlineStore,
    api: client,
    isOnline: () => (typeof navigator === 'undefined' || navigator.onLine !== false),
    onBadge: (state) => syncBadge.set(state),
    onConflict: async (conflict) => {
      const choice = await conflictAction({
        title: 'Задача изменилась на сервере',
        text: `Локальное изменение не применено — сервер уже отдал «${conflict.title}». Как поступить?`,
        serverUpdatedAt: conflict.serverUpdatedAt,
      });
      return choice; // 'keep-mine' | 'accept-server' | 'cancel'
    },
    onTaskSynced: async () => {
      // Свежая копия из кэша — перечитать список, показывая новые данные.
      try {
        await screens.backlog?.reload();
      } catch {
        // перезагрузка списка — best effort
      }
    },
  });
  if (refs && typeof refs === 'object') refs.syncRunner = syncRunner;
  syncRunner.start({ poll: true });
  void syncRunner.process();

  // «Нужна сеть»: экраны, требующие сети, показывают заглушку, а не экран
  // (ТЗ §5.4). При возврате сети — вернуться к нему.
  let currentScreenId = null;
  const onlineListener = () => {
    if (currentScreenId && NETWORK_GUARD_SCREENS.has(currentScreenId)) {
      show(currentScreenId).catch(() => {});
    }
  };
  if (typeof globalThis.addEventListener === 'function') {
    globalThis.addEventListener('online', onlineListener);
  }

  const shell = el('div', { className: 'shell', children: [syncBadge.root, body, dock.root] });
  mount(app, shell);

  // Standalone (PWA, §4.3): системный «Назад»/popstate — в «Список задач».
  // В Telegram — существующее поведение, не перехватываем.
  if (mode === 'standalone' && typeof window !== 'undefined' && typeof window.history?.pushState === 'function') {
    window.history.pushState({ plannir: 'standalone' }, '', window.location?.href ?? '/');
    window.addEventListener('popstate', () => {
      show('backlog').catch(() => {});
    });
  }

  async function show(id) {
    closeSheet();
    currentScreenId = id;
    actionBuffer.push(`nav:${id}`);
    const active = screens[id] ?? screens.backlog;
    if (NETWORK_GUARD_SCREENS.has(id) && typeof navigator !== 'undefined' && navigator.onLine === false) {
      // Экраны, требующие сети (голос, вложения, обратная связь, календарь,
      // профиль): «Нужна сеть» вместо экрана (ТЗ §5.4).
      const guard = networkGuard({ onRetry: () => show(id) });
      body.replaceChildren(guard.root);
      return;
    }
    await active.mount();
  }

  return {
    show,
    screens,
    actionBuffer,
    get view() { return view; },
    get screen() { return screens.backlog; },
  };
}
