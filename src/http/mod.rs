//! HTTP-слой (P0-T5): роутер, health-эндпоинты, middleware.
//!
//! Бизнес-route-ы (Mini App API, webhook) добавляются в P1/P3/P4 — здесь только
//! каркас: liveness/readiness, лимит тела, request-id, трейсинг.

pub mod middleware;
pub mod routing;
pub mod users;

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{Value, json};
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::trace::TraceLayer;

use crate::error::AppError;
use crate::state::AppState;

/// Максимальный размер тела запроса — 128 КБ (P0-T5).
pub const BODY_LIMIT_BYTES: usize = 128 * 1024;

/// Собрать роутер приложения.
///
/// Порядок слоёв: снаружи — лимит тела, затем трейсинг, затем request-id.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .layer(axum::middleware::from_fn(
            middleware::request_id::request_id,
        ))
        .layer(TraceLayer::new_for_http())
        .layer(RequestBodyLimitLayer::new(BODY_LIMIT_BYTES))
        .with_state(state)
}

/// Liveness: процесс жив, зависимости не проверяются.
async fn healthz() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

/// Readiness: 200, если PostgreSQL и Redis отвечают; иначе 503.
async fn readyz(State(state): State<AppState>) -> Result<Json<Value>, AppError> {
    state.readiness().await?;
    Ok(Json(json!({ "status": "ready" })))
}
