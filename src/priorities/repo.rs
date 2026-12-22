//! Доступ к данным модуля `priorities` (0.7.3).
//!
//! Только SQL и отображение строк в [`UserPriority`]. Макросы `sqlx::query!`
//! не используются намеренно: сборка и `cargo test` не должны требовать
//! `DATABASE_URL` в момент компиляции — тот же приём, что в `src/categories/repo.rs`.

use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row as _};
use uuid::Uuid;

use crate::error::AppError;

/// Пользовательская категория приоритета (строка таблицы `user_priorities`).
///
/// Ровно две категории на пользователя: позиции 0 и 1. Имя и негативное имя
/// хранятся как есть (человекочитаемо), но значения задач привязаны к `id`
/// категории — переименование ничего не меняет.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserPriority {
    /// Стабильный идентификатор категории.
    pub id: Uuid,
    /// Позиция (0 или 1) — ось матрицы.
    pub position: i16,
    /// Название позиции (как хранится в данных).
    pub name: String,
    /// Название «отрицательного» состояния (как хранится в данных).
    pub negative_name: String,
    /// Активна ли категория (неактивная — пустое состояние, СТП §7).
    pub is_active: bool,
}

/// Список категорий пользователя — создаёт их, если таблица пуста (best-effort seed).
///
/// Seed — ровно две дефолтные категории («срочно»/«важно»), если для пользователя
/// их нет; идемпотентно (ON CONFLICT DO NOTHING).
pub async fn list_or_seed(pool: &PgPool, user_id: Uuid) -> Result<Vec<UserPriority>, AppError> {
    // Сид дефолтов (идемпотентно).
    sqlx::query(
        "INSERT INTO user_priorities (user_id, position, name, negative_name, is_active) \
         VALUES ($1, 0, 'срочно', 'не срочно', TRUE) \
         ON CONFLICT (user_id, position) DO NOTHING",
    )
    .bind(user_id)
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO user_priorities (user_id, position, name, negative_name, is_active) \
         VALUES ($1, 1, 'важно', 'не важно', TRUE) \
         ON CONFLICT (user_id, position) DO NOTHING",
    )
    .bind(user_id)
    .execute(pool)
    .await?;

    let rows = sqlx::query(
        "SELECT id, position, name, negative_name, is_active FROM user_priorities \
         WHERE user_id = $1 ORDER BY position ASC",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;

    Ok(rows.iter().map(row_to_priority).collect())
}

fn row_to_priority(row: &PgRow) -> UserPriority {
    UserPriority {
        id: row.get("id"),
        position: row.get("position"),
        name: row.get("name"),
        negative_name: row.get("negative_name"),
        is_active: row.get("is_active"),
    }
}
