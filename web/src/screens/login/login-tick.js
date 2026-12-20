//! Опрос статуса заявки на вход (0.6.6-5): один тик опроса — единица логики,
//! вынесенная из жизненного цикла заявки (`login-poll.js`).

import { classifyStatus } from './login-format.js';

/**
 * Создать тик опроса.
 *
 * @param {object} deps
 * @param {object} deps.state разделяемое состояние контроллера.
 * @param {object} deps.client клиент с `getPwaStatus`.
 * @param {() => number} deps.now часы.
 * @param {(token: string) => Promise<void>|void} deps.persist сохраняет токен.
 * @param {(payload: {token?: string}) => void} [deps.onApproved] после `approved`.
 * @param {() => void} deps.clearPendingRecord очистить сохранённую заявку.
 * @param {() => void} deps.notify оповестить подписчиков.
 * @param {(ms: number) => void} deps.schedule поставить опрос на таймер.
 * @param {() => boolean} deps.isDestroyed контроллер уничтожен.
 * @param {{ value: boolean }} deps.resuming флаг resume (общий со стартом).
 * @param {() => () => void} deps.getStart возвращает функцию старта новой заявки.
 */
export function createLoginTick({
  state,
  client,
  now,
  persist,
  onApproved = null,
  clearPendingRecord,
  notify,
  schedule,
  isDestroyed,
  resuming,
  getStart,
}) {
  async function tick() {
    if (isDestroyed() || state.phase !== 'pending') return;
    if (!state.requestId) {
      state.phase = 'error';
      state.message = 'Не удалось получить код.';
      clearPendingRecord();
      notify();
      return;
    }
    if (now() >= state.expiresAt) {
      state.phase = 'expired';
      state.message = 'Код устарел. Получить новый';
      clearPendingRecord();
      notify();
      if (resuming.value) {
        // 0.6.1-4: resume истёк — очистить и начать новую заявку.
        resuming.value = false;
        void getStart()();
      }
      return;
    }

    let data;
    try {
      data = await client.getPwaStatus(state.requestId);
    } catch (error) {
      // Сетевая ошибка опроса не должна ронять экран — пробуем ещё.
      if (isDestroyed()) return;
      state.phase = 'pending';
      state.message = 'Нет ответа сервера. Повтор…';
      notify();
      schedule(Math.max(state.pollMs, 1500));
      return;
    }
    if (isDestroyed()) return;

    const classified = classifyStatus(data?.status);
    if (classified.kind === 'approved') {
      const token = data?.token;
      if (token) {
        try {
          await persist(token);
        } catch {
          // localStorage недоступен — переход произойдёт через reload,
          // и пользователь по-прежнему попадёт в список задач.
        }
      }
      clearPendingRecord();
      state.phase = 'approved';
      state.message = classified.message;
      notify();
      try {
        onApproved?.({ token: token ?? null, requestId: state.requestId });
      } catch {
        // Подписчик не должен ронять контроллер.
      }
      return;
    }
    if (classified.kind === 'rejected' || classified.kind === 'expired' || classified.kind === 'stale') {
      clearPendingRecord();
      state.phase = classified.kind === 'stale' ? 'expired' : classified.kind;
      state.message = classified.message;
      notify();
      if (resuming.value) {
        // 0.6.1-4: resume показал терминальный статус — начать новую заявку.
        resuming.value = false;
        void getStart()();
      }
      return;
    }
    if (classified.kind === 'error') {
      clearPendingRecord();
      state.phase = 'error';
      state.message = classified.message;
      notify();
      return;
    }
    // pending — продолжаем опрос
    state.message = classified.message;
    notify();
    schedule(state.pollMs);
  }

  return tick;
}
