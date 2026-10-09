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

use chrono::{DateTime, Utc};
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row as _};
use uuid::Uuid;

use crate::tasks::domain::{DomainError, NewTask, Task, TaskPatch, TaskStatus, default_remind_at};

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
    let remind_at = task
        .remind_at
        .or_else(|| default_remind_at(task.due_at, remind_offset_min));

    let row = sqlx::query(
        "INSERT INTO tasks (user_id, title, description, due_at, remind_at, status, priority, tags) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) \
         RETURNING id, user_id, title, description, due_at, remind_at, status, priority, tags, \
         created_at, updated_at",
    )
    .bind(user_id)
    .bind(&task.title)
    .bind(task.description.as_deref())
    .bind(task.due_at.map(to_db))
    .bind(remind_at.map(to_db))
    .bind(task.status.as_str())
    .bind(task.priority)
    .bind(task.tags.clone())
    .fetch_one(pool)
    .await?;

    task_from_row(&row)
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
        "SELECT id, user_id, title, description, due_at, remind_at, status, priority, tags, \
         created_at, updated_at \
         FROM tasks WHERE user_id = $1 AND id = $2",
    )
    .bind(user_id)
    .bind(task_id)
    .fetch_optional(pool)
    .await?;

    row.as_ref().map(task_from_row).transpose()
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
        "SELECT id, user_id, title, description, due_at, remind_at, status, priority, tags, \
         created_at, updated_at \
         FROM tasks WHERE user_id = $1 \
         ORDER BY array_position(ARRAY['backlog','todo','doing','done','canceled'], status), \
         due_at NULLS LAST, priority, created_at, id",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;

    rows.iter().map(task_from_row).collect()
}

/// Частично обновить задачу: `None` — поле не трогаем.
///
/// Семантика `remind_at` при обновлении: явное значение из патча важнее
/// расчётного; если срок меняется, а напоминание не передано — оно
/// пересчитывается от нового срока и смещения профиля (§10 ТЗ: «on task
/// create/update with `due_at`»). Если не меняется ни то, ни другое —
/// напоминание остаётся прежним.
///
/// Переход статуса проверяется машиной [`TaskStatus::can_move_to`]; проверка и
/// запись разделены условием `status = $9` (compare-and-set), поэтому
/// параллельное изменение статуса не может протащить запрещённый переход.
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

    let remind_at = match (patch.remind_at, patch.due_at) {
        (Some(explicit), _) => Some(explicit),
        (None, Some(due)) => default_remind_at(Some(due), remind_offset_min),
        (None, None) => None,
    };

    let row = sqlx::query(
        "UPDATE tasks SET \
         title = COALESCE($3, title), \
         description = COALESCE($4, description), \
         due_at = COALESCE($5, due_at), \
         remind_at = COALESCE($6, remind_at), \
         priority = COALESCE($7, priority), \
         tags = COALESCE($8, tags), \
         status = COALESCE($9, status), \
         updated_at = now() \
         WHERE user_id = $1 AND id = $2 AND status = $10 \
         RETURNING id, user_id, title, description, due_at, remind_at, status, priority, tags, \
         created_at, updated_at",
    )
    .bind(user_id)
    .bind(task_id)
    .bind(patch.title.as_deref())
    .bind(patch.description.as_deref())
    .bind(patch.due_at.map(to_db))
    .bind(remind_at.map(to_db))
    .bind(patch.priority)
    .bind(patch.tags.clone())
    .bind(patch.status.map(TaskStatus::as_str))
    .bind(current.status.as_str())
    .fetch_optional(pool)
    .await?;

    match row {
        Some(row) => Ok(Some(task_from_row(&row)?)),
        // Статус изменился между чтением и записью — переход считаем неавторизованным.
        None => Err(DomainError::BadTransition {
            from: current.status,
            to: patch.status.unwrap_or(current.status),
        }
        .into()),
    }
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

/// Отобразить строку выборки в [`Task`].
fn task_from_row(row: &PgRow) -> Result<Task, TaskRepoError> {
    let status: String = row.try_get("status")?;
    Ok(Task {
        id: row.try_get("id")?,
        user_id: row.try_get("user_id")?,
        title: row.try_get("title")?,
        description: row.try_get("description")?,
        due_at: row.try_get("due_at")?,
        remind_at: row.try_get("remind_at")?,
        status: status.parse()?,
        priority: row.try_get("priority")?,
        tags: row.try_get("tags")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

/// Тип даты-времени, которым оперирует репозиторий (для удобства вызывающих).
pub type Timestamp = DateTime<Utc>;
