//! HTTP-слой (P0-T5): роутер, health-эндпоинты, middleware.
//!
//! Бизнес-route-ы (Mini App API, webhook) добавляются в P1/P3/P4. Здесь каркас
//! (`/healthz`, `/readyz`) плюс группы маршрутов из `src/http/routes/`:
//! `routes::me` — профиль пользователя (P1-T2), `routes::tasks` — задачи
//! (P2-T2), `routes::webhook` — приём апдейтов Telegram (P3-T1).
//! Формы запросов/ответов живут в `src/http/dto/`, чтобы контракт JSON
//! не растворялся в обработчиках. Отказы разбора тела приводятся к общей
//! обёртке ошибок экстрактором `reject::JsonBody` (P2-T2c).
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
pub mod reject;
pub mod routes;
pub mod static_files;

use axum::body::Body;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{Value, json};
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::trace::TraceLayer;

use crate::bot::webhook::WebhookSettings;
use crate::error::AppError;
use crate::state::AppState;
use crate::voice::intake::MAX_AUDIO_BYTES;

/// Максимальный размер тела запроса — 128 КБ (P0-T5).
pub const BODY_LIMIT_BYTES: usize = 128 * 1024;

/// Запас на multipart-обёртку (границы и заголовки частей), байты.
pub const VOICE_MULTIPART_OVERHEAD_BYTES: usize = 1024 * 1024;

/// Предел тела `POST /api/v1/voice`: аудио ≤ 50 МБ плюс запас (P4-T2).
///
/// Голосовая группа несёт свой `RequestBodyLimitLayer` и `DefaultBodyLimit`,
/// поэтому тела остальных маршрутов по-прежнему ограничены
/// [`BODY_LIMIT_BYTES`], а webhook вдобавок читает тело явным `to_bytes`.
pub const VOICE_BODY_LIMIT_BYTES: usize = MAX_AUDIO_BYTES as usize + VOICE_MULTIPART_OVERHEAD_BYTES;

/// Собрать роутер приложения.
///
/// Порядок слоёв: снаружи — лимит тела, затем трейсинг, затем request-id.
/// Лимиты тела применяются к группам маршрутов **до** их слияния, поэтому у
/// голосового приёма предел свой (50 МБ), а у остальных — каркасный 128 КБ.
pub fn router(state: AppState) -> Router {
    let mut app = Router::new()
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        // P9-T2: экспозиция метрики Prometheus (один маршрут, никаких новых групп).
        .route("/metrics", get(metrics_handler))
        .merge(routes::me::router())
        .merge(routes::tasks::router())
        .merge(routes::calendars::router())
        .merge(routes::confirmations::router())
        // P8-T1: `DELETE /api/v1/me` (задача удаления данных) и публичная
        // страница политики `/privacy-policy`. Метод `delete` на `me` не
        // конфликтует с `get`/`put` группы профиля: axum сливает
        // method-роутеры одного пути.
        .merge(routes::privacy::router())
        // P8-T2: админ-маршруты (`src/admin/routes.rs`) — доступ по allowlist'у
        // из конфигурации, каждый вход (и отказ) ложится в `audit_log`.
        .merge(crate::admin::routes::router());

    // Статика Mini App (карта t_602d3a3b): fallback отдаёт сборку `web/dist`.
    // Пути API, webhook, `/healthz`, `/readyz` и `/privacy-policy` смонтированы
    // выше, поэтому статика отвечает только на то, что роутер не разобрал:
    // существующий файл (в том числе `/` → `index.html`), путь без расширения →
    // `index.html` (SPA) и путь с расширением → 404. Каталога нет — один WARN
    // при старте и 404 на всё: стенд без собранного фронта поднимается.
    app = app.fallback_service(static_files::route(&state));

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

    // Группа каркаса и прикладных маршрутов: тело ≤ 128 КБ.
    let base = app.layer(RequestBodyLimitLayer::new(BODY_LIMIT_BYTES));

    // Приём аудио (P4-T2): своё ограничение тела — `DefaultBodyLimit` для
    // extractor'а `Multipart` и `RequestBodyLimitLayer` для потока запроса.
    let voice = routes::voice::router()
        .layer(axum::extract::DefaultBodyLimit::max(VOICE_BODY_LIMIT_BYTES))
        .layer(RequestBodyLimitLayer::new(VOICE_BODY_LIMIT_BYTES));

    base.merge(voice)
        .layer(axum::middleware::from_fn(
            middleware::request_id::request_id,
        ))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

/// Liveness: процесс жив, зависимости не проверяются.
async fn healthz() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

/// Readiness: 200, если PostgreSQL и Redis отвечают; иначе 503.
async fn readyz(State(state): State<AppState>) -> Result<Json<Value>, AppError> {
    state.readiness().await?;
    Ok(Json(json!({ "status": "ready" })));
}

/// `GET /metrics` — сериал Prometheus для скрейпа (P9-T2).
///
/// Отдаёт сериал из установленного global recorder (см. `src/metrics/mod.rs`). Если recorder
/// не установлен (например, испытание без `install()`) — 503 (наблюдаемость недоступна).
///
/// Формат `text/plain; version=0.0.4` — как Prometheus ожидает; секреты (токены, body) не
/// входят в метрики, карнальность меток ограничена (см. `src/metrics/mod.rs`).
pub(crate) async fn metrics_handler() -> Response {
    let (status, text) = match crate::metrics::render() {
        Some(text) => (StatusCode::OK, text),
        None => (
            StatusCode::SERVICE_UNAVAILABLE,
            "metrics: recorder not installed\n".to_owned(),
        ),
    };
    Response::from_parts(
        axum::http::response::Parts {
            status,
            ..Default::default()
        },
        Body::from(text),
    )
}
