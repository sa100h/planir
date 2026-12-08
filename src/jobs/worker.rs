//! Реестр обработчиков и цикл воркер-процесса (P4-T1).
//!
//! Обработчик — объект, который умеет выполнить полезную нагрузку задачи своего
//! `kind`. Интерфейс намеренно без `async-trait`: его нет в утверждённом списке
//! зависимостей (§4 ТЗ), поэтому `async`-метод выражен возвратом
//! `Pin<Box<dyn Future + Send>>` через [`JobFuture`].
//!
//! Цикл воркер-процесса: тик [`run_once`] берёт пачку задач и обрабатывает их,
//! затем пауза с джиттером — без busy-loop. Во время остановки новые задачи не
//! берутся, а уже начатые доводятся: дренаж держит [`crate::shutdown::Guard`].

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use sqlx::postgres::PgPool;

use crate::error::AppError;
use crate::jobs::queue;
use crate::shutdown::{DRAIN_TIMEOUT, Shutdown};

/// Отказ обработчика.
///
/// Деление важно для очереди: `Permanent` не зависит от attempts, поэтому задача
/// уходит в `failed` сразу, а `Transient` даёт `max_attempts` attempts с
/// экспоненциальной задержкой.
///
/// Поле `status` — HTTP-код,который вызвал отказ: `Some(415)` — STT вернула 415
/// (код имеет отношение), `None` —код не имеет отношения (нет обработчика, сбой
/// БД, истчение аренды): такой код лишь пометка в `jobs.response_code`, не факт о
/// внешнем ответе (наружные ответы формируются роутером, не очередью).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JobError {
    /// Временный сбой (сеть, недоступная зависимость) — задачу повторить.
    ///
    /// `status` — HTTP-код отказа (для `Transient` обычно `None`): задачу
    /// повторяют, код в `jobs.response_code` лишь помечает строку.
    Transient { reason: String, status: u16 },
    /// Невосставимый отказ (битые данные, нет смысла повторять) — сразу `failed`.
    ///
    /// `status` — тот самый код: например, STT вернула `415` → задача уходит
    /// `failed` именно с `response_code = 415`.
    Permanent { reason: String, status: u16 },
}

impl std::fmt::Display for JobError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Transient { reason, .. } | Self::Permanent { reason, .. } => {
                write!(f, "{reason}")
            }
        }
    }
}

impl JobError {
    /// Отказ, который не зависит от attempts — задача уходит в `failed` сразу,
    /// а `Transient` даёт `max_attempts` attempts с экспоненциальной задержкой.
    pub fn is_permanent(&self) -> bool {
        matches!(self, Self::Permanent { .. })
    }

    /// Временный сбой: задачу получает ещё попытку.
    pub fn transient(reason: impl Into<String>) -> Self {
        Self::Transient {
            reason: reason.into(),
            status: 500,
        }
    }

    /// Невосставимый отказ: повторять не нужно.
    pub fn permanent(reason: impl Into<String>) -> Self {
        Self::Permanent {
            reason: reason.into(),
            status: 500,
        }
    }

    /// Отказ с HTTP-кодом, который вызвал (4xx/5xx) — например `415` для битого webm:
    /// задача уходит `failed` именно с этим кодом, а не с «внутренним» (500).
    pub fn with_status(reason: impl Into<String>, status: u16) -> Self {
        Self::Permanent {
            reason: reason.into(),
            status,
        }
    }

    /// Код ответа (внутренний `500`, если код не задали).
    pub fn status_code(&self) -> axum::http::StatusCode {
        axum::http::StatusCode::from_u16(self.code_u16())
            .unwrap_or(axum::http::StatusCode::INTERNAL_SERVER_ERROR)
    }

    /// Код ответа как `u16` (`None`, если не задали — дефолт `500`). Читается
    /// [`JobError::status_code`].
    pub fn status_code_u16(&self) -> Option<i32> {
        // Дефолт — 500 (внутренний сбой, не внешний HTTP-ответ): в jobs.response_code
        // он не пишется, поэтому None. Реальный код STT (4xx/5xx) — записывается.
        let code = self.code_u16();
        if code == 500 { None } else { Some(code as i32) }
    }

    /// Внутренний код (`500` по умолчанию).
    fn code_u16(&self) -> u16 {
        match self {
            Self::Transient { status, .. } | Self::Permanent { status, .. } => *status,
        }
    }
}
/// Будущее работы обработчика.
///
/// Пинованный бокс — вместо `async-trait` (нет в §4 ТЗ).
pub type JobFuture<'a> = Pin<Box<dyn Future<Output = Result<(), JobError>> + Send + 'a>>;

/// Обработчик одного типа задач (`kind`).
pub trait JobHandler: Send + Sync {
    /// Выполнить задачу. Полезная нагрузка — JSON из колонки `payload`.
    fn handle<'a>(&'a self, payload: Value) -> JobFuture<'a>;
}

/// Реестр обработчиков: `kind` → обработчик.
///
/// Неизвестный `kind` не паника и не «тихое» зависание: задача помечается
/// `failed` с понятным `last_error` (см. [`run_once`]).
#[derive(Default)]
pub struct Handlers {
    registry: HashMap<String, Arc<dyn JobHandler>>,
}

impl Handlers {
    /// Пустой реестр: конкретные обработчики подключают на следующих этапах.
    pub fn new() -> Self {
        Self::default()
    }

    /// Зарегистрировать обработчик для `kind` (повторная запись заменяет).
    pub fn register(&mut self, kind: impl Into<String>, handler: Arc<dyn JobHandler>) -> &mut Self {
        self.registry.insert(kind.into(), handler);
        self
    }

    /// Обработчик для `kind`, если он есть.
    pub fn get(&self, kind: &str) -> Option<Arc<dyn JobHandler>> {
        self.registry.get(kind).map(Arc::clone)
    }

    /// Сколько `kind` зарегистрировано.
    pub fn len(&self) -> usize {
        self.registry.len()
    }

    /// Реестр пуст (воркер работает, но обработать ничего не может).
    pub fn is_empty(&self) -> bool {
        self.registry.is_empty()
    }
}

/// Параметры цикла воркера.
#[derive(Debug, Clone)]
pub struct RunConfig {
    /// Сколько задач берём за тик.
    pub batch: i64,
    /// На сколько берём аренду.
    pub lease: Duration,
    /// Как часто продлевать аренду долгой задачи (должно быть меньше `lease`).
    pub heartbeat: Duration,
    /// Пауза на пустом тике.
    pub idle: Duration,
    /// Верхняя граница случайной добавки к паузе (разводит несколько воркеров).
    pub idle_jitter: Duration,
    /// Виды задач, которые берёт этот воркер; пусто — все (как в проде).
    ///
    /// Нужен испытаниям: таблица `jobs` общая на весь прогон
    /// `cargo test --workspace`, и тик без фильтра забрал бы строки соседних
    /// наборов, а неизвестный вид помечается `failed` (`run_once`) — чужая задача
    /// была бы испорчена.
    pub kinds: Vec<String>,
}

impl Default for RunConfig {
    fn default() -> Self {
        Self {
            batch: queue::DEFAULT_BATCH,
            lease: Duration::from_secs(60),
            heartbeat: Duration::from_secs(20),
            idle: Duration::from_secs(1),
            idle_jitter: Duration::from_millis(250),
            kinds: Vec::new(),
        }
    }
}

/// Один тик: взять пачку задач и обработать их.
///
/// Возвращает число обработанных задач. Если остановка уже объявлена —
/// `Ok(0)` и ничего не берётся; если остановка пришла между взятием и запуском
/// обработчика, задача возвращается в очередь без списания попытки.
///
/// # Ошибки
/// [`AppError`] — сбой запросов очереди.
pub async fn run_once(
    pool: &PgPool,
    handlers: &Handlers,
    shutdown: &Shutdown,
    config: &RunConfig,
) -> Result<usize, AppError> {
    if shutdown.is_stopping() {
        return Ok(0);
    }
    if handlers.is_empty() {
        // Реестр пуст (P4-T1: обработчиков ещё нет — они приходят своими
        // картами): задачи не берём вовсе. Иначе неподключённый обработчик
        // «сжёг» бы попытки живых задач.
        tracing::debug!("jobs: реестр обработчиков пуст — задачи не берутся");
        return Ok(0);
    }

    let jobs = queue::claim_kinds(pool, &config.kinds, config.batch, config.lease).await?;
    let mut processed = 0;

    for job in jobs {
        // Гард держит счётчик дренажа до конца обработки.
        let Some(_guard) = shutdown.begin() else {
            queue::release(pool, job.id).await?;
            break;
        };

        process(pool, handlers, &job, config).await?;
        processed += 1;
    }

    Ok(processed)
}

/// Цикл воркера: тик → пауза (без busy-loop) → выход по остановке и дренаж.
///
/// # Ошибки
/// [`AppError`] — сбой запросов очереди (сбой тика логируется и не роняет цикл).
pub async fn run(
    pool: &PgPool,
    handlers: Handlers,
    shutdown: Shutdown,
    config: RunConfig,
) -> Result<(), AppError> {
    if handlers.is_empty() {
        tracing::warn!(
            "jobs: реестр обработчиков пуст — задачи неизвестных kind будут помечаться failed"
        );
    }

    while !shutdown.is_stopping() {
        // P9-T2: обновить глубину очереди по видам работ (`JobsQueueDepthHigh`).
        // Снимаем на каждом тике, до взятия задач: значение — «сколько ещё не
        // сделано», а не «сколько осталось после работы». Ошибка запроса не
        // роняет цикл: метрика — наблюдение, а не условие работы воркера.
        for kind in &config.kinds {
            match queue::depth_of_kind(pool, kind.as_str()).await {
                Ok(depth) => crate::metrics::record_jobs_queue_depth(kind.as_str(), depth as u64),
                Err(err) => tracing::debug!(
                    kind = kind.as_str(),
                    error = %err,
                    "jobs: глубину очереди не снять — пропуск метрики"
                ),
            }
        }

        match run_once(pool, &handlers, &shutdown, &config).await {
            // Нечего делать — ждём с джиттером, но выходим сразу по остановке.
            Ok(0) => sleep_or_stop(&shutdown, config.idle + jitter(&config)).await,
            Ok(processed) => tracing::debug!(processed, "jobs: тик обработан"),
            Err(err) => {
                tracing::error!(error = %err, "jobs: тик очереди не удался");
                sleep_or_stop(&shutdown, config.idle).await;
            }
        }
    }

    if shutdown.wait_idle(DRAIN_TIMEOUT).await {
        tracing::info!("jobs: дренаж завершён, незавершённой работы нет");
    } else {
        tracing::warn!(
            in_flight = shutdown.in_flight(),
            "jobs: дренаж не успел — работа осталась незавершённой"
        );
    }

    Ok(())
}

/// Выполнить одну взятую задачу: обработчик → `complete`/`fail`.
///
/// # Ошибки
/// [`AppError`] — сбой запросов очереди.
async fn process(
    pool: &PgPool,
    handlers: &Handlers,
    job: &crate::jobs::Job,
    config: &RunConfig,
) -> Result<(), AppError> {
    let Some(handler) = handlers.get(&job.kind) else {
        let reason = ["нет обработчика для kind=", job.kind.as_str()].concat();
        tracing::warn!(job_id = job.id, kind = %job.kind, "jobs: обработчик не зарегистрирован");
        queue::fail(pool, job.id, &reason, true, None).await?;
        return Ok(());
    };

    // Долгая задача держит аренду: продлеваем её в фоне до конца обработки.
    let keepalive = tokio::spawn(renew_lease(
        pool.clone(),
        job.id,
        config.lease,
        config.heartbeat,
    ));
    let outcome = handler.handle(job.payload.clone()).await;
    keepalive.abort();

    match outcome {
        Ok(()) => {
            queue::complete(pool, job.id).await?;
            tracing::info!(job_id = job.id, kind = %job.kind, "jobs: задача выполнена");
        }
        Err(err) => {
            let permanent = err.is_permanent();
            tracing::warn!(
                job_id = job.id,
                kind = %job.kind,
                permanent,
                error = %err,
                "jobs: задача не выполнена"
            );
            queue::fail(
                pool,
                job.id,
                &err.to_string(),
                permanent,
                err.status_code_u16(),
            )
            .await?;
        }
    }

    Ok(())
}

/// Продлевать аренду задачи, пока её обработчик работает.
async fn renew_lease(pool: PgPool, id: i64, lease: Duration, every: Duration) {
    let period = if every.is_zero() { lease } else { every };
    let mut ticker = tokio::time::interval(period);

    loop {
        ticker.tick().await;
        match queue::heartbeat(&pool, id, lease).await {
            // Задачу перехватил другой воркер — продлевать нечего.
            Ok(false) => return,
            Ok(true) => tracing::debug!(job_id = id, "jobs: аренда продлена"),
            Err(err) => {
                tracing::warn!(job_id = id, error = %err, "jobs: продление аренды не удалось")
            }
        }
    }
}

/// Пауза, прерываемая остановкой: цикл не ждёт полный интервал на выходе.
async fn sleep_or_stop(shutdown: &Shutdown, delay: Duration) {
    let mut token = shutdown.token();
    tokio::select! {
        () = tokio::time::sleep(delay) => {}
        () = token.cancelled() => {}
    }
}

/// Случайная добавка к паузе (без `rand` — его нет в §4 ТЗ): берём младшие
/// биты текущего времени.
fn jitter(config: &RunConfig) -> Duration {
    let span = config.idle_jitter.as_millis() as u64;
    if span == 0 {
        return Duration::ZERO;
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.subsec_nanos())
        .unwrap_or_default();

    Duration::from_millis(u64::from(nanos) % span)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Echo;

    impl JobHandler for Echo {
        fn handle<'a>(&'a self, _payload: Value) -> JobFuture<'a> {
            Box::pin(async { Ok(()) })
        }
    }

    #[test]
    fn registry_returns_registered_handler_by_kind() {
        let mut handlers = Handlers::new();
        assert!(handlers.is_empty());

        handlers.register("voice.process", Arc::new(Echo));
        assert_eq!(handlers.len(), 1);
        assert!(!handlers.is_empty());
        assert!(handlers.get("voice.process").is_some());
        assert!(
            handlers.get("calendar.sync").is_none(),
            "неизвестный kind обработчика не имеет"
        );
    }

    #[test]
    fn permanent_and_transient_errors_are_distinguishable() {
        assert!(JobError::permanent("битые данные").is_permanent());
        assert!(!JobError::transient("таймаут").is_permanent());
        assert!(
            JobError::permanent("x").to_string().contains('x'),
            "причина попадает в текст отказа"
        );
    }

    #[test]
    fn default_config_keeps_lease_longer_than_heartbeat() {
        let config = RunConfig::default();
        assert!(config.batch > 0);
        assert!(
            config.heartbeat < config.lease,
            "продление обязано успевать до истечения аренды"
        );
        assert!(config.idle >= Duration::from_millis(100), "без busy-loop");
    }

    #[test]
    fn jitter_stays_within_configured_span() {
        let config = RunConfig {
            idle_jitter: Duration::from_millis(50),
            ..RunConfig::default()
        };
        for _ in 0..32 {
            assert!(jitter(&config) < Duration::from_millis(50));
        }
        let zero = RunConfig {
            idle_jitter: Duration::ZERO,
            ..RunConfig::default()
        };
        assert_eq!(jitter(&zero), Duration::ZERO);
    }
}
