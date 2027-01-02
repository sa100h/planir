// web/src/offline/data.js — read-through кэш над API (0.6.0-3, ТЗ §5.3).
//
// Один слой чтения данных для экранов:
//   - `loadTasks`      — кэш → сеть; при ошибке сети — кэш + `offline: true`;
//   - `loadCategories` — кэш → сеть; при ошибке сети — кэш + `offline: true`;
//   - `loadPriorities` — кэш → сеть; при ошибке сети — кэш + `offline: true`;
//   - `loadProfile`    — кэш → сеть; при ошибке сети — кэш + `offline: true`;
//   - `loadCalendars`  — напрямую через клиент (сетевая сущность);
//
// merge по `id`: сеть перезаписывает кэш, локальные `_pending` задачи не
// затираются. Все сетевые ошибки не падают — возвращается кэш и признак.

import { mergeTasks } from './store.js';

/**
 * @param {{ api: object, store?: object|null, onWarning?: (msg: string) => void }} options
 *   api — клиент (api.js) с методами get/post/listCalendars/getMe/updateMe/...;
 *   store — офлайн-хранилище (offline/store.js) или null (деградация).
 */
export function createDataLayer({ api, store = null, onWarning = null }) {
  if (!api) {
    throw new Error('createDataLayer: нужен клиент api (web/src/api.js)');
  }

  function warn(message) {
    if (typeof onWarning === 'function') {
      try {
        onWarning(message);
      } catch {
        /* хук не должен ронять слой */
      }
    }
  }

  async function readTasks() {
    if (!store) return [];
    try {
      return await store.readAll('tasks');
    } catch {
      return [];
    }
  }

  async function readCategories() {
    if (!store) return [];
    try {
      return await store.readAll('categories');
    } catch {
      return [];
    }
  }

  async function readProfile() {
    if (!store) return null;
    try {
      const rows = await store.readAll('profile');
      const me = rows.find((row) => row && row.id === 'me');
      return me ? { ...me } : null;
    } catch {
      return null;
    }
  }

  async function saveTasks(fresh) {
    if (!store) return;
    try {
      const existing = await readTasks();
      const merged = mergeTasks(existing, fresh);
      await store.putAll('tasks', merged);
    } catch (error) {
      warn(`кэш задач — ${error?.message ?? error}`);
    }
  }

  /**
   * Заменить содержимое кэша задач свежими данными (replace, не merge).
   * Для reset-ответа сети: задачи, удалённые/закрытые на сервере,
   * пропадают из кэша. (0.7.17)
   *
   * `store.clear()` в offline/store.js стирает ВСЕ хранилища (включая
   * outbox и meta), поэтому здесь чистим только `tasks` через putAll
   * поверх свежего списка — старые записи затираются, а outbox цел.
   */
  async function replaceTasks(fresh) {
    if (!store) return;
    try {
      const list = Array.isArray(fresh) ? fresh : [];
      // putAll затирает записи по keyPath id; записи, которых нет в fresh,
      // остаются в кэше — их удаляем точечно ниже.
      await store.putAll('tasks', list);
      // Удалить записи задач, которых нет в свежем ответе.
      const existing = await readTasks();
      const freshIds = new Set(list.map((t) => t?.id).filter((id) => id != null));
      for (const task of existing) {
        if (task?.id != null && !freshIds.has(task.id)) {
          await store.delete('tasks', task.id);
        }
      }
    } catch (error) {
      warn(`кэш задач (replace) — ${error?.message ?? error}`);
    }
  }

  /** Записать одну задачу в кэш (после create). (0.7.17) */
  async function putTask(task) {
    if (!store || !task) return;
    try {
      await store.put('tasks', task);
    } catch {
      // Кэш не критичен для приложения.
    }
  }

  /** Удалить задачу из кэша (после remove). (0.7.17) */
  async function deleteTask(taskId) {
    if (!store || !taskId) return;
    try {
      await store.delete('tasks', taskId);
    } catch {
      // Кэш не критичен для приложения.
    }
  }

  async function saveCategories(fresh) {
    if (!store) return;
    try {
      const byId = new Map((await readCategories()).map((c) => [c.id, c]));
      for (const c of Array.isArray(fresh) ? fresh : []) {
        if (c && c.id != null) byId.set(c.id, c);
      }
      await store.putAll('categories', [...byId.values()]);
    } catch (error) {
      warn(`кэш категорий — ${error?.message ?? error}`);
    }
  }

  async function readPriorities() {
    if (!store) return [];
    try {
      return await store.readAll('priorities');
    } catch {
      return [];
    }
  }

  async function savePriorities(fresh) {
    if (!store) return;
    try {
      const existing = await readPriorities();
      const byId = new Map((existing || []).map((c) => [c.id, c]));
      for (const c of Array.isArray(fresh) ? fresh : []) {
        if (c && c.id != null) byId.set(c.id, c);
      }
      await store.putAll('priorities', [...byId.values()]);
    } catch (error) {
      warn(`кэш приоритетов — ${error?.message ?? error}`);
    }
  }

  async function saveProfile(profile) {
    if (!store || !profile || typeof profile !== 'object') return;
    try {
      const record = { id: 'me', ...profile };
      await store.put('profile', record);
    } catch (error) {
      warn(`кэш профиля — ${error?.message ?? error}`);
    }
  }

  /**
   * Загрузить задачи с read-through кэшем.
   *
   * @param {{ query?: object, reset?: boolean, onCache?: (snapshot: { tasks: Array }) => void }} [options]
   *   query — параметры запроса (filter, search, limit, cursor);
   *   reset — true для первой страницы/полного обновления, false для пагинации;
   *   onCache — вызывается синхронно до сетевого запроса с кэшированным
   *     снапшотом (только для reset); затем кэш обновляется сетью.
   * @returns {Promise<{ tasks: Array, hasMore: boolean, cursor: string|null, offline: boolean, error?: unknown }>}
   */
  async function loadTasks({ query = {}, reset = true, onCache = null } = {}) {
    const cursor = query?.cursor ?? null;
    const cached = cursor ? [] : await readTasks();
    const snapshot = cursor ? [] : cached;

    if (reset && onCache && snapshot.length > 0) {
      try {
        onCache({ tasks: snapshot });
      } catch {
        /* хук не должен ронять загрузку */
      }
    }

    try {
      const page = await api.get('/tasks', { query });
      const fresh = Array.isArray(page?.tasks) ? page.tasks : [];
      if (reset) {
        // Reset-ответ сети: заменить кэш (задачи, удалённые/закрытые на
        // сервере, пропадают). При load-more (reset:false) — merge. (0.7.17)
        await replaceTasks(fresh);
      } else {
        await saveTasks(fresh);
      }
      return {
        tasks: fresh,
        hasMore: Boolean(page?.hasMore),
        cursor: page?.cursor ?? null,
        offline: false,
      };
    } catch (error) {
      if (reset && snapshot.length > 0) {
        return { tasks: snapshot, hasMore: false, cursor: null, offline: true, error };
      }
      throw error;
    }
  }

  /**
   * Загрузить категории с read-through кэшем.
   *
   * @param {{ onCache?: (snapshot: { categories: Array }) => void }} [options]
   * @returns {Promise<{ categories: Array, offline: boolean, error?: unknown }>}
   */
  async function loadCategories({ onCache = null } = {}) {
    const cached = await readCategories();
    if (onCache && cached.length > 0) {
      try {
        onCache({ categories: cached });
      } catch {
        /* хук не должен ронять загрузку */
      }
    }
    try {
      const data = await api.get('/categories');
      const fresh = Array.isArray(data?.categories) ? data.categories : Array.isArray(data) ? data : [];
      await saveCategories(fresh);
      return { categories: fresh, offline: false };
    } catch (error) {
      return { categories: cached, offline: true, error };
    }
  }

  /**
   * Загрузить профиль с read-through кэшем.
   *
   * @returns {Promise<{ profile: object|null, offline: boolean, error?: unknown }>}
   */
  async function loadProfile() {
    const cached = await readProfile();
    try {
      const me = await api.getMe();
      await saveProfile(me);
      return { profile: me, offline: false };
    } catch (error) {
      return { profile: cached, offline: true, error };
    }
  }

  /**
   * Загрузить категории приоритетов с read-through кэшем (0.7.3).
   *
   * @param {{ onCache?: (snapshot: { priorities: Array }) => void }} [options]
   * @returns {Promise<{ priorities: Array, offline: boolean, error?: unknown }>}
   */
  async function loadPriorities({ onCache = null } = {}) {
    const cached = await readPriorities();
    if (onCache && cached.length > 0) {
      try {
        onCache({ priorities: cached });
      } catch {
        /* хук не должен ронять загрузку */
      }
    }
    try {
      const data = await api.listPriorities();
      const fresh = Array.isArray(data?.priorities) ? data.priorities : Array.isArray(data) ? data : [];
      await savePriorities(fresh);
      return { priorities: fresh, offline: false };
    } catch (error) {
      return { priorities: cached, offline: true, error };
    }
  }

  /**
   * Список календарей — требует сети (не кэшируется, ТЗ §5.1: кэшируются
   * tasks/categories/profile). Экран всё же читает через слой.
   */
  async function loadCalendars() {
    const res = await api.listCalendars();
    return { calendars: res?.calendars ?? [] };
  }

  // ── 0.8.0: кэш подзадач (store `subtasks`, DB_VERSION 2) ────────────────

  /** Сохранить подзадачи задачи в кэш (taskId проставляется каждому шагу). */
  async function putSubtasks(taskId, list) {
    if (!store || !Array.isArray(list) || list.length === 0) return;
    try {
      await store.putAll('subtasks', list.map((s) => ({ ...s, taskId })));
    } catch (error) {
      warn(`кэш подзадач — ${error?.message ?? error}`);
    }
  }

  /** Прочитать подзадачи задачи из кэша. */
  async function getSubtasks(taskId) {
    if (!store) return [];
    try {
      const all = await store.readAll('subtasks');
      return (Array.isArray(all) ? all : []).filter(
        (s) => s && String(s.taskId) === String(taskId),
      );
    } catch {
      return [];
    }
  }

  /** Удалить подзадачи задачи из кэша (задача удалена на сервере). */
  async function deleteSubtasks(taskId) {
    if (!store) return;
    try {
      const all = await store.readAll('subtasks');
      const doomed = (Array.isArray(all) ? all : []).filter(
        (s) => s && String(s.taskId) === String(taskId),
      );
      for (const s of doomed) {
        await store.delete('subtasks', s.id);
      }
    } catch {
      // best effort
    }
  }

  return {
    loadTasks,
    loadCategories,
    loadPriorities,
    loadProfile,
    loadCalendars,
    // Точечные записи в кэш задач (0.7.17): мутации синхронизируются с офлайн-кэшем.
    putTask,
    deleteTask,
    replaceTasks,
    // 0.8.0: кэш подзадач (store `subtasks`).
    putSubtasks,
    getSubtasks,
    deleteSubtasks,
  };
}
