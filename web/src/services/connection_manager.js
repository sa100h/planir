// connection_manager.js
// Минимальный мок для тестирования логики переключения состояний в календаре.

export class ConnectionManager {
    constructor() {
        this.listeners = [];
        this.status = 'disconnected';
    }

    /**
     * Подписывает слушателя на изменения статуса соединения.
     * @param {function(string): void} listener Callback, вызываемый при изменении статуса.
     */
    onStatusChange(listener) {
        this.listeners.push(listener);
    }

    /**
     * Внутренний метод для эмиссии нового статуса.
     * @param {string} newStatus - 'disconnected' | 'connecting' | 'connected'
     */
    _emitStatusChange(newStatus) {
        this.status = newStatus;
        this.listeners.forEach(listener => listener(newStatus));
    }

    /**
     * Симулирует попытку подключения и успешный переход к состоянию 'connected'.
     * В реальном приложении это инициирует сетевую работу.
     */
    async attemptConnect() {
        console.log("Attempting to establish connection...");
        this._emitStatusChange('connecting');
        // Имитация задержки и успеха
        setTimeout(() => {
            this._emitStatusChange('connected');
        }, 100); 
    }
}