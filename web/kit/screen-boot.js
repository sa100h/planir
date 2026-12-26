// Скрипт для iframe-экранов внутри живого UI-кита: подставляет заглушку
// TelegramWebviewProxy и открывает нужный экран (?kitScreen=...).
// Запускается только на локальном сервере `npm run kit`, в прод-сборку не входит.
(function initKitScreen() {
  if (!window.TelegramWebviewProxy) {
    window.TelegramWebviewProxy = { postEvent: () => {} };
  }
  const screen = new URLSearchParams(window.location.search).get('kitScreen');
  if (!screen) return;

  const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  async function waitFor(check, timeout = 15000, step = 50) {
    const started = Date.now();
    while (Date.now() - started < timeout) {
      const value = check();
      if (value) return value;
      await sleep(step);
    }
    return null;
  }

  // Пока оболочка делает первичный `show('backlog')`, вызов `show(...)` из кита
  // может обогнать его (и поздний mount списка перетрёт экран). Поэтому переход
  // повторяем, пока нужный узел экрана не отрисуется.
  async function ensure(marker, action) {
    for (let attempt = 0; attempt < 12; attempt += 1) {
      await action();
      const found = await waitFor(() => document.querySelector(marker), 1500, 50);
      if (found) return true;
    }
    return false;
  }

  async function openScreen() {
    const app = await waitFor(() =>
      window.plannir && typeof window.plannir.show === 'function' && window.plannir.screens?.backlog
        ? window.plannir
        : null,
    );
    if (!app) return;
    const backlog = app.screens.backlog;
    const setView = (view) => {
      try {
        backlog?.setView?.(view);
      } catch {
        // экран списка не готов — следующий проход повторит
      }
    };

    if (screen === 'list') {
      await ensure('.task-item, .empty-block, .state-hint', async () => {
        setView('list');
        await app.show('backlog');
      });
      return;
    }
    if (screen === 'matrix') {
      await ensure('.matrix, .matrix-cta, .q-empty', async () => {
        setView('matrix');
        await app.show('backlog');
      });
      return;
    }
    if (screen === 'create') {
      await ensure('.button-primary', () => app.show('create'));
      return;
    }
    if (screen === 'edit') {
      await ensure('.edit-screen', async () => {
        if (!document.querySelector('.edit-screen')) {
          setView('list');
          await app.show('backlog');
          const card = await waitFor(() => document.querySelector('.task-item'), 1500, 50);
          if (card) card.click();
        }
      });
      return;
    }
    if (screen === 'calendar') {
      await ensure('.connection-form', () => app.show('calendar'));
      return;
    }
    if (screen === 'settings') {
      await ensure('.priority-actions', () => app.show('settings'));
    }
  }

  openScreen().catch(() => {});
})();
