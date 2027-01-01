// Правила формы создания задачи (P7-T3).
//
// Зеркало домена `src/tasks/domain.rs`: те же пределы, что проверяет сервер, —
// чтобы человек видел причину сразу, а не после круга до сервера. Сервер остаётся
// источником истины: его отказ (422 с картой «поле → причина») показывается рядом
// с полями.

/** Длина заголовка: 3..=512 символов (`TITLE_MIN_LEN`/`TITLE_MAX_LEN`). */
export const TITLE_MIN_LEN = 3;
export const TITLE_MAX_LEN = 512;

/** Описание: ≤10 000 символов (`DESCRIPTION_MAX_LEN`). */
export const DESCRIPTION_MAX_LEN = 10_000;

/** Теги: ≤20 штук по ≤50 символов (`TAGS_MAX_COUNT`/`TAG_MAX_LEN`). */
export const TAGS_MAX_COUNT = 20;
export const TAG_MAX_LEN = 50;

/** Приоритет: 0..=3, по умолчанию 1 (`PRIORITY_MIN`/`PRIORITY_MAX`/`DEFAULT_PRIORITY`). */
export const PRIORITY_MIN = 0;
export const PRIORITY_MAX = 3;
export const DEFAULT_PRIORITY = 1;

/** Окно срока: не раньше суток назад и не дальше 3650 суток вперёд. */
export const DUE_AT_PAST_HOURS = 24;
export const DUE_AT_FUTURE_DAYS = 3_650;

/**
 * Разобрать строку тегов в список.
 *
 * Разделители — запятая и пробел (человек пишет «работа, дом» или «работа дом»),
 * пустые куски и дубликаты выбрасываются: сервер ждёт список без повторов.
 *
 * @param {string} raw строка из поля ввода.
 * @returns {string[]}
 */
export function parseTags(raw) {
  const parts = String(raw ?? '')
    .split(/[,\s]+/)
    .map((tag) => tag.trim())
    .filter((tag) => tag.length > 0);
  return [...new Set(parts)];
}

/**
 * Проверить форму и собрать тело `POST /api/v1/tasks`.
 *
 * @param {object} value поля формы (`title`, `description`, `dueAt`, `startAt`,
 *   `priority`, `tags`) и `dueTime` (`HH:MM`, пусто — срок без времени,
 *   0.3.0-1).
 * @param {Date} [now] момент проверки (для окна срока).
 * @returns {{errors: Record<string, string>, payload: object|null, valid: boolean}}
 */
export function validateForm(value, now = new Date()) {
  const errors = {};
  const title = String(value.title ?? '').trim();
  if (title.length < TITLE_MIN_LEN) {
    errors.title = `Заголовок короче ${TITLE_MIN_LEN} символов.`;
  } else if (title.length > TITLE_MAX_LEN) {
    errors.title = `Заголовок длиннее ${TITLE_MAX_LEN} символов.`;
  }

  const description = String(value.description ?? '').trim();
  if (description.length > DESCRIPTION_MAX_LEN) {
    errors.description = `Описание длиннее ${DESCRIPTION_MAX_LEN} символов.`;
  }

  const priority = Number(value.priority ?? DEFAULT_PRIORITY);
  if (!Number.isInteger(priority) || priority < PRIORITY_MIN || priority > PRIORITY_MAX) {
    errors.priority = `Приоритет — целое от ${PRIORITY_MIN} до ${PRIORITY_MAX}.`;
  }

  const tags = Array.isArray(value.tags) ? value.tags : parseTags(value.tags);
  if (tags.length > TAGS_MAX_COUNT) {
    errors.tags = `Не больше ${TAGS_MAX_COUNT} тегов.`;
  } else if (tags.some((tag) => tag.length > TAG_MAX_LEN)) {
    errors.tags = `Тег длиннее ${TAG_MAX_LEN} символов.`;
  }

  let dueAt = null;
  if (value.dueAt) {
    const parsed = value.dueAt instanceof Date ? value.dueAt : new Date(value.dueAt);
    if (Number.isNaN(parsed.getTime())) {
      errors.dueAt = 'Срок не разобран: укажите дату и время.';
    } else if (parsed.getTime() < now.getTime() - DUE_AT_PAST_HOURS * 3_600_000) {
      errors.dueAt = `Срок раньше чем ${DUE_AT_PAST_HOURS} ч назад.`;
    } else if (parsed.getTime() > now.getTime() + DUE_AT_FUTURE_DAYS * 86_400_000) {
      errors.dueAt = `Срок дальше чем ${DUE_AT_FUTURE_DAYS} суток вперёд.`;
    } else {
      dueAt = parsed;
    }
  }

  let startAt = null;
  if (value.startAt) {
    if (value.startAt instanceof Date) {
      startAt = value.startAt;
    } else {
      // Сырая строка из <input type="date"> (YYYY-MM-DD) → локальная дата;
      // время начала (если задано) — из value.startTime (0.8.0).
      const parts = String(value.startAt)
        .split('-')
        .map((part) => Number.parseInt(part, 10));
      if (parts.length !== 3 || parts.some((part) => Number.isNaN(part))) {
        errors.startAt = 'Дата начала не разобрана: укажите дату.';
      } else {
        const startTimeRaw = String(value.startTime ?? '').trim();
        const [sh, sm] = startTimeRaw ? startTimeRaw.split(':').map((part) => Number.parseInt(part, 10)) : [0, 0];
        startAt = new Date(
          parts[0], parts[1] - 1, parts[2],
          Number.isNaN(sh) ? 0 : sh,
          Number.isNaN(sm) ? 0 : sm,
          0, 0,
        );
        if (Number.isNaN(startAt.getTime())) {
          errors.startAt = 'Дата начала не разобрана: укажите дату.';
          startAt = null;
        }
      }
    }
    if (startAt && Number.isNaN(startAt.getTime())) {
      errors.startAt = 'Дата начала не разобрана: укажите дату.';
      startAt = null;
    }
    if (startAt && dueAt && startAt.getTime() > dueAt.getTime()) {
      errors.startAt = 'Дата начала позже срока.';
    }
  }

  if (Object.keys(errors).length > 0) {
    return { errors, payload: null, valid: false };
  }

  // Пустые поля не отправляем совсем: сервер подставит дефолты ТЗ, а `null`
  // в `description` означал бы «снять значение» — семантика `PUT`, не `POST`.
  const payload = { title };
  if (description) {
    payload.description = description;
  }
  if (dueAt) {
    payload.dueAt = dueAt.toISOString();
    // Дата без времени — срок без времени (0.3.0-1): UI покажет его без
    // времени, а не как «00:00» вместе с временем.
    payload.dueHasTime = Boolean(String(value.dueTime ?? '').trim());
  }
  if (startAt) {
    payload.startAt = startAt.toISOString();
    payload.startHasTime = Boolean(String(value.startTime ?? '').trim());
  }
  payload.priority = priority;
  if (tags.length > 0) {
    payload.tags = tags;
  }
  return { errors: {}, payload, valid: true };
}

/**
 * Собрать `Date` из полей `<input type=date>` и `<input type=time>` (местное время).
 *
 * Пусто в дате — срока нет; пусто во времени — 12:00? Нет: 09:00 по умолчанию не
 * выдумываем, берём начало дня. Человек может поправить время отдельно.
 *
 * @param {string} date `YYYY-MM-DD`.
 * @param {string} time `HH:MM`.
 * @returns {Date|null}
 */
export function composeDueAt(date, time) {
  if (!date) {
    return null;
  }
  const [hours, minutes] = (time || '00:00').split(':').map((part) => Number.parseInt(part, 10));
  const parts = date.split('-').map((part) => Number.parseInt(part, 10));
  if (parts.length !== 3 || parts.some((part) => Number.isNaN(part))) {
    return null;
  }
  return new Date(
    parts[0],
    parts[1] - 1,
    parts[2],
    Number.isNaN(hours) ? 0 : hours,
    Number.isNaN(minutes) ? 0 : minutes,
    0,
    0,
  );
}
