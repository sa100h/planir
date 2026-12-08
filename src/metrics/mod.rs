//! Экспозиция Prometheus: фасад `metrics` + `metrics-exporter-prometheus` (P9-T2).
//!
//! Экспортёр рендит фасад в текст Prometheus. `install()` — best-effort: ставит global
//! recorder, если его ещё нет; сервис продолжает работать, даже если exposition не включена.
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

use std::sync::OnceLock;

use axum::body::Body;
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use metrics_exporter_prometheus::PrometheusHandle;

// HANDLER — глобальный recorder (best-effort): `OnceLock<PrometheusHandle>`. app ставит
// global recorder (server); worker ставит свой recorder (в отдельном процессе) — queue-depth +
// sync-failures экспонируются независимо (у каждого свой global recorder).
static HANDLER: OnceLock<PrometheusHandle> = OnceLock::new();

/// Установить global recorder (best-effort). Если recorder уже установлен — повторная установка
/// noop. worker ставит свой recorder (в отдельном процессе).
pub fn install() -> Result<(), String> {
    if HANDLER.get().is_some() {
        return Ok(());
    }
    let handle = make_recorder()?;
    // Проигранная гонка `set` не ошибка: recorder уже стоит, цель достигнута.
    let _ = HANDLER.set(handle);
    Ok(())
}

/// Границы бакетов гистограммы длительности HTTP-запросов (секунды).
///
/// Без явных бакетов экспортёр рендерит гистограммы как summary (квантили без
/// `_bucket{le}`), и правило `HttpP95Slow` с `histogram_quantile(... _bucket[5m])`
/// не находит серий. Границы покрывают диапазон «быстро → медленно» вокруг
/// порога правила (1 с) и совпадают с привычными prometheus-дефолтами.
const HTTP_DURATION_BUCKETS: [f64; 11] = [
    0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0,
];

/// Собрать `PrometheusHandle` (best-effort).
fn make_recorder() -> Result<PrometheusHandle, String> {
    metrics_exporter_prometheus::PrometheusBuilder::new()
        .set_buckets(&HTTP_DURATION_BUCKETS)
        .map_err(|e| e.to_string())?
        .install_recorder()
        .map_err(|e| e.to_string())
}

/// Отдать сериал либо `None`, если recorder не установлен (сервис без `install()`).
pub fn render() -> Option<String> {
    HANDLER.get().map(|handle| handle.render())
}

/// Отдать сериал как axum `Response` (200 + сериал; либо 503, если recorder не установлен).
///
/// Единая точка для `GET /metrics` (server) и worker-слушателя (jobs):
/// `get(plannir::metrics::handle)`.
pub async fn handle() -> Response {
    match render() {
        Some(text) => {
            let mut resp = Response::new(Body::from(text));
            resp.headers_mut().insert(
                "content-type",
                HeaderValue::from_static("text/plain; version=0.0.4"),
            );
            resp
        }
        None => {
            let mut resp = Response::new(Body::empty());
            *resp.status_mut() = StatusCode::SERVICE_UNAVAILABLE;
            resp
        }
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

// STT: счётчик неудач распознавания (для `SttFailures`). Ошибка STT — это либо 4xx
// (битый файл, неверный MIME → Permanent, одна попытка), либо 429/5xx (Transient,
// истертое число попыток). Метка `code` ограничена: 4xx/5xx — 2 класса, кардинальность не рвёт.
pub fn record_stt_failure(is_server_error: bool) {
    let bucket = if is_server_error { "server" } else { "client" };
    metrics::counter!("planner_stt_failures_total", "code" => bucket.to_string())
        .increment(1);
}
