//! P4-T1 · испытания очереди фоновых работ.
//!
//! Все сценарии работают против **живой** PostgreSQL. Если стенда нет,
//! испытание печатает причину и пропускается: `cargo test` без стенда не должен
//! падать (`AGENTS.md`; `#[ignore]` в репозитории запрещён).
//!
//! ```text
//! $ DATABASE_URL='postgres:///planner?host=/var/run/postgresql&user=$USER' \
//!     cargo test --test jobs_queue
//! ```
//!
//! Таблица `jobs` — общая на весь файл, поэтому испытания идут по очереди
//! (общий мьютекс: `clean` сносит все строки префикса `jobs.test.%`) и убирают
//! за собой. Выборку задач и глубину испытания считают **по своему виду**
//! (`queue::claim_kinds` / `queue::depth_of_kind`): в таблицу пишут и соседние
//! наборы (`voice.process`, `reminder.send` из P6-T1b), а тик без фильтра
//! отметил бы чужую задачу `failed` и сделал бы свои утверждения случайными.

use std::error::Error;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::Utc;
use plannir::error::AppError;
use plannir::jobs::queue;
use plannir::jobs::worker::{Handlers, JobError, JobFuture, JobHandler, RunConfig, run_once};
use plannir::jobs::{Job, JobStatus};
use plannir::shutdown::Shutdown;
use serde_json::{Value, json};
use sqlx::postgres::{PgPool, PgPoolOptions};
use uuid::Uuid;

// --- обвязка ---------------------------------------------------------------

/// Строка подключения: `DATABASE_URL`, иначе локальный `planner` (как в
/// `tests/task_domain.rs`).
fn database_url() -> String {
    if let Ok(url) = std::env::var("DATABASE_URL") {
        return url;
    }
    let user = std::env::var("PG_USER")
        .unwrap_or_else(|_| std::env::var("USER").unwrap_or_else(|_| "postgres".to_string()));
    let password = std::env::var("PG_PASSWORD").unwrap_or_default();
    format!("postgres://{user}:{password}@127.0.0.1:5432/planner")
}

/// Пул к живому PostgreSQL; `None` — стенда нет, испытание пропускается.
async fn live_pool() -> Result<Option<PgPool>, Box<dyn Error>> {
    let url = database_url();
    let pool = match PgPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(Duration::from_secs(3))
        .connect(&url)
        .await
    {
        Ok(pool) => pool,
        Err(err) => {
            eprintln!("[пропуск] PostgreSQL недоступен: {err}");
            eprintln!(
                "[пропуск] поднять стенд: podman-compose -f deploy/compose.yaml up -d; \
                 строку подключения задать через DATABASE_URL"
            );
            return Ok(None);
        }
    };
    plannir::db::run_migrations(&pool).await?;
    Ok(Some(pool))
}

/// Испытания файла видят всю таблицу `jobs`, поэтому идут по очереди.
fn db_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

/// `kind` испытания: свой префикс — чтобы уборка не задевала чужие строки.
fn kind(name: &str) -> String {
    ["jobs.test.", name].concat()
}

/// Убрать строки, оставшиеся от прошлых прогонов этого файла.
///
/// Строки соседних наборов не удаляются: таблица `jobs` общая на весь прогон
/// `cargo test --workspace`, а `tests/db_schema.rs` оставляет свои `voice.process`. Поэтому
/// утверждения ниже проверяют **нашу** задачу (счётчик обработчика, состояние строки), а не
/// точное число обработанных за тик: тик берёт пачку из общей очереди, и на CI это дало
/// `processed = 3` при одной нашей задаче — воспроизведено локально вставкой двух строк
/// `voice.process` перед прогоном (`assertion left: 3, right: 1`).
async fn clean(pool: &PgPool) -> Result<(), Box<dyn Error>> {
    sqlx::query("DELETE FROM jobs WHERE kind LIKE 'jobs.test.%'")
        .execute(pool)
        .await?;
    Ok(())
}

/// Полезная нагрузка задачи: `job_id` обязателен — из него БД делает `uidemp`.
fn payload(job_id: Uuid) -> Value {
    json!({ "job_id": job_id.to_string(), "text": "echo" })
}

/// Поставить задачу и потребовать, чтобы строка создалась.
async fn enqueue(pool: &PgPool, kind: &str) -> Result<i64, Box<dyn Error>> {
    let id = queue::enqueue(pool, kind, &payload(Uuid::new_v4()), Utc::now())
        .await?
        .expect("новая пара (kind, job_id) создаёт строку");
    Ok(id)
}

/// Параметры тика для испытаний: широкая выборка, чтобы задача точно попала, и
/// **только свой вид задач** — иначе тик забрал бы строки соседних наборов
/// (`reminder.send` из P6-T1b и подобные) и пометил бы их `failed`.
fn config(kind: &str) -> RunConfig {
    RunConfig {
        batch: 500,
        lease: Duration::from_secs(60),
        heartbeat: Duration::from_secs(20),
        idle: Duration::from_millis(50),
        idle_jitter: Duration::ZERO,
        kinds: vec![kind.to_owned()],
    }
}

/// Идентификаторы задач нашего `kind` из выдачи `claim`.
fn ids_of(jobs: &[Job], kind: &str) -> Vec<i64> {
    jobs.iter()
        .filter(|job| job.kind == kind)
        .map(|job| job.id)
        .collect()
}

/// Поведение обработчика-заглушки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stub {
    Ok,
    Transient,
    Permanent,
}

/// Обработчик-заглушка: считает вызовы и запоминает полученную нагрузку.
struct StubHandler {
    calls: Arc<AtomicU64>,
    seen: Arc<Mutex<Option<Value>>>,
    behaviour: Stub,
}

impl JobHandler for StubHandler {
    fn handle<'a>(&'a self, payload: Value) -> JobFuture<'a> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut slot) = self.seen.lock() {
            *slot = Some(payload);
        }
        let behaviour = self.behaviour;
        Box::pin(async move {
            match behaviour {
                Stub::Ok => Ok(()),
                Stub::Transient => Err(JobError::transient("сеть недоступна")),
                Stub::Permanent => Err(JobError::permanent("битые данные payload")),
            }
        })
    }
}

/// Собрать заглушку и её счётчики.
fn stub(behaviour: Stub) -> (Arc<StubHandler>, Arc<AtomicU64>, Arc<Mutex<Option<Value>>>) {
    let calls = Arc::new(AtomicU64::new(0));
    let seen = Arc::new(Mutex::new(None));
    let handler = Arc::new(StubHandler {
        calls: Arc::clone(&calls),
        seen: Arc::clone(&seen),
        behaviour,
    });
    (handler, calls, seen)
}

/// Реестр с обработчиком нашего `kind`.
fn registry_for(
    kind: &str,
    behaviour: Stub,
) -> (Handlers, Arc<AtomicU64>, Arc<Mutex<Option<Value>>>) {
    let (handler, calls, seen) = stub(behaviour);
    let mut handlers = Handlers::new();
    handlers.register(kind.to_owned(), handler);
    (handlers, calls, seen)
}

/// Реестр, где нашего `kind` нет (но он не пуст — «пустой» значит «не берём»).
fn registry_for_other_kind() -> Handlers {
    let (handler, _calls, _seen) = stub(Stub::Ok);
    let mut handlers = Handlers::new();
    handlers.register(kind("registered.elsewhere"), handler);
    handlers
}

// --- постановка и идемпотентность -----------------------------------------

#[tokio::test]
async fn enqueue_is_idempotent_on_kind_and_job_id() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let _serial = db_lock().lock().await;
    clean(&pool).await?;

    let kind = kind("enqueue.idempotent");
    let job_id = Uuid::new_v4();
    let payload = payload(job_id);

    let first = queue::enqueue(&pool, &kind, &payload, Utc::now())
        .await?
        .expect("первая постановка создаёт строку");
    let second = queue::enqueue(&pool, &kind, &payload, Utc::now()).await?;
    assert!(
        second.is_none(),
        "повторная постановка той же (kind, job_id) — None, без второй строки"
    );

    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM jobs WHERE kind = $1")
        .bind(&kind)
        .fetch_one(&pool)
        .await?;
    assert_eq!(count, 1, "в таблице ровно одна строка");

    let job = queue::state(&pool, first).await?.expect("строка читается");
    let job_id_text = job_id.to_string();
    assert_eq!(job.status, JobStatus::Pending);
    assert_eq!(job.attempts, 0);
    assert_eq!(job.max_attempts, 3);
    assert!(job.lease_until.is_none(), "новая задача не арендована");
    assert_eq!(job.uidemp.as_deref(), Some(job_id_text.as_str()));
    Ok(())
}

#[tokio::test]
async fn enqueue_without_job_id_is_rejected() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let _serial = db_lock().lock().await;
    clean(&pool).await?;

    let kind = kind("enqueue.rejected");
    let bad = json!({ "text": "без job_id" });
    let err = queue::enqueue(&pool, &kind, &bad, Utc::now())
        .await
        .expect_err("payload без строкового job_id обязан быть отклонён");
    assert!(
        matches!(err, AppError::BadRequest(_)),
        "ожидался отказ валидации, а не паника; получено {err:?}"
    );

    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM jobs WHERE kind = $1")
        .bind(&kind)
        .fetch_one(&pool)
        .await?;
    assert_eq!(count, 0, "отклонённый payload не создаёт строку");
    Ok(())
}

#[tokio::test]
async fn depth_counts_pending_jobs() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let _serial = db_lock().lock().await;
    clean(&pool).await?;

    let kind = kind("depth.pending");
    // Глубина — по нашему виду (`depth_of_kind`): `queue::depth` считает всю
    // таблицу `jobs`, а в неё пишут и соседние наборы (`tests/db_schema.rs`
    // оставляет `voice.process`, P6-T1b — `reminder.send`), поэтому точное
    // число по общей таблице недостижимо: тест был бы зелёным в одиночку и
    // красным в полном прогоне (именно так и упал CI).
    let before = queue::depth_of_kind(&pool, &kind).await?;
    enqueue(&pool, &kind).await?;
    enqueue(&pool, &kind).await?;
    assert_eq!(
        queue::depth_of_kind(&pool, &kind).await? - before,
        2,
        "две задачи ждут выполнения"
    );

    let claimed = queue::claim_kinds(
        &pool,
        std::slice::from_ref(&kind),
        500,
        Duration::from_secs(60),
    )
    .await?;
    assert_eq!(ids_of(&claimed, &kind).len(), 2, "обе наши задачи взяты");
    assert_eq!(
        queue::depth_of_kind(&pool, &kind).await? - before,
        0,
        "взятая задача ушла из глубины"
    );
    Ok(())
}

// --- аренда: два воркера, просрочка, продление -----------------------------

#[tokio::test]
async fn two_workers_do_not_claim_the_same_job() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let _serial = db_lock().lock().await;
    clean(&pool).await?;

    let kind = kind("claim.parallel");
    let id = enqueue(&pool, &kind).await?;

    // Два независимых соединения берут задачи одновременно.
    let first = pool.clone();
    let second = pool.clone();
    let lease = Duration::from_secs(60);
    let kinds = [kind.clone()];
    let (left, right) = tokio::join!(
        queue::claim_kinds(&first, &kinds, 500, lease),
        queue::claim_kinds(&second, &kinds, 500, lease)
    );
    let (left, right) = (left?, right?);

    let left_ids = ids_of(&left, &kind);
    let right_ids = ids_of(&right, &kind);
    assert_eq!(
        left_ids.len() + right_ids.len(),
        1,
        "одну задачу берёт ровно один воркер: {left_ids:?} против {right_ids:?}"
    );
    assert_eq!(
        left_ids.first().copied().or(right_ids.first().copied()),
        Some(id)
    );
    assert!(
        !left_ids.iter().any(|claimed| right_ids.contains(claimed)),
        "выдачи параллельных claim не пересекаются"
    );
    assert!(
        ids_of(&left, &kind).is_empty() || ids_of(&right, &kind).is_empty(),
        "оба воркера не могут получить одну строку"
    );
    Ok(())
}

#[tokio::test]
async fn expired_lease_returns_job_to_rotation() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let _serial = db_lock().lock().await;
    clean(&pool).await?;

    let kind = kind("claim.expired-lease");
    let id = enqueue(&pool, &kind).await?;

    let claimed = queue::claim_kinds(
        &pool,
        std::slice::from_ref(&kind),
        500,
        Duration::from_secs(60),
    )
    .await?;
    let ours = claimed
        .iter()
        .find(|job| job.kind == kind)
        .expect("задача взята в работу");
    assert_eq!(ours.id, id);
    assert_eq!(ours.status, JobStatus::Running);
    assert_eq!(ours.attempts, 1, "взятие задачи — первая попытка");
    assert!(ours.lease_until.is_some());

    // Воркер «упал»: аренда просрочена, строка осталась в running.
    sqlx::query("UPDATE jobs SET lease_until = now() - interval '1 second' WHERE id = $1")
        .bind(id)
        .execute(&pool)
        .await?;

    let again = queue::claim_kinds(
        &pool,
        std::slice::from_ref(&kind),
        500,
        Duration::from_secs(60),
    )
    .await?;
    let retaken = again
        .iter()
        .find(|job| job.kind == kind)
        .expect("просроченная аренда возвращается в оборот тем же запросом");
    assert_eq!(retaken.id, id);
    assert_eq!(retaken.status, JobStatus::Running);
    assert_eq!(retaken.attempts, 2, "повторное взятие — вторая попытка");
    Ok(())
}

#[tokio::test]
async fn heartbeat_extends_lease() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let _serial = db_lock().lock().await;
    clean(&pool).await?;

    let kind = kind("lease.heartbeat");
    let id = enqueue(&pool, &kind).await?;

    let claimed = queue::claim_kinds(
        &pool,
        std::slice::from_ref(&kind),
        500,
        Duration::from_secs(5),
    )
    .await?;
    let ours = claimed
        .iter()
        .find(|job| job.kind == kind)
        .expect("задача взята");
    let before = ours.lease_until.expect("аренда проставлена");

    let extended = queue::heartbeat(&pool, id, Duration::from_secs(600)).await?;
    assert!(extended, "аренда работающей задачи продлевается");

    let after = queue::state(&pool, id)
        .await?
        .expect("строка есть")
        .lease_until
        .expect("аренда на месте");
    assert!(
        after > before,
        "продление сдвигает аренду вперёд: {before} → {after}"
    );
    Ok(())
}

// --- завершение и повтор ---------------------------------------------------

#[tokio::test]
async fn complete_marks_done_and_clears_lease() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let _serial = db_lock().lock().await;
    clean(&pool).await?;

    let kind = kind("complete.done");
    let id = enqueue(&pool, &kind).await?;
    assert!(
        !queue::claim_kinds(
            &pool,
            std::slice::from_ref(&kind),
            500,
            Duration::from_secs(60)
        )
        .await?
        .is_empty()
    );

    assert!(
        queue::complete(&pool, id).await?,
        "работающая задача закрывается"
    );
    let job = queue::state(&pool, id).await?.expect("строка есть");
    assert_eq!(job.status, JobStatus::Done);
    assert!(job.lease_until.is_none(), "аренда снята");
    assert!(job.last_error.is_none(), "текст отказа очищен");

    assert!(
        !queue::complete(&pool, id).await?,
        "повторное завершение — false, а не ошибка"
    );
    Ok(())
}

#[tokio::test]
async fn fail_under_max_attempts_schedules_retry_with_backoff() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let _serial = db_lock().lock().await;
    clean(&pool).await?;

    let kind = kind("fail.retry");
    let id = enqueue(&pool, &kind).await?;
    let _ = queue::claim_kinds(
        &pool,
        std::slice::from_ref(&kind),
        500,
        Duration::from_secs(60),
    )
    .await?;

    let before = Utc::now();
    let status = queue::fail(&pool, id, "сеть недоступна", false)
        .await?
        .expect("строка есть");
    assert_eq!(
        status,
        JobStatus::Pending,
        "попытки не исчерпаны — в очередь"
    );

    let job = queue::state(&pool, id).await?.expect("строка есть");
    assert_eq!(job.status, JobStatus::Pending);
    assert!(job.lease_until.is_none(), "аренда снята до повтора");
    assert_eq!(job.last_error.as_deref(), Some("сеть недоступна"));
    assert_eq!(job.attempts, 1, "попытка засчитана при взятии задачи");

    let delay = job.scheduled_at - before;
    assert!(
        delay >= chrono::Duration::seconds(4) && delay <= chrono::Duration::seconds(10),
        "задержка повтора ≈ 5 с (5 × 2^(attempts−1)), получено {delay}"
    );
    Ok(())
}

#[tokio::test]
async fn fail_at_max_attempts_marks_failed() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let _serial = db_lock().lock().await;
    clean(&pool).await?;

    let kind = kind("fail.exhausted");
    let id = enqueue(&pool, &kind).await?;
    let _ = queue::claim_kinds(
        &pool,
        std::slice::from_ref(&kind),
        500,
        Duration::from_secs(60),
    )
    .await?;
    sqlx::query("UPDATE jobs SET max_attempts = 1 WHERE id = $1")
        .bind(id)
        .execute(&pool)
        .await?;

    let status = queue::fail(&pool, id, "исчерпано", false)
        .await?
        .expect("строка есть");
    assert_eq!(status, JobStatus::Failed);

    let job = queue::state(&pool, id).await?.expect("строка есть");
    assert_eq!(job.status, JobStatus::Failed);
    assert_eq!(job.last_error.as_deref(), Some("исчерпано"));
    assert!(job.lease_until.is_none());
    Ok(())
}

// --- цикл воркера ----------------------------------------------------------

#[tokio::test]
async fn run_once_completes_job_through_registered_handler() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let _serial = db_lock().lock().await;
    clean(&pool).await?;

    let kind = kind("worker.complete");
    let job_id = Uuid::new_v4();
    queue::enqueue(&pool, &kind, &payload(job_id), Utc::now())
        .await?
        .expect("строка создана");

    let (handlers, calls, seen) = registry_for(&kind, Stub::Ok);
    let processed = run_once(&pool, &handlers, &Shutdown::new(), &config(&kind)).await?;
    assert!(
        processed >= 1,
        "тик взял нашу задачу; в общей очереди могут быть строки соседнего набора"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "обработчик вызван один раз"
    );

    let delivered = seen
        .lock()
        .expect("мьютекс не отравлен")
        .clone()
        .expect("обработчик получил нагрузку");
    assert_eq!(
        delivered.get("job_id").and_then(Value::as_str),
        Some(job_id.to_string().as_str()),
        "до обработчика дошёл payload из БД"
    );

    let status: String = sqlx::query_scalar("SELECT status FROM jobs WHERE kind = $1")
        .bind(&kind)
        .fetch_one(&pool)
        .await?;
    assert_eq!(status, "done");
    Ok(())
}

#[tokio::test]
async fn unknown_kind_is_failed_with_reason_without_panicking() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let _serial = db_lock().lock().await;
    clean(&pool).await?;

    let kind = kind("worker.unknown-kind");
    let id = enqueue(&pool, &kind).await?;

    // Реестр не пуст, но обработчика нашего kind в нём нет.
    let processed = run_once(
        &pool,
        &registry_for_other_kind(),
        &Shutdown::new(),
        &config(&kind),
    )
    .await?;
    assert!(
        processed >= 1,
        "задача взята и обработана (пометкой об отказе); в очереди могут быть чужие строки"
    );
    let job = queue::state(&pool, id).await?.expect("строка есть");
    assert_eq!(
        job.status,
        JobStatus::Failed,
        "неизвестный kind — сразу failed"
    );
    assert_eq!(
        job.attempts, 1,
        "постоянный отказ не крутится max_attempts раз"
    );
    let reason = job.last_error.expect("причина записана");
    assert!(
        reason.starts_with("нет обработчика для kind="),
        "понятная причина отказа, получено: {reason}"
    );
    Ok(())
}

#[tokio::test]
async fn default_registry_does_not_claim_jobs() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let _serial = db_lock().lock().await;
    clean(&pool).await?;

    let kind = kind("worker.empty-registry");
    let id = enqueue(&pool, &kind).await?;

    // P4-T1: обработчиков ещё нет — задачи не берутся, попытки не списываются.
    let processed = run_once(&pool, &Handlers::new(), &Shutdown::new(), &config(&kind)).await?;
    assert_eq!(processed, 0, "с пустым реестром тик ничего не берёт");

    let job = queue::state(&pool, id).await?.expect("строка есть");
    assert_eq!(
        job.status,
        JobStatus::Pending,
        "задача осталась ждать обработчика"
    );
    assert_eq!(job.attempts, 0, "попытка не потрачена");
    Ok(())
}

#[tokio::test]
async fn stopped_shutdown_takes_nothing() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let _serial = db_lock().lock().await;
    clean(&pool).await?;

    let kind = kind("worker.stopped");
    let id = enqueue(&pool, &kind).await?;

    let shutdown = Shutdown::new();
    shutdown.trigger();
    let (handlers, calls, _seen) = registry_for(&kind, Stub::Ok);

    let processed = run_once(&pool, &handlers, &shutdown, &config(&kind)).await?;
    assert_eq!(processed, 0, "после сигнала остановки задачи не берутся");
    assert_eq!(calls.load(Ordering::SeqCst), 0, "обработчик не вызывался");

    let job = queue::state(&pool, id).await?.expect("строка есть");
    assert_eq!(
        job.status,
        JobStatus::Pending,
        "задача дождалась следующего запуска"
    );
    assert_eq!(job.attempts, 0);
    Ok(())
}

#[tokio::test]
async fn run_once_retries_transient_failure_with_backoff() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let _serial = db_lock().lock().await;
    clean(&pool).await?;

    let kind = kind("worker.transient");
    let id = enqueue(&pool, &kind).await?;
    let before = Utc::now();

    let (handlers, calls, _seen) = registry_for(&kind, Stub::Transient);
    let processed = run_once(&pool, &handlers, &Shutdown::new(), &config(&kind)).await?;
    assert!(
        processed >= 1,
        "наша задача обработана; в общей очереди бывают строки соседнего набора"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "обработчик вызван один раз"
    );

    let job = queue::state(&pool, id).await?.expect("строка есть");
    assert_eq!(
        job.status,
        JobStatus::Pending,
        "временный сбой возвращает задачу в очередь"
    );
    assert_eq!(job.attempts, 1);
    assert!(
        job.last_error
            .as_deref()
            .is_some_and(|reason| reason.contains("сеть недоступна")),
        "причина отказа записана: {:?}",
        job.last_error
    );
    let delay = job.scheduled_at - before;
    assert!(
        delay >= chrono::Duration::seconds(4) && delay <= chrono::Duration::seconds(10),
        "повтор отложен с задержкой ≈ 5 с, получено {delay}"
    );
    Ok(())
}

#[tokio::test]
async fn run_once_fails_permanent_error_immediately() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let _serial = db_lock().lock().await;
    clean(&pool).await?;

    let kind = kind("worker.permanent");
    let id = enqueue(&pool, &kind).await?;

    let (handlers, calls, _seen) = registry_for(&kind, Stub::Permanent);
    let processed = run_once(&pool, &handlers, &Shutdown::new(), &config(&kind)).await?;
    assert!(processed >= 1, "наша задача взята");
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    let job = queue::state(&pool, id).await?.expect("строка есть");
    assert_eq!(
        job.status,
        JobStatus::Failed,
        "постоянный отказ не крутится max_attempts раз"
    );
    assert_eq!(
        job.attempts, 1,
        "попытка была ровно одна из трёх допустимых"
    );
    assert_eq!(job.max_attempts, 3);
    assert!(
        job.last_error
            .as_deref()
            .is_some_and(|reason| reason.contains("битые данные payload")),
        "причина отказа записана: {:?}",
        job.last_error
    );
    Ok(())
}

#[tokio::test]
async fn abandoned_running_job_is_picked_up_without_manual_steps() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let _serial = db_lock().lock().await;
    clean(&pool).await?;

    let kind = kind("worker.restart");
    let id = enqueue(&pool, &kind).await?;

    // Первый воркер взял задачу (attempts = 1) и «упал» с арендой на 1 секунду.
    let _ = queue::claim_kinds(
        &pool,
        std::slice::from_ref(&kind),
        500,
        Duration::from_secs(1),
    )
    .await?;
    sqlx::query("UPDATE jobs SET lease_until = now() - interval '1 second' WHERE id = $1")
        .bind(id)
        .execute(&pool)
        .await?;

    // Новый цикл поднимается и доводит брошенную задачу до конца.
    let (handlers, calls, _seen) = registry_for(&kind, Stub::Ok);
    let processed = run_once(&pool, &handlers, &Shutdown::new(), &config(&kind)).await?;
    assert!(processed >= 1, "брошенная задача подхвачена новым циклом");
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    let job = queue::state(&pool, id).await?.expect("строка есть");
    assert_eq!(job.status, JobStatus::Done);
    assert_eq!(job.attempts, 2, "брошенная попытка + взятие новым циклом");
    Ok(())
}
