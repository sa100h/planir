//! 0.7.3 · маршруты пользовательских приоритетов.
//!
//! - `GET /api/v1/priorities` — список категорий пользователя (две оси);
//!   справочник заполняется из дефолтов, если таблица пуста.
//!
//! Все маршруты закрыты extractor'ом [`AuthUser`] (P1-T1): без валидного
//! `x-telegram-init-data` — 401, до обращения к БД. Доступ к справочнику
//! требует согласия на обработку ПДн ([`consented_profile`]) — без него 403.

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};

use crate::auth::AuthUser;
use crate::error::AppError;
use crate::http::dto::priority::PrioritiesResponse;
use crate::http::routes::consented_profile;
use crate::state::AppState;

/// Группа маршрутов приоритетов (0.7.3).
pub fn router() -> Router<AppState> {
    Router::new().route("/api/v1/priorities", get(list_priorities))
}

/// `GET /api/v1/priorities` — категории пользователя.
///
/// # Ошибки
/// `AppError::Database` — сбой БД.
async fn list_priorities(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<PrioritiesResponse>, AppError> {
    let profile = consented_profile(&state, &user).await?;
    let priorities = crate::priorities::repo::list_or_seed(state.pool(), profile.id).await?;
    Ok(Json(PrioritiesResponse::from(priorities)))
}
