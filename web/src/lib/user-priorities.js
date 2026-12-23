//! «Свои приоритеты» — чистая логика и хранение настроек категорий приоритетов.
//!
//! Пользователь задаёт две категории (по умолчанию «срочно»/«важно») с названием и
//! отрицательным названием каждой. Настройки сохраняются локально (localStorage)
//! и применяются к матрице Эйзенхауэра: заголовки квадрантов строятся из двух
//! категорий (logic.js `matrixQuadrants`), раскладка задач — по существующей
//! маппингу priority 0..3.
//!
//! Чистые функции без DOM: проверяются юнит-тестами (`web/test/user-priorities.test.js`).

/** Ключ localStorage для настроек пользовательских приоритетов. */
export const STORAGE_KEY = 'plannir.userPriorities';

/** Максимальная длина названия / отрицательного названия (как в схеме БД). */
export const MAX_NAME_LEN = 40;

/** Дефолтные категории «срочно»/«важно» (сид миграции, §3 ТЗ). */
export const DEFAULT_PRIORITIES = [
  { position: 0, name: 'срочно', negativeName: 'не срочно', isActive: true },
  { position: 1, name: 'важно', negativeName: 'не важно', isActive: true },
];

/** Событие, диспатчаемое при смене настроек приоритетов (для перестроения матрицы). */
export const PRIORITIES_CHANGED_EVENT = 'plannir:user-priorities-changed';

/** Уведомить экраны о смене категорий приоритетов. Безопасно, если окружение не поддерживает события. */
function notifyPrioritiesChanged() {
  try {
    if (typeof globalThis.CustomEvent === 'function' && typeof globalThis.dispatchEvent === 'function') {
      globalThis.dispatchEvent(new globalThis.CustomEvent(PRIORITIES_CHANGED_EVENT));
    }
  } catch {
    // Глобальные события не обязаны существовать в тестовом окружении.
  }
}

/** Взять хранилище: переданное явно или глобальный localStorage (если доступен). */
function defaultStorage() {
  try {
    return globalThis.localStorage ?? null;
  } catch {
    return null;
  }
}

/** Нормализовать одну категорию: trim + проверка. */
function normalizeCategory(raw, position) {
  if (!raw || typeof raw !== 'object') {
    return null;
  }
  return {
    position,
    name: String(raw.name ?? '').trim(),
    negativeName: String(raw.negativeName ?? '').trim(),
    isActive: raw.isActive !== false,
  };
}

/**
 * Валидация двух категорий (позиции 0 и 1).
 *
 * @param {Array|null} input массив из двух объектов {name, negativeName, isActive?}.
 * @returns {{ok: true, priorities: Array} | {ok: false, errors: Object<string, string>}}
 *   errors — по полю: '0.name', '0.negativeName', '1.name', '1.negativeName',
 *   '0.negativeName' == '1.name' и т.п.
 */
export function validatePriorities(input) {
  const errors = {};
  const cats = [normalizeCategory(input?.[0], 0), normalizeCategory(input?.[1], 1)];

  for (let i = 0; i < cats.length; i += 1) {
    const cat = cats[i];
    const position = i;
    if (!cat) {
      errors[`${position}`] = 'Некорректные данные категории.';
      continue;
    }
    cat.position = position;
    const key = (field) => `${position}.${field}`;
    if (!cat.name) {
      errors[key('name')] = 'Название не может быть пустым.';
    } else if (cat.name.length > MAX_NAME_LEN) {
      errors[key('name')] = `Название не длиннее ${MAX_NAME_LEN} символов.`;
    }
    if (!cat.negativeName) {
      errors[key('negativeName')] = 'Отрицательное название не может быть пустым.';
    } else if (cat.negativeName.length > MAX_NAME_LEN) {
      errors[key('negativeName')] = `Отрицательное название не длиннее ${MAX_NAME_LEN} символов.`;
    }
  }

  const validCats = cats.filter((c) => c && c.name && c.negativeName &&
    c.name.length <= MAX_NAME_LEN && c.negativeName.length <= MAX_NAME_LEN);

  // Дубликаты значений между любыми полями категорий (регистронезависимо).
  const seen = new Map();
  for (const cat of validCats) {
    for (const field of ['name', 'negativeName']) {
      const key = cat[field].toLowerCase();
      if (seen.has(key)) {
        const conflictKey = `${cat.position}.${field}`;
        errors[conflictKey] = `Значение «${cat[field]}» уже использовано.`;
      } else {
        seen.set(key, { cat, field, value: cat[field] });
      }
    }
  }

  if (Object.keys(errors).length > 0) {
    return { ok: false, errors };
  }
  return { ok: true, priorities: validCats };
}

/**
 * Загрузить настройки из хранилища. Невалидные/отсутствующие значения → дефолты.
 *
 * @param {object|null} storage хранилище с getItem (localStorage или её заглушка).
 * @returns {Array} две категории с полями position/name/negativeName/isActive.
 */
export function loadUserPriorities(storage = defaultStorage()) {
  const fallback = DEFAULT_PRIORITIES.map((c) => ({ ...c }));
  if (!storage || typeof storage.getItem !== 'function') {
    return fallback;
  }
  let raw = null;
  try {
    raw = storage.getItem(STORAGE_KEY);
  } catch {
    return fallback;
  }
  if (!raw) {
    return fallback;
  }
  let parsed = null;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return fallback;
  }
  const validated = validatePriorities(parsed);
  if (!validated.ok) {
    return fallback;
  }
  return validated.priorities;
}

/**
 * Сохранить категории. Валидация — та же, что в UI.
 *
 * @param {object|null} storage
 * @param {Array} priorities две категории.
 * @returns {{ok: boolean, priorities?: Array, errors?: Object, message?: string}}
 */
export function saveUserPriorities(storage, priorities) {
  // Вызов с одним аргументом: массив категорий без явного хранилища.
  if (Array.isArray(storage) && priorities === undefined) {
    priorities = storage;
    storage = defaultStorage();
  }
  const validated = validatePriorities(priorities);
  if (!validated.ok) {
    return { ok: false, errors: validated.errors, message: 'Проверьте поля: названия непустые и уникальные.' };
  }
  if (!storage || typeof storage.setItem !== 'function') {
    return { ok: false, message: 'Хранилище недоступно — настройки не сохранены.' };
  }
  try {
    storage.setItem(STORAGE_KEY, JSON.stringify(validated.priorities));
  } catch {
    return { ok: false, message: 'Хранилище недоступно — настройки не сохранены.' };
  }
  notifyPrioritiesChanged();
  return { ok: true, priorities: validated.priorities };
}

/** Сброс к дефолтам (срочно/важно). */
export function resetUserPriorities(storage) {
  if (storage === undefined) {
    storage = defaultStorage();
  }
  return saveUserPriorities(storage, DEFAULT_PRIORITIES);
}

/**
 * Итоговые категории приоритетов для отображения (0.7.4).
 *
 * Источники, по убыванию приоритета:
 *   1. сохранённые пользователем в localStorage — фронт пишет настройки
 *      только туда (бэкенд-запись пока не реализована);
 *   2. категории из бэкенда (GET /api/v1/priorities, 0.7.3) — сид/резерв;
 *   3. дефолты «срочно»/«важно».
 *
 * @param {Array|null} backendList список категорий из бэкенда (или null).
 * @param {object|null} storage хранилище (по умолчанию глобальный localStorage).
 * @returns {Array} две категории с полями position/name/negativeName/isActive.
 */
export function resolvePriorities(backendList, storage = defaultStorage()) {
  let local = null;
  try {
    const raw = storage?.getItem?.(STORAGE_KEY);
    if (raw) {
      const validated = validatePriorities(JSON.parse(raw));
      if (validated.ok) {
        local = validated.priorities;
      }
    }
  } catch {
    local = null;
  }
  if (local) {
    return local;
  }
  const backend = Array.isArray(backendList) ? backendList : [];
  const normalized = backend
    .map((cat, index) => normalizeCategory(cat, Number.isInteger(cat?.position) ? cat.position : index))
    .filter((cat) => cat && cat.name && cat.negativeName);
  if (normalized.length === 2) {
    return normalized;
  }
  return DEFAULT_PRIORITIES.map((cat) => ({ ...cat }));
}
