//! Экпозиция Prometheus: фасад `metrics` + `metrics-exporter-prometheus` (P9-T2).
//!
//! Экспортёр рендит фасад в текст Prometheus. `install()` — best-effort: ставит global
//! recorder, если его ещё нет; worker-серvic продолжается работать, даже если exposition не включена.
//! `render()` — сериал (либо `None`, если recorder не установлен). `/metrics` отвечает 200 из
//! recorder; 503, если recorder не установлен.
//!
//! Кардинальность меток ограничена: `code` (код ответа, ~4) + `kind` (вид работ, 3) +
//! `connection_id` (N синхронизационных). `user_id`/`task_id` в метки не идут — взорвут
//! кардинальность. Гистограмма — дефолтные бакеты (правило `histogram_quantile` сам найдёт
//! `_bucket{le}`).
//!
//! Зависимость `metrics`/`metrics-exporter-prometheus` добавлена в §4 ТЗ по решению
//! владельца 24.10.2026 (Вариант A — стандартный путь).

use std::cell::OnceCell;
use std::sync::OnceLock;

use axum::body::Body;
use axum::http::StatusCode;
use axum::response::Response;
use http::HeaderValue;

use metrics_exporter_prometheus::PrometheusHandle;

// HANDLER — глобальный recorder (best-effort): OnceLock<OnceCell<PrometheusHandle>>. app ставит
// global recorder (server); worker ставит свой recorder (в отдельном процессе) — queue-depth +
// sync-failures экспонируются независимо (у каждого свой global recorder).
static HANDLER: OnceLock<OnceCell<PrometheusHandle>> = OnceLock::new();

/// Установить global recorder (best-effort). Если recorder уже установлен — повторная установка
/// noop. worker ставит свой recorder (в отдельном процессе).
pub fn install() -> Result<(), String> {
    let cells = HANDLER.get_or_init(|| OnceCell::new());
    cells.try_install(make_recorder()).map_err(|e| e.to_string())
}

/// Собрать `PrometheusHandle` (best-effort).
fn make_recorder() -> Result<PrometheusHandle, String> {
    metrics_exporter_prometheus::PrometheusBuilder::new()
        .install_recorder()
        .map_err(|e| e.to_string())
}

/// Отдать сериал либо `None`, если recorder не установлен (server без install()).
pub fn render() -> Option<String> {
    HANDLER
        .get()
        .and_then(|cells| cells.get())
        .map(|handle| handle.render())
}

/// Отдать сериал как axum `Response` (200 + сериал; либо 503, если recorder не установлен).
///
/// Единая точка для `GET /metrics` (server) и worker-слушателя (jobs): `get(plannir::metrics::handle)`.
pub fn handle() -> Response {
    match render() {
        Some(text) => {
            let mut resp = Response::new(Body::from(text));
            resp.headers_mut()
                .insert("content-type", HeaderValue::from_static("text/plain; version=0.0.4"));
            resp
        }
        None => Response::from(StatusCode::SERVICE_UNAVAILABLE),
    }
}

// --- точки записи пяти метрик по контракту P9-T1 (имена не переименовывать).

// web-хендлер: счётчик запросов по коду ответа (для `Webhook401Spike`). `code` — фактический код
// ответа (200/404/500/403; 401 не возникает — плохой secret → 403).
pub fn record_webhook(code: StatusCode) {
    let code = code.as_u16().to_string();
    metrics::counter!("planner_webhook_requests_total", "code" => code).increment(1);
}

// web-хендлер: гистограмма длительности запросов (для `HttpP95Slow`). дефолтные бакеты.
pub fn record_http_duration_secs(secs: f64) {
    metrics::histogram!("planner_http_request_duration_seconds").record(secs);
}

// бот: счётчик принятых апдейтов (для `TelegramUpdatesSilent`).
pub fn record_telegram_updates(n: u64) {
    metrics::counter!("planner_telegram_updates_total").increment(n);
}

// jobs: глубина очереди по видам (gauge, для `JobsQueueDepthHigh`).
pub fn record_jobs_queue_depth(kind: &str, depth: u64) {
    metrics::gauge!("planner_jobs_queue_depth", "kind" => kind.to_string()).set(depth as f64);
}

// sync: счётчик неудачных синхронизаций по `connection_id` (для `CalendarSyncFailures`).
pub fn record_calendar_sync_failure(connection_id: &str) {
    metrics::counter!(
        "planner_calendar_sync_failures_total",
        "connection_id" => connection_id.to_string()
    )
    .increment(1);
}
