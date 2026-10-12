//! Статусы и приоритеты задач для интерфейса (P7-T2).
//!
//! Таблица переходов — **зеркало** `src/tasks/domain.rs::TaskStatus::can_move_to`.
//! Сервер отвечает 422 на недопустимый переход, поэтому кнопки строятся по этим
//! правилам, а совпадение с сервером проверяется на живом стенде (см. отчёт
//! `docs/tasks/P7-T2.md`, проверка «зеркало против сервера»).

/** Порядок статусов цепочки `backlog → todo → doing → done`. */
export const STATUS_ORDER = ['backlog', 'todo', 'doing', 'done', 'canceled'];

/** Подписи статусов для интерфейса. */
export const STATUS_LABELS = {
  backlog: 'Беклог',
  todo: 'К выполнению',
  doing: 'В работе',
  done: 'Выполнено',
  canceled: 'Отменено',
};

/** Позиция в цепочке; у `canceled` её нет (как в домене). */
const STATUS_RANK = { backlog: 0, todo: 1, doing: 2, done: 3 };

/**
 * Разрешён ли переход `from → to` (зеркало домена).
 *
 * @param {string} from текущий статус.
 * @param {string} to желаемый статус.
 * @returns {boolean}
 */
export function canMoveTo(from, to) {
  if (from === to) {
    return true;
  }
  if (['backlog', 'todo', 'doing'].includes(from) && to === 'canceled') {
    return true;
  }
  if (from === 'canceled' && to === 'backlog') {
    return true;
  }
  if (from === 'done' && to === 'todo') {
    return true;
  }
  const rankFrom = STATUS_RANK[from];
  const rankTo = STATUS_RANK[to];
  if (rankFrom === undefined || rankTo === undefined) {
    return false;
  }
  return rankTo > rankFrom;
}

/**
 * Кнопки смены статуса для задачи: только разрешённые переходы.
 *
 * @param {string} current текущий статус.
 * @returns {Array<{status: string, label: string}>}
 */
export function statusChoices(current) {
  return STATUS_ORDER.filter((status) => status !== current && canMoveTo(current, status)).map(
    (status) => ({ status, label: STATUS_LABELS[status] }),
  );
}

/// Приоритет 0 — наивысший, 3 — наинизший (`src/tasks/domain.rs`).
export const PRIORITY_LABELS = {
  0: 'срочный',
  1: 'обычный',
  2: 'ниже обычного',
  3: 'низкий',
};

/** Подпись приоритета (незнакомое значение показываем как есть — не прячем данные). */
export function priorityLabel(priority) {
  return PRIORITY_LABELS[priority] ?? `приоритет ${priority}`;
}
