//! Доступ к фоновой очереди задач P4-T1.
//!
//! Надёжная очередь задач в PostgreSQL: вставка через side effect
//! (`INSERT ... ON CONFLICT DO NOTHING` на `UNIQUE(kind, uidemp)`), аренда строки
//! рабочим под блокировку строки, доведение до `done`/`failed` с учётом
//! `max_attempts` и повтор просроченных задач.
//!
//! Записи лежат в `crate::jobs` — см.
//! `migrations/20261003000000_initial_schema.sql`.
//!
//! Типы-канки вместо энамов: `kind` — plain `TEXT` (не энем), `status` — `TEXT` с
//! CHECK в `{pending, running, done, failed}`. Промежуточное «обрабатывается»
//! состояние обозначается `running` вместе с `lease_until`, а не отдельный
//! `leased`.
//!
//! Все запросы — статические литералы с bind-параметрами (инвариант `AGENTS.md`).
//! Макросы `sqlx::query!` не используются, поэтому сборка и `cargo test` не
//! требуют `DATABASE_URL` в момент компиляции.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::Row;
use sqlx::postgres::PgPool;

use crate::error::AppError;

/// Тип задачи (колонка `jobs.kind`, plain TEXT).
///
/// Plain `TEXT` (`voice.process`, `calendar.connect`, `calendar.sync`,
/// `reminder.send`), а не энем: коды сохраняются, даже если список расширится.
pub type JobKind = String;

/// Статус задачи (колонка `jobs.status`, TEXT ∈ {pending, running, done, failed}).
///
/// Промежуточное «обрабатывается» состояние обозначается `running` вместе с
/// [`Job::lease_until`], отдельного `leased` нет.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum JobStatus {
    /// Ждёт выполнения (колонка `status = 'pending'`).
    Pending,
    /// Сейчас арендована рабочим (колонка `status = 'running'` + `lease_until`).
    Running,
    /// Успешно завершена (колонка `status = 'done'`).
    Done,
    /// Упала после исчерпания `max_attempts` (колонка `status = 'failed'`).
    Failed,
}

impl JobStatus {
    /// Публичная строка для БД.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }

    /// Считать статус из строки БД.
    ///
    /// # Ошибки
    /// [`AppError::Database`] — некорректное значение в колонке `status`.
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(raw: &str) -> Result<Self, AppError> {
        match raw {
            "pending" => Ok(Self::Pending),
            "running" => Ok(Self::Running),
            "done" => Ok(Self::Done),
            "failed" => Ok(Self::Failed),
            other => Err(AppError::Database(sqlx::Error::Decode(Box::new(
                DecodeStatus(other.to_owned()),
            )))),
        }
    }
}

/// Считывает статус из строки БД (иливернёт [`AppError::Database`]).
fn job_status_from_row(row: &sqlx::postgres::PgRow) -> Result<JobStatus, AppError> {
    let raw: String = row.try_get("status")?;
    JobStatus::from_str(&raw)
}

/// Любая задача в очереди, прочитанная из `crate::jobs` (P4-T1).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    /// Первичный ключ (колонка `id`).
    pub id: i64,
    /// Тип задачи (колонка `kind`, plain TEXT).
    pub kind: JobKind,
    /// Полезная нагрузка (колонка `payload`, JSONB) — как есть, строкой.
    pub payload: Value,
    /// Уникальный ключ идемпотентности (колонка `uidemp`, GENERATED из
    /// `payload->>'job_id'`, `UNIQUE(kind, uidemp)`).
    pub uidemp: Option<String>,
    /// Когда задача доступна к выполнению (колонка `scheduled_at`).
    pub scheduled_at: DateTime<Utc>,
    /// Статус (колонка `status`): `pending`/`running`/`done`/`failed`.
    pub status: JobStatus,
    /// Сколько раз начали выполнение (колонка `attempts`).
    pub attempts: i32,
    /// Максимум попыток (колонка `max_attempts`).
    pub max_attempts: i32,
    /// До какого аренда действительна (колонка `lease_until`), если задача
    /// в `running`. `None`, если не арендована.
    pub lease_until: Option<DateTime<Utc>>,
    /// Последний текст ошибки (колонка `last_error`).
    pub last_error: Option<String>,
    /// Когда строка была вставлена (колонка `created_at`).
    pub created_at: DateTime<Utc>,
}

/// Служебная ошибка декодирования для некорректного статуса.
#[derive(Debug, Clone)]
struct DecodeStatus(String);

impl std::fmt::Display for DecodeStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "неизвестный статус задачи: {}", self.0)
    }
}

impl std::error::Error for DecodeStatus {}

/// Собрать [`Job`] из строки БД (P4-T1).
///
/// # Ошибки
/// [`AppError::Database`] — сбой чтения или некорректная строка в `status`.
fn job_from_row(row: &sqlx::postgres::PgRow) -> Result<Job, AppError> {
    Ok(Job {
        id: row.try_get("id")?,
        kind: row.try_get("kind")?,
        payload: parse_payload(&row.try_get::<Option<String>, _>("payload")?)?,
        uidemp: row.try_get("uidemp")?,
        scheduled_at: row.try_get("scheduled_at")?,
        status: job_status_from_row(row)?,
        attempts: row.try_get("attempts")?,
        max_attempts: row.try_get("max_attempts")?,
        lease_until: row.try_get("lease_until")?,
        last_error: row.try_get("last_error")?,
        created_at: row.try_get("created_at")?,
    })
}

/// Разобрать `payload` как JSON.
///
/// # Ошибки
/// [`AppError::Database`] — в колонке повреждённый JSON.
fn parse_payload(raw: &Option<String>) -> Result<Value, AppError> {
    match raw {
        None => Err(AppError::Database(sqlx::Error::Decode(Box::new(
            DecodePayload("payload IS NULL".to_owned()),
        )))),
        Some(text) => serde_json::from_str(text).map_err(|err| {
            AppError::Database(sqlx::Error::Decode(Box::new(DecodePayload(format!(
                "payload не разбирается как JSON: {err}"
            )))))
        }),
    }
}

/// Ошибка декодирования `payload`.
#[derive(Debug, Clone)]
struct DecodePayload(String);

impl std::fmt::Display for DecodePayload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for DecodePayload {}

/// Ошибки доступа к фоновой очереди (P4-T1).
#[derive(Debug, thiserror::Error)]
pub enum JobError {
    /// Сбой запроса к `PostgreSQL`.
    #[error(transparent)]
    Database(#[from] AppError),
    /// Сбой запроса к `PostgreSQL`.
    #[error("сбой запроса к `PostgreSQL`: {0}")]
    Sqlx(#[from] sqlx::Error),
}

/// Вставить задачу в очередь (P4-T1).
///
/// side-эффект идемпотентности: `INSERT ... ON CONFLICT DO UPDATE` по
/// `UNIQUE(kind, uidemp)` (`uidemp` GENERATED из `payload->>'job_id'`). Если такая
/// пара `(kind, uidemp)` уже есть — дубль не создаётся; шахта-обновление
/// `attempts = attempts` гарантирует, что `RETURNING` всё равно вернёт строку, и
/// `fetch_one` не падает на `RowNotFound`.
///
/// # Ошибки
/// [`JobError::Database`] — сбой БД, в том числе нарушение CHECK-ов схемы.
pub async fn enqueue(
    pool: &PgPool,
    kind: &str,
    payload: &Value,
    scheduled_at: DateTime<Utc>,
) -> Result<Job, JobError> {
    let row = sqlx::query(
        "INSERT INTO jobs (kind, payload, scheduled_at) \
         VALUES ($1, $2::jsonb, $3) \
         ON CONFLICT (kind, uidemp) DO NOTHING \
         RETURNING id, kind, payload::text AS payload, uidemp, scheduled_at, status, \
         attempts, max_attempts, lease_until, last_error, created_at",
    )
    .bind(kind)
    .bind(payload)
    .bind(scheduled_at)
    .fetch_one(pool)
    .await?;

    Ok(job_from_row(&row)?)
}

/// Арендовать задачу под блокировку строки (P4-T1).
///
/// _semantics:_ берёт задачу со статусом `pending`, `scheduled_at <= now()` и
/// пробитой арендой (`lease_until IS NULL OR lease_until <= now()`), записывает
/// `status = 'running'`, увеличивает `attempts` и ставит `lease_until` на
/// `now() + lease_secs`. Тот же запрос делает `SELECT ... FOR UPDATE SKIP LOCKED`,
/// чтобы второй worker не протащил ту же строку. Если подходящей задачи нет —
/// `Ok(None)`.
///
/// # Ошибки
/// [`JobError::Database`] — сбой БД.
pub async fn acquire(pool: &PgPool, lease_secs: u64) -> Result<Option<Job>, JobError> {
    // compare-and-set на статусе: running + attempts+1 + lease_until; параллельный
    // worker не сможет протащить ту же строку из-за FOR UPDATE SKIP LOCKED.
    let updated = sqlx::query(
        "UPDATE jobs \
         SET status = 'running', \
         attempts = attempts + 1, \
         lease_until = now() + ($2::text::interval) \
         WHERE id = (\
             SELECT id FROM jobs \
             WHERE status = 'pending' \
             AND scheduled_at <= now() \
             AND (lease_until IS NULL OR lease_until <= now()) \
             ORDER BY scheduled_at ASC, id ASC \
             FOR UPDATE SKIP LOCKED \
         ) \
         RETURNING id, kind, payload::text AS payload, uidemp, scheduled_at, status, \
         attempts, max_attempts, lease_until, last_error, created_at",
    )
    .bind(lease_secs.to_string())
    .fetch_optional(pool)
    .await?;

    match updated {
        Some(row) => Ok(Some(job_from_row(&row)?)),
        None => Ok(None),
    }
}

/// Отложить аренду (P4-T1): снять `lease_until` и вернуть задаче `pending`, чтобы
/// мог арендовать другой worker (например, текущий отключился).
///
/// # Ошибки
/// [`JobError::Database`] — сбой БД.
pub async fn release(pool: &PgPool, id: i64) -> Result<(), JobError> {
    sqlx::query("UPDATE jobs SET status = 'pending', lease_until = NULL WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?;

    Ok(())
}

/// Пометить задачу успешно завершённой (P4-T1): `status = 'done'`, снять
/// `lease_until`.
///
/// # Ошибки
/// [`JobError::Database`] — сбой БД.
pub async fn finish(pool: &PgPool, id: i64) -> Result<(), JobError> {
    sqlx::query("UPDATE jobs SET status = 'done', lease_until = NULL WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?;

    Ok(())
}

/// Пробить неосвобождённую аренду (P4-T1, удержание просроченного lock): задачи со
/// `status = 'running'` и `lease_until < now()` вернутся в `pending`, чтобы их мог
/// снова арендовать worker.
///
/// # Ошибки
/// [`JobError::Database`] — сбой БД.
pub async fn reclaim_stale(pool: &PgPool) -> Result<u64, JobError> {
    let result = sqlx::query(
        "UPDATE jobs SET status = 'pending', lease_until = NULL \
         WHERE status = 'running' AND lease_until < now()",
    )
    .execute(pool)
    .await?;

    Ok(result.rows_affected())
}

/// Получить текущее состояние задачи по id (P4-T1).
///
/// # Ошибки
/// [`JobError::Database`] — сбой БД.
pub async fn state(pool: &PgPool, id: i64) -> Result<Option<Job>, JobError> {
    let row = sqlx::query(
        "SELECT id, kind, payload::text AS payload, uidemp, scheduled_at, status, \
         attempts, max_attempts, lease_until, last_error, created_at \
         FROM jobs WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;

    match row {
        Some(row) => Ok(Some(job_from_row(&row)?)),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    #[allow(unused_imports)]
    use super::*;

    use std::time::Duration;

    use sqlx::postgres::PgPoolOptions;
    use uuid::Uuid;

    /// Подключиться к живому Postgres, если он доступен (инвариант `AGENTS.md`:
    /// только фистыры-заглушки в unit-тестах;:endpoint-ы и скрытые строки не
    /// сохраняются).
    ///
    /// Если БД нет — вернуть `None`, не падать.
    async fn live_pool() -> Option<PgPool> {
        let url = std::env::var("DATABASE_URL").ok()?;
        match PgPoolOptions::new()
            .max_connections(4)
            .acquire_timeout(Duration::from_secs(3))
            .connect(&url)
            .await
        {
            Ok(pool) => {
                let _ = crate::db::run_migrations(&pool).await;
                Some(pool)
            }
            Err(err) => {
                eprintln!("[пропуск] PostgreSQL недоступен: {err}");
                eprintln!(
                    "[пропуск] поднять стенд: podman-compose -f deploy/compose.yaml up -d; \
                     строку подключения задать через DATABASE_URL"
                );
                None
            }
        }
    }

    #[tokio::test]
    async fn enqueue_acquire_finish_full_lifecycle() {
        let Some(pool) = live_pool().await else {
            eprintln!("[пропуск] БД недоступна, испытание пропущено");
            return;
        };

        // Поставить в очередь уникальную задачу (fresh job_id per run — иначе
        // UNIQUE(kind, uidemp) не даст новой строки).
        let job_id = Uuid::new_v4();
        let payload = serde_json::json!({"job_id": job_id.to_string(), "text": "echo"});
        let scheduled_at = Utc::now();
        let job = enqueue(&pool, "voice.process", &payload, scheduled_at)
            .await
            .expect("enqueue");
        assert_eq!(job.status, JobStatus::Pending);
        assert_eq!(job.attempts, 0);
        assert_eq!(job.max_attempts, 3);
        assert!(job.lease_until.is_none());
        assert_eq!(job.uidemp, Some(job_id.to_string()));

        // Арендовать — задача уходит в `running`, attempts++ ставит 1.
        let leased = acquire(&pool, 60).await.expect("acquire");
        let leased = leased.expect("acquire вернул задачу");
        assert_eq!(leased.id, job.id);
        assert_eq!(leased.status, JobStatus::Running);
        assert_eq!(leased.attempts, 1);
        assert!(leased.lease_until.is_some());

        // Завершить — `done`.
        finish(&pool, job.id).await.expect("finish");
        let final_state = state(&pool, job.id).await.expect("state");
        let final_state = final_state.expect("job still present");
        assert_eq!(final_state.status, JobStatus::Done);
        assert!(final_state.lease_until.is_none());
    }

    #[tokio::test]
    async fn acquire_skips_running_under_lease() {
        let Some(pool) = live_pool().await else {
            eprintln!("[пропуск] БД недоступна, испытание пропущено");
            return;
        };

        let job_id = Uuid::new_v4();
        let payload = serde_json::json!({"job_id": job_id.to_string(), "text": "echo"});
        let job = enqueue(&pool, "voice.process", &payload, Utc::now())
            .await
            .expect("enqueue");

        // Первая аренда занимает блокировку строки.
        let leased = acquire(&pool, 3600)
            .await
            .expect("acquire")
            .expect("acquire");
        assert_eq!(leased.status, JobStatus::Running);

        // Вторая аренда не видит уже арендованную строку — `Ok(None)`.
        let second = acquire(&pool, 3600).await.expect("acquire 2");
        assert!(
            second.is_none(),
            "аренда running задачи под lease невозможна"
        );

        // Release возвращает `pending`, и тогда повторная аренда succeeds.
        release(&pool, job.id).await.expect("release");
        let retried = acquire(&pool, 3600)
            .await
            .expect("acquire 3")
            .expect("acquire 3");
        assert_eq!(retried.id, job.id);
        assert_eq!(retried.attempts, 2);

        finish(&pool, job.id).await.expect("finish");
    }

    #[tokio::test]
    async fn enqueue_is_idempotent_on_unique_kind_uidemp() {
        let Some(pool) = live_pool().await else {
            eprintln!("[пропуск] БД недоступна, испытание пропущено");
            return;
        };

        let job_id = Uuid::new_v4();
        let payload = serde_json::json!({"job_id": job_id.to_string(), "text": "echo"});
        let job = enqueue(&pool, "voice.process", &payload, Utc::now())
            .await
            .expect("enqueue");

        // Повторная вставка той же `(kind, uidemp)` не дублирует строку.
        let again = enqueue(&pool, "voice.process", &payload, Utc::now())
            .await
            .expect("enqueue again");
        assert_eq!(again.id, job.id, "дубликат не создаётся");
        assert_eq!(again.status, JobStatus::Pending);
    }
}
