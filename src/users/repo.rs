//! Уровень доступа к данным для `users` (P1-T2).
//!
//! Repository-слой: только SQL. CRUD-операции над таблицей `users` — выгрузка
//! записи и обновление колонок (`first_name`, `language`, `consent_at`,
//! `reminder_offset_min`, `notify_enabled`).

use sqlx::PgPool;

use crate::error::AppError;

/// Trait доступа к данным `users`. Реализация — `SqlxUsersRepo`.
///
/// All SQL — текст-литералы (без динамической сборки), чтобы `cargo test` работал
/// без `DATABASE_URL` на этапе компиляции (`query!`-макро не используется).
#[async_trait::async_trait]
pub trait UsersRepo: Send + Sync {
    /// Находит пользователя по `tg_user_id` (их один).
    async fn find_by_tg(&self, tg_user_id: i64) -> Result<Option<super::dto::UserRecord>, AppError>;

    /// Находит пользователя по UUID PK.
    async fn find_by_id(&self, id: &uuid::Uuid) -> Result<Option<super::dto::UserRecord>, AppError>;

    /// Находит или создаёт пользователя при первом заходе (bootstrap).
    ///
    /// Вставляется строка с NULL-согласием; `first_name` и язык пустые —
    /// PII не собираются без согласия (AC «Приватность»).
    async fn find_or_boot(&self, tg_user_id: i64) -> Result<super::dto::UserRecord, AppError>;

    /// Обновляет поля профиля: `first_name` (при согласии), язык, смещение
    /// дефолного напоминания, флаги уведомлений и согласия.
    ///
    /// Возвращает обновлённую запись.
    async fn update_profile(
        &self,
        id: &uuid::Uuid,
        first_name: Option<String>,
        language: Option<String>,
        reminder_offset_min: Option<i32>,
        notify_enabled: Option<bool>,
        consent_at: Option<chrono::DateTime<chrono::Utc>>,
    ) -> Result<super::dto::UserRecord, AppError>;
}

/// SQLx-реализация `UsersRepo`.
#[derive(Clone)]
pub struct SqlxUsersRepo {
    pool: PgPool,
}

impl SqlxUsersRepo {
    /// Создаёт repository из пула.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait::async_trait]
impl UsersRepo for SqlxUsersRepo {
    async fn find_by_tg(&self, tg_user_id: i64) -> Result<Option<super::dto::UserRecord>, AppError> {
        let row = sqlx::query(
            "SELECT id, tg_user_id, first_name, language, consent_at, \
             reminder_offset_min, notify_enabled, created_at, updated_at \
             FROM users WHERE tg_user_id = $1",
        )
        .bind(tg_user_id)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(super::dto::UserRecord::from_row))
    }

    async fn find_by_id(
        &self,
        id: &uuid::Uuid,
    ) -> Result<Option<super::dto::UserRecord>, AppError> {
        let row = sqlx::query(
            "SELECT id, tg_user_id, first_name, language, consent_at, \
             reminder_offset_min, notify_enabled, created_at, updated_at \
             FROM users WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(super::dto::UserRecord::from_row))
    }

    async fn find_or_boot(&self, tg_user_id: i64) -> Result<super::dto::UserRecord, AppError> {
        let now = chrono::Utc::now();

        // Вставляем нового пользователя с NULL-согласием (PII не собираем без согласия).
        // Если запись уже есть — делает no-op (conflict -> не блокируем).
        sqlx::query(
            "INSERT INTO users (tg_user_id, first_name, language, consent_at, \
             reminder_offset_min, notify_enabled, created_at, updated_at) \
             VALUES ($1, NULL, NULL, NULL, $2, $3, $4, $4) \
             ON CONFLICT (tg_user_id) DO NOTHING",
        )
        .bind(tg_user_id)
        .bind(DEFAULT_OFFSET_MINUTES)
        .bind(true)
        .bind(now)
        .execute(&self.pool)
        .await?;

        // Выгружаем результат — bootstrap или уже существующая запись.
        self.find_by_tg(tg_user_id)
            .await
            .map(|o| o.ok_or_else(|| AppError::Internal))
    }

    async fn update_profile(
        &self,
        id: &uuid::Uuid,
        first_name: Option<String>,
        language: Option<String>,
        reminder_offset_min: Option<i32>,
        notify_enabled: Option<bool>,
        consent_at: Option<chrono::DateTime<chrono::Utc>>,
    ) -> Result<super::dto::UserRecord, AppError> {
        let now = chrono::Utc::now();

        // Обновляем только переданные поля. `first_name` меняем всегда, но
        // PII не сохраняем без `consent_at` (см. AC «Приватность»).
        sqlx::query(
            "UPDATE users SET \
             first_name = COALESCE($2, first_name), \
             language = COALESCE($3, language), \
             reminder_offset_min = COALESCE($4, reminder_offset_min), \
             notify_enabled = COALESCE($5, notify_enabled), \
             consent_at = COALESCE($6, consent_at), \
             updated_at = $7 \
             WHERE id = $1",
        )
        .bind(id)
        .bind(first_name)
        .bind(language)
        .bind(reminder_offset_min)
        .bind(notify_enabled)
        .bind(consent_at)
        .bind(now)
        .execute(&self.pool)
        .await?;

        self.find_by_id(id).await
    }
}
