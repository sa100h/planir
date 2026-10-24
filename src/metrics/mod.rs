//! Экспозиция метрик «Планира» в формат Prometheus для `GET /metrics` (P9-T2).
//!
//! [`metrics`] (фасад `counter`/`gauge`/`histogram`) + [`metrics-exporter-prometheus`] (0.18)
//! для рендера в формат Prometheus. Точки записи — `src/http/routes/webhook.rs` (webhook +
//! длительность), `src/jobs/worker.rs` (глубина очереди), `src/calendar/sync.rs` (ошибки
//! синхронизации), `src/bot/webhook.rs` (принятые апдаты).
//!
//! Global recorder устанавливается [`install()`] (вызывается в `server.rs` и `jobs.rs`);
//! `/metrics` рендерится из установленного [`PrometheusHandle`]. Если recorder не установлен
//! (например, испытание без `install()`) — фасад руется в NoOpRecorder: метрики не пишутся,
//! но и не паничат.

use std::sync::{OnceCell, OnceLock};

use axum::http::StatusCode;
use metrics_exporter_prometheus::PrometheusHandle;

/// Глобальный recorder (устанавливается [`install()`]).
static RECORDER: OnceLock<OnceCell<PrometheusHandle>> = OnceLock::new();

/// Установить глобальный recorder (best-effort). Однократный вызов — в `server.rs`/`jobs.rs`.
///
/// Возвращает `Err`, если recorder уже установлен (второй раз) или не удалось построить —
/// НЕ паничит: сервер/воркер продолжают работу без экспонирования (наблюдаемость ограничена,
/// но падение не вызывает).
pub fn install() -> Result<(), String> {
    // Уже установлен? Зарегистрировать нули и вернуться.
    if let Some(cell) = RECORDER.get() {
        if let Some(handle) = cell.get() {
            register_zero(handle);
            return Ok(());
        }
    }
    // Впервые: установить глобальный recorder (без HTTP-экспортёра — `default-features = false`).
    let handle = metrics_exporter_prometheus::PrometheusBuilder::new()
        .install_recorder()
        .map_err(|err| format!("metrics-exporter-prometheus: {err}"))?;
    // Сохранить handle. Если параллельно уже установлен — вернуть Err (не паничить).
    let cell = RECORDER.get_or_init(|| OnceCell::new());
    if cell.set(handle.clone()).is_err() {
        return Err("metrics: recorder уже установлен".to_string());
    }
    // Зарегистрировать нулевые значения всех пяти метрик: иначе `/metrics` их не покажет
    // (правила на пустых сериях молчат), а `HttpP95Slow`/`JobsQueueDepthHigh` не запустятся.
    register_zero(&handle);
    // Background-upkeep (bounding buckets) — cardinality здесь ограничена, но дёшево.
    spawn_upkeep(handle.clone());
    Ok(())
}

/// Отрисовать сериал в формат Prometheus (из global recorder).
///
/// Возвращает `None`, если recorder не установлен (например, испытание без `install()`):
/// `/metrics` вернёт 503 (см. `src/http/mod.rs`).
pub fn render() -> Option<String> {
    RECORDER
        .get()
        .and_then(|cell| cell.get())
        .map(|handle| handle.render())
}

/// Зарегистрировать нулевые значения всех пяти метрик (чтобы `/metrics` показал все 5 имён
/// сразу, ещё до первого запроса — иначе правила на пустых сериях молчат).
///
/// Реальные значения записываются точками съёма (webhook/worker/sync); здесь — стартовые нули,
/// которые никогда не срабатывают как алерты (все значения ≤ 0).
fn register_zero(handle: &PrometheusHandle) {
    // planner_webhook_requests_total{code} — код ответа (Ok). `code="401"` в правиле мёртв:
    // webhook отдаёт 403 (плохой secret_token), см. отчёт P9-T2 (рекомендация — сменить на 403).
    metrics::counter!("planner_webhook_requests_total")
        .with([metrics::Label::new("code", "ok")])
        .absolute(0.0);

    // planner_telegram_updates_total — принятые апдаты (старт 0).
    metrics::counter!("planner_telegram_updates_total").absolute(0.0);

    // planner_http_request_duration_seconds — гистома (один стартовый семпл — имя в `/metrics`).
    metrics::histogram!("planner_http_request_duration_seconds").record(0.0);

    // planner_jobs_queue_depth — gauge (старт 0; лейблы `kind` ставит worker).
    metrics::gauge!("planner_jobs_queue_depth").value(0.0);

    // planner_calendar_sync_failures_total{connection_id} — синхронизации (старт 0,
    // connection_id — сентinel «нет синхронизаций»).
    metrics::counter!("planner_calendar_sync_failures_total")
        .with([metrics::Label::new("connection_id", "__none__")])
        .absolute(0.0);
}

/// Background-поток: `run_upkeep()` каждые 60 с (bounding buckets; cardinality здесь ограничена).
fn spawn_upkeep(handle: PrometheusHandle) {
    if let Ok(thread) = std::thread::Builder::new()
        .spawn(move || loop {
            handle.run_upkeep();
            std::thread::sleep(std::time::Duration::from_secs(60));
        })
    {
        thread.detach();
    }
}

/// planner_webhook_requests_total{code} — счётчик по коду ответа (после обработки запроса).
pub fn record_webhook_requests(code: StatusCode) {
    let value = code.as_str(); // &str (например, "200", "403", "404").
    metrics::counter!("planner_webhook_requests_total")
        .with([metrics::Label::new("code", value.to_string())])
        .increment(1);
}

/// planner_http_request_duration_seconds — длительность обработки запроса (гистома, для P95).
pub fn record_request_duration(duration_secs: f64) {
    metrics::histogram!("planner_http_request_duration_seconds").record(duration_secs);
}

/// planner_telegram_updates_total — принятые (обработанные) апдаты.
pub fn record_telegram_update() {
    metrics::counter!("planner_telegram_updates_total").increment(1);
}

/// planner_jobs_queue_depth — глубина очереди по виду работ (gauge).
pub fn record_queue_depth(kind: &str, depth: i64) {
    metrics::gauge!("planner_jobs_queue_depth")
        .with([metrics::Label::new("kind", kind.to_string())])
        .value(depth as f64);
}

/// planner_calendar_sync_failures_total{connection_id} — неудачные синхронизации.
pub fn record_sync_failure(connection_id: &str) {
    metrics::counter!("planner_calendar_sync_failures_total")
        .with([metrics::Label::new("connection_id", connection_id.to_string())])
        .increment(1);
}
