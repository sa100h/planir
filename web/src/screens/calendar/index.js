// web/src/screens/calendar/index.js
// Этот файл теперь управляет состоянием календаря, включая подключение.

import { el, mount } from '../../components/dom.js';
import { ConnectionManager } from '../../services/connection_manager.js';
import { SyncAction } from '../../actions/sync_action.js';
import {
  // Импорты, специфичные для календаря:
  CalendarView, // Компонент для отображения событий
  StatusIndicator, // Индикатор подключения
} from '../../components/calendar_ui.js'; 

/**
 * @param {object} options
 * @param {{ client: { api: Function, connection: ConnectionManager } }} options.client клиентский объект с API и менеджером соединения.
 * @param {HTMLElement} options.container узел для отрисовки.
 * @returns {{ mount: () => Promise<void>, reset: () => void }}
 */
export function createCalendarScreen({ client, container }) {
  const { api, connection } = client;
  
  // Состояние, специфичное для календаря:
  let state = {
    uiState: 'initializing', // 'initializing', 'syncing', 'ready', 'error'
    isLoading: true,
    lastSyncTime: null,
    // Добавляем сюда данные, полученные после синхронизации
    calendarData: [], 
    // ... другие поля состояния
  };

  /** Перерисовывает экран на основе текущего состояния. */
  const render = () => {
    const content;
    if (state.uiState === 'initializing' || state.uiState === 'syncing') {
      content = el('div', { className: 'loading-overlay' }, [
        el('h2', { className: 'screen-title' }),
        StatusIndicator({ status: state.uiState === 'syncing' ? 'Syncing' : 'Connecting' }),
        el('p', { className: 'status-hint', text: 'Устанавливаю соединение и синхронизирую данные...' })
      ]);
    } else if (state.uiState === 'ready') {
      content = el('div', { className: 'calendar-view' }, [
        el('h2', { className: 'screen-title', text: 'Ваш Календарь' }),
        StatusIndicator({ status: 'Ready' }),
        CalendarView({ events: state.calendarData })
      ]);
    } else { // 'error'
      content = el('div', { className: 'error-screen' }, [
        el('h2', { className: 'screen-title' }),
        el('p', { className: 'error-message', text: 'Произошла ошибка соединения или получения данных.' }),
        // Кнопка для попытки снова
      ]);
    }
    mount(container, content);
  };

  /** Обработчик, вызываемый менеджером соединения при изменении статуса. */
  const handleConnectionUpdate = (newStatus) => {
    state.uiState = newStatus;
    if (newStatus === 'ready') {
      // После успешного подключения, инициируем синхронизацию
      api.fetchCalendarData().then(data => {
        state.calendarData = data;
        state.lastSyncTime = new Date().toISOString();
        state.uiState = 'ready';
        render();
      }).catch(err => {
        console.error("Failed to fetch calendar data:", err);
        state.uiState = 'error';
        render();
      });
    } else {
      render();
    }
  };
  
  /** Инициализация: подписываемся на изменения статуса. */
  const initialize = async () => {
    // Подписка на события от ConnectionManager
    connection.onStatusChange(handleConnectionUpdate);
    state.isLoading = false;
    render();
  };

  // Мы предполагаем, что mount запускает инициализацию.
  const mount = async () => {
    await initialize();
  };
  
  const reset = () => {
    // Очистка подписок и сброс состояния
    state = { uiState: 'initializing', isLoading: true, lastSyncTime: null, calendarData: [] };
    render();
  };

  return { mount, reset };
}