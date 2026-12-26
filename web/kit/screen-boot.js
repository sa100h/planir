// Скрипт для iframe-экранов внутри живого UI-кита: подставляет заглушку
// TelegramWebviewProxy и открывает нужный экран (?kitScreen=...).
// Запускается только на локальном сервере `npm run kit`, в прод-сборку не входит.
(function initKitScreen() {
  if (!window.TelegramWebviewProxy) {
    window.TelegramWebviewProxy = { postEvent: () => {} };
  }
  const params = new URLSearchParams(window.location.search);
  const screen = params.get('kitScreen');
  if (!screen) return;

  let attempts = 0;
  const timer = setInterval(() => {
    attempts += 1;
    if (attempts > 100) {
      clearInterval(timer);
      return;
    }
    const app = window.plannir;
    if (!app) return;

    if (screen === 'list') {
      if (document.querySelector('.task-item')) clearInterval(timer);
      return;
    }
    if (screen === 'matrix') {
      const btn = document.querySelector('.v-btn[data-view="matrix"]');
      if (btn) {
        btn.click();
        clearInterval(timer);
      }
      return;
    }
    if (screen === 'create') {
      if (document.querySelector('.task-item')) {
        app.show('create');
        clearInterval(timer);
      }
      return;
    }
    if (screen === 'edit') {
      const card = document.querySelector('.task-item');
      if (card) {
        card.click();
        clearInterval(timer);
      }
      return;
    }
    if (screen === 'calendar' || screen === 'settings') {
      if (document.querySelector('.task-item')) {
        app.show(screen);
        clearInterval(timer);
      }
    }
  }, 50);
})();
