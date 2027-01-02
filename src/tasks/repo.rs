//! Доступ к данным задач (P2-T1).
//!
//! Только SQL и отображение строк в [`Task`]. Все запросы — статические
//! литералы с bind-параметрами: конкатенации SQL строкой нет (инвариант
//! `AGENTS.md`). Макросы `sqlx::query!` не используются, поэтому сборка и
//! `cargo test` не требуют `DATABASE_URL` в момент компиляции.
//!
//! Каждая выборка и каждое изменение фильтруются по `user_id`: чужая задача
//! для вызывающего неотличима от несуществующей (`None`), что и есть
//! изоляция пользователей на уровне данных.
//!
//! `updated_at` пишет приложение (`now()` в `UPDATE`) — триггеров в схеме нет.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Utc};
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row as _};
use uuid::Uuid;

use crate::reminders;
use crate::tasks::domain::{
    DomainError, NewTask, RecurrenceMode, RecurrenceRule, Task, TaskClear, TaskPatch,
    TaskPriorityValue, TaskStatus, axis_values_from_priority, check_recurrence_rule,
    check_start_at, check_start_has_time, default_remind_at, next_occurrence,
    priority_from_axis_values,
};
use crate::users;

/// Максимальный размер страницы списка (ТЗ §6: `limit ≤ 100`).
pub const MAX_LIST_LIMIT: i64 = 100;

/// Ошибка репозитория задач: либо сбой БД, либо отказ домена.
///
/// HTTP-слой (P2-T2) отображает `Domain` в 422 с деталями полей, `Database` —
/// в 500 без внутренних деталей.
#[derive(Debug, thiserror::Error)]
pub enum TaskRepoError {
    /// Сбой запроса к PostgreSQL.
    #[error(transparent)]
    Database(#[from] sqlx::Error),
    /// Нарушение правил предметной области (валидация, машина статусов).
    #[error(transparent)]
    Domain(#[from] DomainError),
}

/// Вычислить приоритет 0..3 из значений осей задачи (позиции 0 и 1 категорий).
/// Строки, чья категория не принадлежит пользователю или ось отсутствует,
/// читаются как `false`. `values` пуст — `None` (не вычислять).
async fn axis_priority(
    pool: &PgPool,
    user_id: Uuid,
    values: &[TaskPriorityValue],
) -> Result<Option<i32>, TaskRepoError> {
    if values.is_empty() {
        return Ok(None);
    }
    let rows = sqlx::query("SELECT id, position FROM user_priorities WHERE user_id = $1")
        .bind(user_id)
        .fetch_all(pool)
        .await?;
    let mut position_by_id: HashMap<Uuid, i16> = HashMap::new();
    for row in &rows {
        let id: Uuid = row.try_get("id")?;
        let position: i16 = row.try_get("position")?;
        position_by_id.insert(id, position);
    }
    let mut a: Option<bool> = None;
    let mut b: Option<bool> = None;
    for value in values {
        match position_by_id.get(&value.category_id) {
            Some(0) => a = Some(value.is_set),
            Some(1) => b = Some(value.is_set),
            _ => {}
        }
    }
    Ok(Some(priority_from_axis_values(
        a.unwrap_or(false),
        b.unwrap_or(false),
    )))
}

/// Синк `task_priority_values` по legacy-маппингу приоритета (bot/drag/старые клиенты).
async fn sync_axes_from_priority(
    pool: &PgPool,
    user_id: Uuid,
    task_id: Uuid,
    priority: i32,
) -> Result<(), TaskRepoError> {
    let Some((a, b)) = axis_values_from_priority(priority) else {
        return Ok(());
    };
    let rows = sqlx::query(
        "SELECT id, position FROM user_priorities WHERE user_id = $1 ORDER BY position ASC",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;
    for row in &rows {
        let id: Uuid = row.try_get("id")?;
        let position: i16 = row.try_get("position")?;
        let is_set = match position {
            0 => a,
            1 => b,
            _ => continue,
        };
        sqlx::query(
            "INSERT INTO task_priority_values (task_id, category_id, is_set) VALUES ($1, $2, $3) ON CONFLICT (task_id, category_id) DO UPDATE SET is_set = EXCLUDED.is_set",
        )
        .bind(task_id)
        .bind(id)
        .bind(is_set)
        .execute(pool)
        .await?;
    }
    Ok(())
}

/// Создать задачу.
///
/// `remind_at` считается от `due_at` и смещения профиля пользователя
/// (`remind_offset_min`), если HTTP-слой не передал явное значение
/// (`docs/telegram-tz.md` §6: «if null → due_at-60min»).
///
/// # Ошибки
/// `TaskRepoError::Domain` — если переход в переданный статус недопустим
/// (новая задача создаётся в `backlog`); `TaskRepoError::Database` — сбой БД,
/// в том числе нарушение CHECK-ов схемы.
pub async fn insert(
    pool: &PgPool,
    user_id: Uuid,
    task: &NewTask,
    remind_offset_min: i32,
) -> Result<Task, TaskRepoError> {
    insert_with_id(pool, user_id, task, remind_offset_min, None).await
}

/// Создать задачу с явным id (идемпотентный повтор, 0.6.0-3).
///
/// `id = None` — выберет id в БД (дефолт); `Some(id)` — вставит с заданным id.
/// Запрос идемпотентный только на стороне приложения: при конфликте PK (id
/// существует у другого пользователя) репозиторий вернёт `Database` — маршруты
/// ловят это отдельно через `get_any_user`.
///
/// # Ошибки
/// `TaskRepoError::Database` — сбой БД, в том числе нарушение PK/CHECK-ов схемы.
pub async fn insert_with_id(
    pool: &PgPool,
    user_id: Uuid,
    task: &NewTask,
    remind_offset_min: i32,
    id: Option<Uuid>,
) -> Result<Task, TaskRepoError> {
    let remind_at = task
        .remind_at
        .or_else(|| default_remind_at(task.due_at, remind_offset_min));

    let input_priorities = task.priorities.clone();
    let effective_priority = match axis_priority(pool, user_id, &input_priorities).await? {
        Some(p) => p,
        None => task.priority,
    };
    let row = if let Some(id) = id {
        sqlx::query(
            "INSERT INTO tasks (id, user_id, title, description, due_at, due_has_time, start_at, start_has_time, recurrence_rule, recurrence_mode, remind_at, status, priority, tags) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14) \
             RETURNING id, user_id, title, description, due_at, due_has_time, start_at, start_has_time, recurrence_rule, recurrence_mode, series_id, recurrence_spawned_id, remind_at, status, priority, tags, \
             created_at, updated_at",
        )
        .bind(id)
        .bind(user_id)
            .bind(&task.title)
            .bind(task.description.as_deref())
            .bind(task.due_at.map(to_db))
            .bind(task.due_has_time)
            .bind(task.start_at.map(to_db))
            .bind(task.start_has_time)
            .bind(task.recurrence_rule.as_deref())
            .bind(task.recurrence_mode.as_str())
            .bind(remind_at.map(to_db))
            .bind(task.status.as_str())
            .bind(effective_priority)
            .bind(task.tags.clone())
            .fetch_one(pool)
            .await?
    } else {
        sqlx::query(
            "INSERT INTO tasks (user_id, title, description, due_at, due_has_time, start_at, start_has_time, recurrence_rule, recurrence_mode, remind_at, status, priority, tags) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13) \
             RETURNING id, user_id, title, description, due_at, due_has_time, start_at, start_has_time, recurrence_rule, recurrence_mode, series_id, recurrence_spawned_id, remind_at, status, priority, tags, \
             created_at, updated_at",
        )
        .bind(user_id)
        .bind(&task.title)
        .bind(task.description.as_deref())
        .bind(task.due_at.map(to_db))
        .bind(task.due_has_time)
        .bind(task.start_at.map(to_db))
        .bind(task.start_has_time)
        .bind(task.recurrence_rule.as_deref())
        .bind(task.recurrence_mode.as_str())
        .bind(remind_at.map(to_db))
        .bind(task.status.as_str())
        .bind(effective_priority)
        .bind(task.tags.clone())
        .fetch_one(pool)
        .await?
    };

    let task = task_from_row(&row)?;
    if !input_priorities.is_empty() {
        insert_priority_values(pool, task.id, &input_priorities).await?;
    }
    let mut tasks = vec![task];
    attach_priorities(pool, &mut tasks).await?;
    Ok(tasks.pop().unwrap())
}

/// Найти задачу по id независимо от пользователя (для проверки «чужой id»).
///
/// # Ошибки
/// `TaskRepoError::Database` — сбой БД; несуществующий id — `Ok(None)`.
pub async fn get_any_user(pool: &PgPool, task_id: Uuid) -> Result<Option<Task>, TaskRepoError> {
    let row = sqlx::query(
        "SELECT id, user_id, title, description, due_at, due_has_time, start_at, start_has_time, recurrence_rule, recurrence_mode, series_id, recurrence_spawned_id, remind_at, status, priority, tags, \
         created_at, updated_at \
         FROM tasks WHERE id = $1",
    )
    .bind(task_id)
    .fetch_optional(pool)
    .await?;

    let mut tasks: Vec<Task> = match row {
        Some(row) => vec![task_from_row(&row)?],
        None => return Ok(None),
    };
    attach_priorities(pool, &mut tasks).await?;
    Ok(tasks.pop())
}

/// Найти задачу пользователя по id.
///
/// # Ошибки
/// `TaskRepoError::Database` — сбой БД; чужой/несуществующий id — `Ok(None)`.
pub async fn get(
    pool: &PgPool,
    user_id: Uuid,
    task_id: Uuid,
) -> Result<Option<Task>, TaskRepoError> {
    let row = sqlx::query(
        "SELECT id, user_id, title, description, due_at, due_has_time, start_at, start_has_time, recurrence_rule, recurrence_mode, series_id, recurrence_spawned_id, remind_at, status, priority, tags, \
         created_at, updated_at \
         FROM tasks WHERE user_id = $1 AND id = $2",
    )
    .bind(user_id)
    .bind(task_id)
    .fetch_optional(pool)
    .await?;

    let mut tasks: Vec<Task> = match row {
        Some(row) => vec![task_from_row(&row)?],
        None => return Ok(None),
    };
    attach_priorities(pool, &mut tasks).await?;
    Ok(tasks.pop())
}

/// Все задачи пользователя в порядке отображения в Mini App.
///
/// Порядок: статус по цепочке (`backlog → todo → doing → done → canceled`),
/// затем срок (задачи без срока — в конце), затем приоритет (`0` — выше),
/// затем время создания. Фильтры и курсорная пагинация — P2-T2.
///
/// # Ошибки
/// `TaskRepoError::Database` — сбой БД.
pub async fn list_by_user(pool: &PgPool, user_id: Uuid) -> Result<Vec<Task>, TaskRepoError> {
    let rows = sqlx::query(
        "SELECT id, user_id, title, description, due_at, due_has_time, start_at, start_has_time, recurrence_rule, recurrence_mode, series_id, recurrence_spawned_id, remind_at, status, priority, tags, \
         created_at, updated_at \
         FROM tasks WHERE user_id = $1 \
         ORDER BY array_position(ARRAY['backlog','todo','doing','done','canceled'], status), \
         due_at NULLS LAST, priority, created_at, id",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;

    let mut tasks: Vec<Task> = rows.iter().map(task_from_row).collect::<Result<_, _>>()?;
    attach_priorities(pool, &mut tasks).await?;
    Ok(tasks)
}

/// Страница выборки списка задач (P2-T2).
#[derive(Debug, Clone)]
pub struct TaskSlice {
    /// Задачи страницы — не больше `limit`.
    pub tasks: Vec<Task>,
    /// Есть ли задачи после этой страницы.
    pub has_more: bool,
}

/// Фильтры и позиция курсора для выборки списка задач (P2-T2).
///
/// Порядок отображения тот же, что у [`list_by_user`]: статус по цепочке,
/// срок (без срока — в конце), приоритет, время создания, id.
#[derive(Debug, Clone, Default)]
pub struct TaskFilter {
    /// Точный статус.
    pub status: Option<TaskStatus>,
    /// Нижняя граница срока (включительно).
    pub due_from: Option<DateTime<Utc>>,
    /// Верхняя граница срока (включительно).
    pub due_to: Option<DateTime<Utc>>,
    /// Точный приоритет.
    pub priority: Option<i32>,
    /// Теги: достаточно пересечения списков (PostgreSQL `&&`).
    pub tags: Vec<String>,
    /// Полнотекстовый запрос по заголовку и описанию (морфология русского,
    /// семантика AND по словам; поиск подстроки больше не выполняется).
    pub q: Option<String>,
    /// Размер страницы: клампится в `1..=`[`MAX_LIST_LIMIT`].
    pub limit: i64,
    /// id последней задачи предыдущей страницы (курсор).
    pub cursor: Option<Uuid>,
}

/// Страница задач пользователя: фильтры + keyset-курсор (P2-T2).
///
/// Из БД читается `limit + 1` строка: лишняя отвечает на вопрос «есть ещё», не
/// требуя второго запроса. Курсор — позиция в порядке отображения
/// `(rank(status), COALESCE(due_at,'infinity'), priority, created_at, id)`;
/// в отличие от `OFFSET`, вставка задач между страницами не даёт ни пропусков,
/// ни дублей (проверяется `tests/tasks_api.rs`). Курсор задачи без срока
/// (`due_at IS NULL`) раскрывается явно: `COALESCE`-сравнение в SQL с
/// привязанным параметром `infinity` не выразимо (chrono не декодирует
/// `infinity` — sqlx-ошибка, 500; карта t_8644c34b).
///
/// Курсор отсутствующий или чужой — отказ [`DomainError::Invalid`] с полем
/// `cursor` (422): продолжать по чужой позиции нельзя, а молча начать с начала
/// значило бы отдать клиенту дубли.
///
/// # Ошибки
/// `TaskRepoError::Domain` — неизвестный курсор; `TaskRepoError::Database` — сбой БД.
pub async fn list(
    pool: &PgPool,
    user_id: Uuid,
    filter: &TaskFilter,
) -> Result<TaskSlice, TaskRepoError> {
    let limit = filter.limit.clamp(1, MAX_LIST_LIMIT);

    let cursor = match filter.cursor {
        Some(task_id) => match cursor_key(pool, user_id, task_id).await? {
            Some(key) => Some(key),
            None => {
                return Err(DomainError::Invalid {
                    fields: BTreeMap::from([(
                        "cursor".to_owned(),
                        format!("задача {task_id} не найдена среди задач пользователя"),
                    )]),
                }
                .into());
            }
        },
        None => None,
    };
    let rank = cursor.map(|key| key.rank);
    let priority_key = cursor.map(|key| key.priority);
    let created_at_key = cursor.map(|key| key.created_at);
    let id_key = cursor.map(|key| key.id);
    // Курсор с `None` (задача без срока) — `infinity` в chrono не декодируется
    // (см. [`CursorKey::due_key`]): предикат раскрывается явно, а не через
    // `COALESCE`-сравнение с привязанным `infinity`.
    let due_key = cursor.map(|key| key.due_key);
    let cursor_no_due = cursor.map(|key| key.due_key.is_none()).unwrap_or(false);
    let tags = (!filter.tags.is_empty()).then(|| filter.tags.clone());

    // P2-T2b-fix-3: предикат полнотекстового поиска вынесен из дизъюнкции
    // WHERE. Tsquery собирается отдельным запросом (та же конвейерная
    // формула, что была раньше: `to_tsvector` → лексемы → `to_tsquery`
    // с префиксом на последнем), а в главный запрос передаётся готовый:
    // условие `search @@ $N` — sargable при любом `plan_cache_mode`, тогда
    // как старая дизъюнкция `OR search @@ (CASE …)` GIN-индекс не
    // использовала под `force_generic_plan` (docs/tasks/t_2fb01ece.md).
    // `None` — запрос пустой или лексем не дал: фильтр не применяется,
    // выдаются все задачи, как раньше.
    let tsquery = match &filter.q {
        Some(q) if !q.trim().is_empty() => search_tsquery(pool, q).await?,
        _ => None,
    };

    let rows = match tsquery {
        Some(tsquery) => sqlx::query(
            "SELECT id, user_id, title, description, due_at, due_has_time, start_at, start_has_time, recurrence_rule, recurrence_mode, series_id, recurrence_spawned_id, remind_at, status, priority, tags, \
             created_at, updated_at \
             FROM tasks \
             WHERE user_id = $1 \
               AND ($2::text IS NULL OR status = $2) \
               AND ($3::timestamptz IS NULL OR due_at >= $3) \
               AND ($4::timestamptz IS NULL OR due_at <= $4) \
               AND ($5::int IS NULL OR priority = $5) \
               AND ($6::text[] IS NULL OR tags && $6) \
               AND search @@ $7::tsquery \
               AND ($8::int IS NULL \
                    OR (CASE WHEN $14::bool \
                             THEN (array_position(ARRAY['backlog','todo','doing','done','canceled'], status) \
                                   > $8::int \
                                   OR (array_position(ARRAY['backlog','todo','doing','done','canceled'], status) = $8::int \
                                       AND due_at IS NULL \
                                       AND (priority, created_at, id) > ($10::int, $11::timestamptz, $12::uuid))) \
                             ELSE (array_position(ARRAY['backlog','todo','doing','done','canceled'], status), \
                                   COALESCE(due_at, 'infinity'::timestamptz), priority, created_at, id) \
                                  > ($8::int, $9::timestamptz, $10::int, $11::timestamptz, $12::uuid) \
                        END)) \
             ORDER BY array_position(ARRAY['backlog','todo','doing','done','canceled'], status), \
                      COALESCE(due_at, 'infinity'::timestamptz), priority, created_at, id \
             LIMIT $13",
        )
        .bind(user_id)
        .bind(filter.status.map(TaskStatus::as_str))
        .bind(filter.due_from.map(to_db))
        .bind(filter.due_to.map(to_db))
        .bind(filter.priority)
        .bind(&tags)
        .bind(tsquery)
        .bind(rank)
        .bind(due_key)
        .bind(priority_key)
        .bind(created_at_key)
        .bind(id_key)
        .bind(limit + 1)
        .bind(cursor_no_due)
        .fetch_all(pool)
        .await?,
        None => sqlx::query(
            "SELECT id, user_id, title, description, due_at, due_has_time, start_at, start_has_time, recurrence_rule, recurrence_mode, series_id, recurrence_spawned_id, remind_at, status, priority, tags, \
             created_at, updated_at \
             FROM tasks \
             WHERE user_id = $1 \
               AND ($2::text IS NULL OR status = $2) \
               AND ($3::timestamptz IS NULL OR due_at >= $3) \
               AND ($4::timestamptz IS NULL OR due_at <= $4) \
               AND ($5::int IS NULL OR priority = $5) \
               AND ($6::text[] IS NULL OR tags && $6) \
               AND ($7::int IS NULL \
                    OR (CASE WHEN $13::bool \
                             THEN (array_position(ARRAY['backlog','todo','doing','done','canceled'], status) \
                                   > $7::int \
                                   OR (array_position(ARRAY['backlog','todo','doing','done','canceled'], status) = $7::int \
                                       AND due_at IS NULL \
                                       AND (priority, created_at, id) > ($9::int, $10::timestamptz, $11::uuid))) \
                             ELSE (array_position(ARRAY['backlog','todo','doing','done','canceled'], status), \
                                   COALESCE(due_at, 'infinity'::timestamptz), priority, created_at, id) \
                                  > ($7::int, $8::timestamptz, $9::int, $10::timestamptz, $11::uuid) \
                        END)) \
             ORDER BY array_position(ARRAY['backlog','todo','doing','done','canceled'], status), \
                      COALESCE(due_at, 'infinity'::timestamptz), priority, created_at, id \
             LIMIT $12",
        )
        .bind(user_id)
        .bind(filter.status.map(TaskStatus::as_str))
        .bind(filter.due_from.map(to_db))
        .bind(filter.due_to.map(to_db))
        .bind(filter.priority)
        .bind(tags)
        .bind(rank)
        .bind(due_key)
        .bind(priority_key)
        .bind(created_at_key)
        .bind(id_key)
        .bind(limit + 1)
        .bind(cursor_no_due)
        .fetch_all(pool)
        .await?,
    };

    let mut tasks = rows
        .iter()
        .map(task_from_row)
        .collect::<Result<Vec<Task>, TaskRepoError>>()?;
    let has_more = tasks.len() as i64 > limit;
    if has_more {
        tasks.truncate(limit as usize);
    }
    attach_priorities(pool, &mut tasks).await?;

    Ok(TaskSlice { tasks, has_more })
}

/// Сборка tsquery для полнотекстового поиска отдельным запросом (P2-T2b-fix-3).
///
/// Конвейер тот же, что был в старой инлайн-дизъюнкции [`list`]:
/// `to_tsvector('russian', q)` → лексемы → `to_tsquery` с префиксом `:*`
/// на последней лексеме, — поведение поиска не меняется
/// (`tests/search_prefix.rs`). Tsquery возвращается текстом: в sqlx 0.8
/// нет типа `tsquery`, а `::text`-представление tsquery парсируется
/// обратно без потери семантики `@@`.
///
/// `Ok(None)` — запрос пустой или лексем не дал (знаки, пробелы):
/// полнотекстовый фильтр не применяется, выдаются все задачи.
///
/// # Ошибки
/// `TaskRepoError::Database` — сбой запроса к PostgreSQL.
async fn search_tsquery(pool: &PgPool, q: &str) -> Result<Option<String>, TaskRepoError> {
    let row = sqlx::query(
        "SELECT (SELECT to_tsquery('russian', string_agg(quote_literal(lexeme) || \
                 CASE WHEN rn = cnt THEN ':*' ELSE '' END, ' & ' ORDER BY rn)) \
          FROM (SELECT lexeme, row_number() OVER () AS rn, \
                       count(*) OVER () AS cnt \
                FROM unnest(to_tsvector('russian', $1))) t)::text",
    )
    .bind(q)
    .fetch_one(pool)
    .await?;

    Ok(row.try_get::<Option<String>, _>(0)?)
}

/// Ключ сортировки задачи-курсора; `None` — задачи нет (или она чужая).
///
/// `due_at` читается как `Option`, **не** через `COALESCE(due_at,'infinity')`:
/// `infinity` — это `i64::MAX` микросекунд от эпохи 2000-01-01, что chrono
/// не представляет, и sqlx возвращает ошибку декодирования (500 на «Показать
/// ещё», карта t_8644c34b). У задачи без срока `due_key = None`, а [`list`]
/// раскрывает для такого курсора предикат явно (`due_at IS NULL`).
async fn cursor_key(
    pool: &PgPool,
    user_id: Uuid,
    task_id: Uuid,
) -> Result<Option<CursorKey>, TaskRepoError> {
    let row = sqlx::query(
        "SELECT array_position(ARRAY['backlog','todo','doing','done','canceled'], status) AS rank, \
         due_at AS due_key, priority, created_at, id \
         FROM tasks WHERE user_id = $1 AND id = $2",
    )
    .bind(user_id)
    .bind(task_id)
    .fetch_optional(pool)
    .await?;

    let Some(row) = row else {
        return Ok(None);
    };
    Ok(Some(CursorKey {
        rank: row.try_get("rank")?,
        due_key: row.try_get("due_key")?,
        priority: row.try_get("priority")?,
        created_at: row.try_get("created_at")?,
        id: row.try_get("id")?,
    }))
}

/// Ключ сортировки, по которому продолжается выборка (позиция курсора).
#[derive(Debug, Clone, Copy)]
struct CursorKey {
    /// Позиция статуса в цепочке.
    rank: i32,
    /// Срок; `None` — у задачи нет срока (в сортировке такие идут в конце
    /// группы статуса: `COALESCE(due_at,'infinity')`).
    due_key: Option<DateTime<Utc>>,
    /// Приоритет.
    priority: i32,
    /// Время создания.
    created_at: DateTime<Utc>,
    /// id (последний различающий ключ — гарантия отсутствия дублей).
    id: Uuid,
}

/// Частично обновить задачу: `None` — поле не трогаем.
///
/// Семантика `remind_at` при обновлении: явное значение из патча важнее
/// расчётного; если срок меняется, а напоминание не передано — оно
/// пересчитывается от нового срока и смещения профиля (§10 ТЗ: «on task
/// create/update with `due_at`»). Если не меняется ни то, ни другое —
/// напоминание остаётся прежним.
///
/// Обнуление полей — через [`TaskClear`]: см. [`update_with_clear`].
///
/// # Ошибки
/// `TaskRepoError::Domain` — запрещённый переход или неизвестный статус в БД;
/// `TaskRepoError::Database` — сбой БД. Чужая/несуществующая задача — `Ok(None)`.
pub async fn update(
    pool: &PgPool,
    user_id: Uuid,
    task_id: Uuid,
    patch: &TaskPatch,
    remind_offset_min: i32,
) -> Result<Option<Task>, TaskRepoError> {
    let tz_offset_minutes = crate::users::repo::get_tz_offset_minutes(pool, user_id)
        .await
        .ok()
        .flatten()
        .unwrap_or(0);
    update_with_clear(
        pool,
        user_id,
        task_id,
        patch,
        &TaskClear::default(),
        remind_offset_min,
        tz_offset_minutes,
    )
    .await
}

/// Частично обновить задачу, при необходимости обнуляя поля (P2-T2).
///
/// `clear.description` пишет `description = NULL`, `clear.due_at` — `due_at =
/// NULL` вместе с `remind_at` (без срока напоминания нет). Остальные поля —
/// как в [`update`].
///
/// Переход статуса проверяется машиной [`TaskStatus::can_move_to`]; проверка и
/// запись разделены условием `status = $12` (compare-and-set), поэтому
/// параллельное изменение статуса не может протащить запрещённый переход.
///
/// # Ошибки
/// `TaskRepoError::Domain` — запрещённый переход или неизвестный статус в БД;
/// `TaskRepoError::Database` — сбой БД. Чужая/несуществующая задача — `Ok(None)`.
pub async fn update_with_clear(
    pool: &PgPool,
    user_id: Uuid,
    task_id: Uuid,
    patch: &TaskPatch,
    clear: &TaskClear,
    remind_offset_min: i32,
    tz_offset_minutes: i32,
) -> Result<Option<Task>, TaskRepoError> {
    let Some(current) = get(pool, user_id, task_id).await? else {
        return Ok(None);
    };

    if let Some(next) = patch.status
        && !current.status.can_move_to(next)
    {
        return Err(DomainError::BadTransition {
            from: current.status,
            to: next,
        }
        .into());
    }

    // Эффективные значения: патч поверх текущей задачи. Старт снимается
    // флагом `clear.start_at`, как описание и срок.
    let effective_start_at = if clear.start_at {
        None
    } else {
        patch.start_at.or(current.start_at)
    };
    let effective_due_at = if clear.due_at {
        None
    } else {
        patch.due_at.or(current.due_at)
    };
    if let Some(message) = check_start_at(effective_start_at, effective_due_at) {
        return Err(DomainError::Invalid {
            fields: std::collections::BTreeMap::from([("start_at".to_owned(), message)]),
        }
        .into());
    }
    // Снятие старта сбрасывает флаг явного часа (§3.6); снятие старта без
    // флага/старта невалидно.
    let effective_start_has_time = if clear.start_at {
        false
    } else {
        patch.start_has_time.unwrap_or(current.start_has_time)
    };
    if let Some(message) = check_start_has_time(effective_start_has_time, effective_start_at) {
        return Err(DomainError::Invalid {
            fields: std::collections::BTreeMap::from([("start_at".to_owned(), message)]),
        }
        .into());
    }
    // Правило повтора: новое значение проходит парсер (§3.2), снятие — валидно.
    let effective_recurrence_rule = if clear.recurrence_rule {
        None
    } else {
        patch
            .recurrence_rule
            .as_ref()
            .and_then(|r| r.as_deref())
            .or(current.recurrence_rule.as_deref())
    };
    if let Some(message) = check_recurrence_rule(effective_recurrence_rule) {
        return Err(DomainError::Invalid {
            fields: std::collections::BTreeMap::from([("recurrence_rule".to_owned(), message)]),
        }
        .into());
    }

    let remind_at = match (patch.remind_at, patch.due_at) {
        (Some(explicit), _) => Some(explicit),
        (None, Some(due)) => default_remind_at(Some(due), remind_offset_min),
        (None, None) => None,
    };

    // Оси перекрывают присланный priority: приоритет вычисляется из осей,
    // если priorities переданы.
    let effective_priority: Option<i32> = match &patch.priorities {
        Some(values) => Some(
            axis_priority(pool, user_id, values)
                .await?
                .unwrap_or(priority_from_axis_values(false, false)),
        ),
        None => patch.priority,
    };

    let mut tx = pool.begin().await?;

    let row = sqlx::query(
        "UPDATE tasks SET \
         title = COALESCE($3, title), \
         description = CASE WHEN $4 THEN NULL ELSE COALESCE($5, description) END, \
         due_at = CASE WHEN $6 THEN NULL ELSE COALESCE($7, due_at) END, \
         due_has_time = CASE WHEN $6 THEN false WHEN $15 IS NOT NULL THEN $15 ELSE due_has_time END, \
         start_at = CASE WHEN $14 THEN NULL ELSE COALESCE($10, start_at) END, \
         start_has_time = CASE WHEN $14 THEN false WHEN $19 IS NOT NULL THEN $19 ELSE start_has_time END, \
         recurrence_rule = CASE WHEN $17 THEN NULL ELSE COALESCE($16, recurrence_rule) END, \
         recurrence_mode = CASE WHEN $17 THEN 'on_due' WHEN $18 IS NOT NULL THEN $18 ELSE recurrence_mode END, \
         remind_at = CASE WHEN $6 THEN NULL ELSE COALESCE($8, remind_at) END, \
         priority = COALESCE($9, priority), \
         tags = COALESCE($11, tags), \
         status = COALESCE($12, status), \
         updated_at = now() \
         WHERE user_id = $1 AND id = $2 AND status = $13 \
         RETURNING id, user_id, title, description, due_at, due_has_time, start_at, start_has_time, recurrence_rule, recurrence_mode, series_id, recurrence_spawned_id, remind_at, status, priority, tags, \
         created_at, updated_at",
    )
    .bind(user_id)
    .bind(task_id)
    .bind(patch.title.as_deref())
    .bind(clear.description)
    .bind(patch.description.as_deref())
    .bind(clear.due_at)
    .bind(patch.due_at.map(to_db))
    .bind(remind_at.map(to_db))
    .bind(effective_priority)
    .bind(patch.start_at.map(to_db))
    .bind(patch.tags.clone())
    .bind(patch.status.map(TaskStatus::as_str))
    .bind(current.status.as_str())
    .bind(clear.start_at)
    .bind(patch.due_has_time)
    .bind(patch.recurrence_rule.as_ref().and_then(|r| r.as_deref()))
    .bind(clear.recurrence_rule)
    .bind(patch.recurrence_mode.map(RecurrenceMode::as_str))
    .bind(patch.start_has_time)
    .fetch_optional(&mut *tx)
    .await?;

    let mut task = match row {
        Some(row) => task_from_row(&row)?,
        // Статус изменился между чтением и записью — переход считаем неавторизованным.
        None => {
            return Err(DomainError::BadTransition {
                from: current.status,
                to: patch.status.unwrap_or(current.status),
            }
            .into());
        }
    };

    if let Some(values) = &patch.priorities {
        replace_priority_values(pool, task_id, values).await?;
    } else if let Some(p) = effective_priority {
        // Только priority: оси синхронизируются по legacy-маппингу.
        sync_axes_from_priority(pool, user_id, task_id, p).await?;
    }

    // Порождение следующего экземпляра серии при переходе в Done (§3.2).
    let mut spawned_id: Option<Uuid> = None;
    if patch.status == Some(TaskStatus::Done)
        && current.status != TaskStatus::Done
        && task.recurrence_rule.is_some()
        && task.recurrence_spawned_id.is_none()
    {
        spawned_id = spawn_recurrence(&mut tx, &task, tz_offset_minutes, remind_offset_min).await?;
        if let Some(sid) = spawned_id {
            sqlx::query("UPDATE tasks SET recurrence_spawned_id = $1 WHERE id = $2")
                .bind(sid)
                .bind(task_id)
                .execute(&mut *tx)
                .await?;
            // Возвращаемую структуру актуализируем: UPDATE выполнен в транзакции,
            // но taskFromRow прочитан до него — переносим spawned_id вручную.
            task.recurrence_spawned_id = Some(sid);
        }
    }

    tx.commit().await?;

    // Внешние side effects после коммита: напоминание и календарная синхронизация.
    if let Some(sid) = spawned_id {
        // Пересчитать напоминание для порождённой задачи.
        let spawned_task = get(pool, user_id, sid).await?;
        if let Some(spawned) = spawned_task {
            // notify_enabled из профиля пользователя (как для основной задачи).
            let notify_enabled = users::repo::get_notify_enabled(pool, user_id)
                .await
                .ok()
                .flatten()
                .unwrap_or(true);
            reminders::reschedule_logged(
                pool,
                user_id,
                &spawned,
                remind_offset_min,
                notify_enabled,
            )
            .await;
        }
        // Календарная синхронизация для порождённой задачи.
        let _ = crate::calendar::sync::enqueue_sync(pool, user_id, Some(sid)).await;
    }

    let mut tasks = vec![task];
    attach_priorities(pool, &mut tasks).await?;
    Ok(tasks.pop())
}

/// Порождение следующего экземпляра серии при закрытии задачи (§3.2 v0.8.0).
///
/// Создаёт следующий экземпляр с тем же заголовком/описанием/приоритетом/
/// тегами и правилом повтора; срок сдвигается по [`next_occurrence`], старт —
/// на ту же разницу `(due_at − start_at)`. Подзадачи копируются со сбросом
/// `is_done`. Возвращает id порождённой задачи.
async fn spawn_recurrence(
    conn: &mut sqlx::PgConnection,
    task: &Task,
    tz_offset_minutes: i32,
    remind_offset_min: i32,
) -> Result<Option<Uuid>, TaskRepoError> {
    let Some(rule_text) = task.recurrence_rule.as_deref() else {
        return Ok(None);
    };
    let Ok(rule) = RecurrenceRule::parse(rule_text) else {
        return Ok(None);
    };

    let now = Utc::now();
    // База сдвига: для `on_due` — исходный срок, для `on_complete` — текущий момент.
    let base = match task.recurrence_mode {
        RecurrenceMode::OnComplete => Some(now),
        RecurrenceMode::OnDue => task.due_at,
    };
    let next_due = next_occurrence(&rule, base, now, tz_offset_minutes, task.due_has_time);

    // Старт: сдвиг на ту же разницу (due_at − start_at), если был старт.
    let next_start = match (task.start_at, task.due_at) {
        (Some(start), Some(due)) => Some(next_due - (due - start)),
        _ => None,
    };
    let next_start_has_time = next_start.is_some() && task.start_has_time;

    // Статус порождённого: если был срок — `todo` (её надо выполнить), иначе
    // `backlog`.
    let next_status = if task.due_at.is_some() {
        TaskStatus::Todo
    } else {
        TaskStatus::Backlog
    };

    // Пересчитать remind_at для нового экземпляра.
    let remind_at = default_remind_at(Some(next_due), remind_offset_min);

    // Серия: у первого экземпляра series_id NULL — присваиваем id исходной
    // задачи обоим.
    let series_id = task.series_id.unwrap_or(task.id);

    let row = sqlx::query(
        "INSERT INTO tasks (user_id, title, description, due_at, due_has_time, start_at, start_has_time, recurrence_rule, recurrence_mode, remind_at, status, priority, tags, series_id) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14) \
         RETURNING id",
    )
    .bind(task.user_id)
    .bind(&task.title)
    .bind(task.description.as_deref())
    .bind(to_db(next_due))
    .bind(task.due_has_time)
    .bind(next_start.map(to_db))
    .bind(next_start_has_time)
    .bind(rule_text)
    .bind(task.recurrence_mode.as_str())
    .bind(remind_at.map(to_db))
    .bind(next_status.as_str())
    .bind(task.priority)
    .bind(task.tags.clone())
    .bind(series_id)
    .fetch_one(&mut *conn)
    .await?;

    let spawned_id: Uuid = row.try_get("id")?;

    // Скопировать подзадачи со сбросом is_done (§3.2).
    sqlx::query(
        "INSERT INTO task_subtasks (task_id, user_id, title, is_done, position) \
         SELECT $1, $2, title, false, position FROM task_subtasks WHERE task_id = $3",
    )
    .bind(spawned_id)
    .bind(task.user_id)
    .bind(task.id)
    .execute(&mut *conn)
    .await?;

    Ok(Some(spawned_id))
}

/// Сменить статус задачи по машине [`TaskStatus::can_move_to`].
///
/// # Ошибки
/// `TaskRepoError::Domain` — запрещённый переход; `TaskRepoError::Database` —
/// сбой БД. Чужая/несуществующая задача — `Ok(None)`.
pub async fn set_status(
    pool: &PgPool,
    user_id: Uuid,
    task_id: Uuid,
    next: TaskStatus,
) -> Result<Option<Task>, TaskRepoError> {
    let patch = TaskPatch {
        status: Some(next),
        ..TaskPatch::default()
    };
    update(pool, user_id, task_id, &patch, 0).await
}

/// Удалить задачу. `true` — строка была и удалена, `false` — задачи нет
/// (в том числе если она принадлежит другому пользователю).
///
/// # Ошибки
/// `TaskRepoError::Database` — сбой БД.
pub async fn delete(pool: &PgPool, user_id: Uuid, task_id: Uuid) -> Result<bool, TaskRepoError> {
    let result = sqlx::query("DELETE FROM tasks WHERE user_id = $1 AND id = $2")
        .bind(user_id)
        .bind(task_id)
        .execute(pool)
        .await?;

    Ok(result.rows_affected() > 0)
}

/// Счётчики по задачам пользователя (0.3.0-2).
///
/// `all` — все задачи; `done` — выполненные (`status = 'done'`); `p0..p3` —
/// **невыполненные** задачи с приоритетом 0..=3. Инвариант:
/// `p0 + p1 + p2 + p3 + done == all` — каждая задача либо выполнена, либо
/// попадает в один из бакетов приоритетов (приоритет 0..=3 валидируется до
/// записи).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskCounts {
    /// Все задачи пользователя (включая выполненные).
    pub all: i64,
    /// Выполненные.
    pub done: i64,
    /// Невыполненные с приоритетом 0.
    pub p0: i64,
    /// Невыполненные с приоритетом 1.
    pub p1: i64,
    /// Невыполненные с приоритетом 2.
    pub p2: i64,
    /// Невыполненные с приоритетом 3.
    pub p3: i64,
}

/// Счётчики по всем задачам пользователя одним SQL-агрегатом (0.3.0-2).
///
/// Не загружает задачи в память: один `SELECT ... FILTER` по всем задачам
/// пользователя, что и нужно для счётчиков на иконках фильтров.
///
/// # Ошибки
/// `TaskRepoError::Database` — сбой БД.
pub async fn counts_by_user(pool: &PgPool, user_id: Uuid) -> Result<TaskCounts, TaskRepoError> {
    let row = sqlx::query(
        "SELECT \
            count(*) AS all, \
            count(*) FILTER (WHERE status = 'done') AS done, \
            count(*) FILTER (WHERE status <> 'done' AND priority = 0) AS p0, \
            count(*) FILTER (WHERE status <> 'done' AND priority = 1) AS p1, \
            count(*) FILTER (WHERE status <> 'done' AND priority = 2) AS p2, \
            count(*) FILTER (WHERE status <> 'done' AND priority = 3) AS p3 \
         FROM tasks WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await?;
    Ok(TaskCounts {
        all: row.try_get("all")?,
        done: row.try_get("done")?,
        p0: row.try_get("p0")?,
        p1: row.try_get("p1")?,
        p2: row.try_get("p2")?,
        p3: row.try_get("p3")?,
    })
}

/// Сколько задач у пользователя (нужно тестам и будущему дашборду).
///
/// # Ошибки
/// `TaskRepoError::Database` — сбой БД.
pub async fn count_by_user(pool: &PgPool, user_id: Uuid) -> Result<i64, TaskRepoError> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM tasks WHERE user_id = $1")
            .bind(user_id)
            .fetch_one(pool)
            .await?,
    )
}

/// Обрезать метку времени до микросекунд.
///
/// PostgreSQL хранит `timestamptz` с точностью до микросекунд, а `DateTime<Utc>`
/// несёт наносекунды. Обрезаем до записи, чтобы значение, которое вернёт
/// репозиторий, совпадало с тем, что ушло в БД (и не появлялось мнимых
/// расхождений вида `.538159Z` против `.538159883Z`).
fn to_db(ts: DateTime<Utc>) -> DateTime<Utc> {
    DateTime::from_timestamp_micros(ts.timestamp_micros()).unwrap_or(ts)
}

/// Вставить строки значений осей задачи (идемпотентно: PK (task_id, category_id)).
async fn insert_priority_values(
    pool: &PgPool,
    task_id: Uuid,
    values: &[TaskPriorityValue],
) -> Result<(), TaskRepoError> {
    for value in values {
        sqlx::query(
            "INSERT INTO task_priority_values (task_id, category_id, is_set)              VALUES ($1, $2, $3) ON CONFLICT (task_id, category_id) DO NOTHING",
        )
        .bind(task_id)
        .bind(value.category_id)
        .bind(value.is_set)
        .execute(pool)
        .await?;
    }
    Ok(())
}

/// Заменить набор значений осей задачи целиком (матрица считает квадрант
/// из обоих значений, поэтому частичная правка не имеет смысла).
async fn replace_priority_values(
    pool: &PgPool,
    task_id: Uuid,
    values: &[TaskPriorityValue],
) -> Result<(), TaskRepoError> {
    sqlx::query("DELETE FROM task_priority_values WHERE task_id = $1")
        .bind(task_id)
        .execute(pool)
        .await?;
    for value in values {
        sqlx::query(
            "INSERT INTO task_priority_values (task_id, category_id, is_set) VALUES ($1, $2, $3)              ON CONFLICT (task_id, category_id) DO NOTHING",
        )
        .bind(task_id)
        .bind(value.category_id)
        .bind(value.is_set)
        .execute(pool)
        .await?;
    }
    Ok(())
}

/// Отобразить строку выборки в [`Task`].
fn task_from_row(row: &PgRow) -> Result<Task, TaskRepoError> {
    let status: String = row.try_get("status")?;
    let recurrence_mode: String = row.try_get("recurrence_mode")?;
    Ok(Task {
        id: row.try_get("id")?,
        user_id: row.try_get("user_id")?,
        title: row.try_get("title")?,
        description: row.try_get("description")?,
        due_at: row.try_get("due_at")?,
        due_has_time: row.try_get("due_has_time")?,
        start_at: row.try_get("start_at")?,
        start_has_time: row.try_get("start_has_time")?,
        recurrence_rule: row.try_get("recurrence_rule")?,
        recurrence_mode: recurrence_mode.parse()?,
        series_id: row.try_get("series_id")?,
        recurrence_spawned_id: row.try_get("recurrence_spawned_id")?,
        subtask_counts: None,
        remind_at: row.try_get("remind_at")?,
        status: status.parse()?,
        priority: row.try_get("priority")?,
        tags: row.try_get("tags")?,
        priorities: Vec::new(),
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

/// Загрузить значения осей задач по их id. Задачи без строки в
/// `task_priority_values` получают пустой вектор (читаются как `false`).
async fn load_priorities(
    pool: &PgPool,
    task_ids: &[Uuid],
) -> Result<HashMap<Uuid, Vec<TaskPriorityValue>>, TaskRepoError> {
    if task_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = sqlx::query(
        "SELECT task_id, category_id, is_set FROM task_priority_values WHERE task_id = ANY($1)",
    )
    .bind(task_ids)
    .fetch_all(pool)
    .await?;
    let mut map: HashMap<Uuid, Vec<TaskPriorityValue>> = HashMap::new();
    for row in &rows {
        let task_id: Uuid = row.try_get("task_id")?;
        let category_id: Uuid = row.try_get("category_id")?;
        let is_set: bool = row.try_get("is_set")?;
        map.entry(task_id).or_default().push(TaskPriorityValue {
            category_id,
            is_set,
        });
    }
    Ok(map)
}

/// Прикрепить значения осей к списку задач (запрос по всем id разом, без N+1).
async fn attach_priorities(pool: &PgPool, tasks: &mut [Task]) -> Result<(), TaskRepoError> {
    let ids: Vec<Uuid> = tasks.iter().map(|t| t.id).collect();
    let map = load_priorities(pool, &ids).await?;
    for task in tasks.iter_mut() {
        if let Some(values) = map.get(&task.id) {
            task.priorities = values.clone();
        }
    }
    Ok(())
}

/// Подзадача задачи (§3.3 v0.8.0).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct SubtaskRow {
    pub id: Uuid,
    pub task_id: Uuid,
    pub user_id: Uuid,
    pub title: String,
    pub is_done: bool,
    pub position: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Список подзадач задачи (сортировка position, created_at). Чужая задача —
/// пустой список (изолиция по user_id).
pub async fn list_subtasks(
    pool: &PgPool,
    user_id: Uuid,
    task_id: Uuid,
) -> Result<Vec<SubtaskRow>, TaskRepoError> {
    let rows = sqlx::query_as::<_, SubtaskRow>(
        "SELECT id, task_id, user_id, title, is_done, position, created_at, updated_at \
         FROM task_subtasks WHERE user_id = $1 AND task_id = $2 \
         ORDER BY position, created_at",
    )
    .bind(user_id)
    .bind(task_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Создать подзадачу. Лимит ≤ 30 на задачу — `TaskRepoError::Domain`.
/// Возвращает созданную подзадачу.
pub async fn create_subtask(
    pool: &PgPool,
    user_id: Uuid,
    task_id: Uuid,
    title: &str,
) -> Result<SubtaskRow, TaskRepoError> {
    // Лимит: считать подзадачи задачи.
    let count: (i64,) = sqlx::query_as("SELECT count(*) FROM task_subtasks WHERE task_id = $1")
        .bind(task_id)
        .fetch_one(pool)
        .await?;
    if count.0 >= crate::tasks::domain::SUBTASKS_MAX_COUNT {
        return Err(DomainError::Invalid {
            fields: std::collections::BTreeMap::from([(
                "subtasks".to_owned(),
                format!(
                    "достигнут лимит подзадач ({})",
                    crate::tasks::domain::SUBTASKS_MAX_COUNT
                ),
            )]),
        }
        .into());
    }

    // Position = max(position)+1.
    let max_pos: (Option<i32>,) =
        sqlx::query_as("SELECT max(position) FROM task_subtasks WHERE task_id = $1")
            .bind(task_id)
            .fetch_one(pool)
            .await?;
    let position = max_pos.0.unwrap_or(0) + 1;

    // Идемпотентность: если передан id (офлайн-очередь) — использовать его.
    // Здесь id генерирует БД; дедупликация по (task_id, title) не делается —
    // создание с тем же заголовком Допускается (лимит 30 ограничивает).

    let row = sqlx::query_as::<_, SubtaskRow>(
        "INSERT INTO task_subtasks (task_id, user_id, title, is_done, position) \
         VALUES ($1, $2, $3, false, $4) \
         RETURNING id, task_id, user_id, title, is_done, position, created_at, updated_at",
    )
    .bind(task_id)
    .bind(user_id)
    .bind(title)
    .bind(position)
    .fetch_one(pool)
    .await?;

    // Все мутации подзадач обновляют tasks.updated_at (§3.3).
    sqlx::query("UPDATE tasks SET updated_at = now() WHERE id = $1")
        .bind(task_id)
        .execute(pool)
        .await?;

    Ok(row)
}

/// Частично обновить подзадачу (title/isDone/position). Чужая подзадача —
/// `Ok(None)` (изолиция по user_id).
pub async fn update_subtask(
    pool: &PgPool,
    user_id: Uuid,
    task_id: Uuid,
    sub_id: Uuid,
    title: Option<&str>,
    is_done: Option<bool>,
    position: Option<i32>,
) -> Result<Option<SubtaskRow>, TaskRepoError> {
    let row = sqlx::query_as::<_, SubtaskRow>(
        "UPDATE task_subtasks SET \
         title = COALESCE($3, title), \
         is_done = COALESCE($4, is_done), \
         position = COALESCE($5, position), \
         updated_at = now() \
         WHERE user_id = $1 AND task_id = $2 AND id = $6 \
         RETURNING id, task_id, user_id, title, is_done, position, created_at, updated_at",
    )
    .bind(user_id)
    .bind(task_id)
    .bind(title)
    .bind(is_done)
    .bind(position)
    .bind(sub_id)
    .fetch_optional(pool)
    .await?;

    if row.is_some() {
        sqlx::query("UPDATE tasks SET updated_at = now() WHERE id = $1")
            .bind(task_id)
            .execute(pool)
            .await?;
    }
    Ok(row)
}

/// Удалить подзадачу. `true` — удалена, `false` — не найдена (чужая).
pub async fn delete_subtask(
    pool: &PgPool,
    user_id: Uuid,
    task_id: Uuid,
    sub_id: Uuid,
) -> Result<bool, TaskRepoError> {
    let result =
        sqlx::query("DELETE FROM task_subtasks WHERE user_id = $1 AND task_id = $2 AND id = $3")
            .bind(user_id)
            .bind(task_id)
            .bind(sub_id)
            .execute(pool)
            .await?;

    if result.rows_affected() > 0 {
        sqlx::query("UPDATE tasks SET updated_at = now() WHERE id = $1")
            .bind(task_id)
            .execute(pool)
            .await?;
        return Ok(true);
    }
    Ok(false)
}

/// Счётчики подзадач по списку задач одним запросом (без N+1):
/// `(total, done)` на задачу. Отсутствующие задачи — `(0, 0)`.
pub async fn subtask_counts(
    pool: &PgPool,
    user_id: Uuid,
    task_ids: &[Uuid],
) -> Result<std::collections::HashMap<Uuid, (i64, i64)>, TaskRepoError> {
    let mut map = std::collections::HashMap::new();
    if task_ids.is_empty() {
        return Ok(map);
    }
    let rows = sqlx::query_as::<_, (Uuid, i64, i64)>(
        "SELECT task_id, count(*), count(*) FILTER (WHERE is_done) \
         FROM task_subtasks WHERE user_id = $1 AND task_id = ANY($2) GROUP BY task_id",
    )
    .bind(user_id)
    .bind(task_ids)
    .fetch_all(pool)
    .await?;
    for (task_id, total, done) in rows {
        map.insert(task_id, (total, done));
    }
    Ok(map)
}

/// Тип даты-времени, которым оперирует репозиторий (для удобства вызывающих).
pub type Timestamp = DateTime<Utc>;
