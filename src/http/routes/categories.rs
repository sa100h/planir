//! 0.4.1 · маршруты категорий для Mini App.
//!
//! - `GET /api/v1/categories` — список категорий пользователя; справочник
//!   заполняется из текущих тегов задач (best-effort seed), если таблица
//!   пуста.
//!
//! Все маршруты закрыты extractor'ом [`AuthUser`] (P1-T1): без валидного
//! `x-telegram-init-data` — 401, до обращения к БД. Категории — не PII, поэтому
//! согласие на обработку ПДн не проверяется (в отличие от `routes::tasks`).

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};

use crate::auth::AuthUser;
use crate::categories::repo;
use crate::error::AppError;
use crate::http::dto::category::CategoriesResponse;
use crate::http::routes::consented_profile;
use crate::state::AppState;

/// Группа маршрутов категорий (0.4.1).
pub fn router() -> Router<AppState> {
    Router::new().route("/api/v1/categories", get(list_categories))
}

/// `GET /api/v1/categories` — категории пользователя.
///
/// # Ошибки
/// `AppError::Database` — сбой БД.
async fn list_categories(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<CategoriesResponse>, AppError> {
    let profile = consented_profile(&state, &user).await?;
    let categories = repo::list_or_seed(state.pool(), profile.id).await?;
    Ok(Json(CategoriesResponse::from(categories)))
}
