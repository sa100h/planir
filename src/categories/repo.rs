//! Доступ к данным модуля `categories` (0.4.1).
//!
//! Только SQL и отображение строк в [`Category`]. Макросы `sqlx::query!` не
//! используются намеренно: сборка и `cargo test` не должны требовать
//! `DATABASE_URL` в момент компиляции — тот же приём, что в `src/users/repo.rs`.
//!
//! SQL — статические литералы, значения — только bind-параметры: конкатенации
//! запросов строкой нет (инвариант `AGENTS.md`).

use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row as _};
use uuid::Uuid;

use crate::error::AppError;

/// Категория пользователя: строка справочника `categories`.
///
/// Категории — сущность, принадлежащая пользователю (`user_id`): именно её
/// имена берутся в форме редактирования и списке задач. Название хранится как
/// есть (как в теге задачи — `tags`), без слага/id, чтобы форма показывала
/// человекочитаемое имя.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Category {
    /// Идентификатор категории.
    pub id: Uuid,
    /// Человекочитаемое имя (как хранится в данных).
    pub name: String,
}

/// Список категорий пользователя — создаёт их из текущих тегов, если таблица
/// для пользователя пуста (best-effort seed).
///
/// Задел на пользовательские категории: запись в `categories` — это
/// будущий источник имён (и будущего редактирования), из которого агентские
/// и человеческие интерфейсы берут имена.
pub async fn list_or_seed(pool: &PgPool, user_id: Uuid) -> Result<Vec<Category>, AppError> {
    // Заполняем справочник из существующих тегов задач (один раз на пользователя).
    sqlx::query(
        "INSERT INTO categories (user_id, name) \
         SELECT DISTINCT t.user_id, trim(tag) \
         FROM tasks t \
         CROSS JOIN LATERAL unnest(t.tags) AS tag \
         WHERE t.user_id = $1 AND trim(tag) <> '' \
         ON CONFLICT (user_id, name) DO NOTHING",
    )
    .bind(user_id)
    .execute(pool)
    .await?;

    let rows = sqlx::query(
        "SELECT id, name FROM categories WHERE user_id = $1 ORDER BY name ASC",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await?;

    Ok(rows.iter().map(row_to_category).collect())
}

fn row_to_category(row: &PgRow) -> Category {
    Category {
        id: row.get("id"),
        name: row.get("name"),
    }
}
