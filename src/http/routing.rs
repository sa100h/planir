//! Связывание конечных точек /api/v1/me с роутером (P1-T2).
//!
//! Единый префикс `/api/v1/me` (см. `API_VERSION` в `users`), метод определяет
//! конечную точку:
//! - `GET`    → `users::get_me` — профиль/настройки (200/401/403);
//! - `PUT`    → `users::put_me` — обновление профиля (200/401/403/422);
//! - `DELETE` → `users::delete_me` — удаление аккаунта (204/401/404).
//!
//! `/api/v1/me/:id` (по UUID) используется для `DELETE`, если в будущем
//! потребуется явное указание id; стандартный путь — `/api/v1/me`.

use axum::routing::{delete, get, put};
use axum::{Router, Route};

use crate::state::AppState;

use super::routes::users;

/// Маршрут для `/api/v1/me` (GET/PUT/DELETE).
fn users_me_router() -> Route {
    Router::new()
        .route("", get(users::get_me).put(users::put_me))
        .route("/:id", delete(users::delete_me))
}

/// Собрать роутер с бизнес-конечными точками P1-T2.
///
/// Префикс `/api/v1` общий для всех бизнес-эндпоинтов (см. `API_VERSION`).
pub fn users_router() -> Router {
    Router::new().route(
        "/api/v1/me",
        users_me_router(),
    ).with_state(AppState::default())
}
