//! HTTP-слой (P0-T5): роутер, health-эндпоинты, middleware.
//!
//! Бизнес-route-ы (Mini App API, webhook) добавляются в P1/P3/P4. Здесь каркас
//! (`/healthz`, `/readyz`) плюс группы маршрутов из `src/http/routes/`:
//! `routes::me` — профиль пользователя (P1-T2), `routes::tasks` — задачи
//! (P2-T2), `routes::webhook` — приём апдейтов Telegram (P3-T1).
//! Формы запросов/ответов живут в `src/http/dto/`, чтобы контракт JSON
//! не растворялся в обработчиках.
//!
//! Порядок: группы маршрутов подключаются ДО `.layer(...)`, поэтому
//! request-id, трейсинг и лимит тела действуют и на них (axum применяет слой
//! только к маршрутам, добавленным раньше вызова). Лимит запросов (P1-T3) тут
//! намеренно не подключается: `/healthz` и `/readyz` лимитировать нельзя, а
//! бизнес-группам нужна групповая валидация `initData`, иначе субъектом лимита
//! становится адрес прокси, а не пользователь (решение зафиксировано в отчёте
//! `docs/tasks/P2-T2.md`). Webhook ограничивать лимитом запросов тоже нельзя:
//! Telegram — не пользователь, и его всплеск апдейтов не должен получать 429.

pub mod dto;
pub mod middleware;
pub mod routes;

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{Value, json};
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::trace::TraceLayer;

use crate::bot::webhook::WebhookSettings;
use crate::error::AppError;
use crate::state::AppState;

/// Максимальный размер тела запроса — 128 КБ (P0-T5).
pub const BODY_LIMIT_BYTES: usize = 128 * 1024;

/// Собрать роутер приложения.
///
/// Порядок слоёв: снаружи — лимит тела, затем трейсинг, затем request-id.
pub fn router(state: AppState) -> Router {
    let mut app = Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .merge(routes::me::router())
        .merge(routes::tasks::router());

    // Webhook монтируется только при настроенном скрытом пути (P3-T1): без
    // конфигурации маршрута нет вовсе, поэтому «включить» приём апдейтов
    // перебором адресов невозможно, а опечатка в конфигурации видна в логе
    // сразу при старте.
    match WebhookSettings::from_config(state.config()) {
        Ok(Some(settings)) => {
            tracing::info!(
                path = settings.path(),
                "webhook: маршрут приёма апдейтов смонтирован"
            );
            app = app.merge(routes::webhook::router(&settings));
        }
        Ok(None) => {}
        Err(err) => {
            tracing::error!(error = %err, "webhook: не смонтирован — неверная конфигурация");
        }
    }

    app.layer(axum::middleware::from_fn(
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
