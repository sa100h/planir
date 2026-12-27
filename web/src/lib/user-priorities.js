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
  const cat = {
    position,
    name: String(raw.name ?? '').trim(),
    negativeName: String(raw.negativeName ?? '').trim(),
    isActive: raw.isActive !== false,
  };
  if (typeof raw.id === 'string' && raw.id.trim()) {
    cat.id = raw.id.trim();
  }
  return cat;
}

/**
 * Приоритет 0..3 из значений осей. Принимает {a, b} или {0, 1}:
 * a=true,b=true → 0; a=false,b=true → 1; a=true,b=false → 2; a=false,b=false → 3.
 * Неизвестное значение — null.
 */
export function priorityFromAxes(axis) {
  if (!axis || typeof axis !== 'object') {
    return null;
  }
  const a = axis.a ?? axis[0];
  const b = axis.b ?? axis[1];
  if (typeof a !== 'boolean' || typeof b !== 'boolean') {
    return null;
  }
  if (a && b) return 0;
  if (!a && b) return 1;
  if (a && !b) return 2;
  return 3;
}

/**
 * Значения осей из приоритета 0..3. Неизвестное значение — null.
 * Возвращает {a, b} (совпадает с LEGACY_AXIS / миграцией 0.7.3).
 */
export function axesFromPriority(priority) {
  const p = Number(priority);
  if (!Number.isInteger(p)) {
    return null;
  }
  switch (p) {
    case 0: return { a: true, b: true };
    case 1: return { a: false, b: true };
    case 2: return { a: true, b: false };
    case 3: return { a: false, b: false };
    default: return null;
  }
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
 * Приоритеты для матрицы/карточек/фильтров — локальные настройки пользователя
 * (две оси, position 0 и 1). Пустой массив/невалидные данные → дефолты.
 *
 * @param {object|null} storage хранилище с getItem (localStorage или заглушка).
 * @returns {Array} две категории с полями position/name/negativeName/isActive.
 */
export function prioritiesForMatrix(storage = defaultStorage()) {
  return loadUserPriorities(storage);
}
