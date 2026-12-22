//! DTO приоритетов для Mini App (0.7.3).
//!
//! Здесь только контракт JSON: ответ списка категорий. Разбор и проверки
//! значений — в репозитории и маршруте.

use serde::Serialize;

use crate::priorities::repo::UserPriority;

/// Ответ `GET /api/v1/priorities`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrioritiesResponse {
    /// Категории пользователя, отсортированы по позиции.
    pub priorities: Vec<UserPriority>,
}

impl From<Vec<UserPriority>> for PrioritiesResponse {
    fn from(priorities: Vec<UserPriority>) -> Self {
        Self { priorities }
    }
}
