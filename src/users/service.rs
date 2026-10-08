//! Уровень сервиса для `users` (P1-T2).
//!
//! Facade-слой: логики-мосты над repository. Bootstrap при первом заходе,
//! проверка/установка согласия (AC «403 без согласия») и валидация смещения
//! напоминания (AC «Дефолтые напоминания в PROTECTED переписке»).

use std::sync::Arc;

use crate::auth::AuthUser;
use crate::error::AppError;
use super::dto::UserRecord;
use super::repo::UsersRepo;

/// Сервис работы с пользователем (facade над `UsersRepo`).
#[derive(Clone)]
pub struct ProfileService {
    repo: Arc<UsersRepo>,
}

impl ProfileService {
    /// Создаёт сервис из repository.
    pub fn new(repo: UsersRepo) -> Self {
        Self {
            repo: Arc::new(repo),
        }
    }

    /// Accessor к repository.
    pub fn repo(&self) -> &UsersRepo {
        &self.repo
    }

    /// Находит или делает bootstrap-пользователя по `tg_user_id`.
    ///
    /// При первом заходе вставляется NULL-согласие (PII не собираем без согласия).
    pub async fn find_or_boot(&self, tg_user_id: i64) -> Result<UserRecord, AppError> {
        self.repo.find_or_boot(tg_user_id).await
    }

    /// Проверяет согласие пользователя и возвращает запись, или `403`.
    ///
    /// Если `consent_at` NULL — пользователь ещё не согласовал обработку данных,
    /// возвращаем 403 (AC «403 без согласия»).
    pub async fn require_consent(&self, record: &UserRecord) -> Result<UserRecord, AppError> {
        if record.consent_at.is_none() {
            return Err(AppError::Forbidden(
                "Нужно согласие на обработку данных".to_string(),
            ));
        }
        Ok(record.clone())
    }

    /// Собирает ответ `/me`: сначала bootstrap (найти или вставить), потом
    /// проверить согласие. Возвращает 403, если согласие не дано.
    pub async fn me_for_user(&self, auth: &AuthUser) -> Result<UserRecord, AppError> {
        let record = self.find_or_boot(auth.id).await?;
        self.require_consent(&record).await
    }

    /// Удаляет аккаунт по UUID (AC «Удаление аккаунта» `DELETE /me`).
    ///
    /// Возвращает `true`, если строка была удалена.
    pub async fn delete(&self, id: &uuid::Uuid) -> Result<bool, AppError> {
        use sqlx::Row;
        let row = sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(id)
            .execute(&self.repo())
            .await?;
        Ok(row.rows_affected() > 0)
    }
}

/// Валидация смещения напоминания: диапазон 0..=10080 (неделя в минутах).
///
/// Возвращает очищенное значение или `422`.
pub fn validate_offset(offset: Option<i32>) -> Result<i32, AppError> {
    match offset {
        None => Ok(crate::users::DEFAULT_OFFSET_MINUTES),
        Some(v) if (crate::users::MIN_OFFSET_MINUTES..=crate::users::MAX_OFFSET_MINUTES).contains(&v) =>
        {
            Ok(v)
        }
        Some(v) => Err(AppError::UnprocessableEntity(format!(
            "смещение выходов за пределы {MIN}..={MAX} мин",
            MIN = crate::users::MIN_OFFSET_MINUTES,
            MAX = crate::users::MAX_OFFSET_MINUTES,
        ))),
    }
}
