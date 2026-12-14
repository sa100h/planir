//! DTO категорий для Mini App (0.4.1).
//!
//! Здесь только контракт JSON: ответ списка категорий. Разбор и проверки
//! значений — в репозитории и маршруте.

use serde::Serialize;

use crate::categories::repo::Category;

/// Ответ `GET /api/v1/categories`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoriesResponse {
    /// Категории пользователя, отсортированы по имени.
    pub categories: Vec<Category>,
}

impl From<Vec<Category>> for CategoriesResponse {
    fn from(categories: Vec<Category>) -> Self {
        Self { categories }
    }
}
