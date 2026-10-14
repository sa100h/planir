// calendar_ui.js — Мок для отображения данных календаря.
// Этот компонент должен будет принимать полную схему событий.

export const CalendarView = ({ events }) => {
    // В продакшене здесь будет рендеринг и обработка событий.
    return el('div', { className: 'calendar-display' }, [
        el('p', { text: `Отображается ${events.length} событий.` })
    ]);
};

export const StatusIndicator = ({ status }) => {
    const classes = {
        'Ready': 'status-ok',
        'Syncing': 'status-in-progress',
        'Connecting': 'status-waiting',
        'error': 'status-error'
    }[status] || 'status-unknown';

    return el('div', { className: `status-indicator ${classes}` }, [`Состояние: ${status}`]);
};