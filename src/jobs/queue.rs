//! SQL-слой фоновой очереди (P4-T1).
//!
//! Все запросы — статические литералы с bind-параметрами; интервалы считает
//! `make_interval(secs => $n)`, задержка повтора — в [`backoff_seconds`]
//! (единственное место, где живёт правило роста задержки).
//!
//! Роли запросов:
//! * [`enqueue`] — постановка задачи с ключом идемпотентности (`payload.job_id`);
//! * [`claim`] — взять пачку задач под аренду (`FOR UPDATE SKIP LOCKED`),
//!   попутно возвращая в оборот строки с просроченной арендой;
//! * [`heartbeat`] — продлить аренду долгой задачи;
//! * [`complete`] / [`fail`] — завершить или отложить/провалить;
//! * [`release`] — вернуть взятую задачу без списания попытки (остановка);
//! * [`state`] / [`depth`] — чтение состояния и глубины очереди.

use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::postgres::PgPool;
use uuid::Uuid;

use crate::error::AppError;
use crate::jobs::{Job, JobStatus, job_columns, job_from_row};

/// База экспоненциальной задержки повтора, секунды.
pub const BACKOFF_BASE_SECS: f64 = 5.0;

/// Потолок задержки повтора, секунды.
pub const BACKOFF_MAX_SECS: f64 = 300.0;

/// Сколько задач берём за один тик по умолчанию.
pub const DEFAULT_BATCH: i64 = 8;

/// Задержка перед повтором после `attempts`-й неудачной попытки.
///
/// `5 с × 2^(attempts − 1)` с потолком [`BACKOFF_MAX_SECS`]: после первой
/// неудачи 5 с, после второй 10 с, после третьей 20 с — и так до 300 с.
/// `attempts <= 1` даёт базу: воркер уже увеличил счётчик при взятии задачи.
pub fn backoff_seconds(attempts: i32) -> f64 {
    let step = attempts.saturating_sub(1).clamp(0, 16);
    (BACKOFF_BASE_SECS * 2f64.powi(step)).min(BACKOFF_MAX_SECS)
}

/// Поставить задачу в очередь.
///
/// Ключ идемпотентности БД вычисляет сама из `payload->>'job_id'` (колонка
/// `uidemp`, `UNIQUE (kind, uidemp)`). Повторная постановка той же пары
/// `(kind, job_id)` строку не создаёт и возвращает `None`.
///
/// # Ошибки
/// [`AppError::BadRequest`] — в `payload` нет непустого строкового `job_id`;
/// [`AppError::Database`] — сбой запроса (в том числе отказ CHECK-ов схемы).
pub async fn enqueue(
    pool: &PgPool,
    kind: &str,
    payload: &Value,
    scheduled_at: DateTime<Utc>,
) -> Result<Option<i64>, AppError> {
    payload
        .get("job_id")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            AppError::BadRequest(
                "payload обязан содержать непустое строковое поле job_id".to_owned(),
            )
        })?;

    let sql = "INSERT INTO jobs (kind, payload, scheduled_at) \
               VALUES ($1, $2::jsonb, $3) \
               ON CONFLICT (kind, uidemp) DO NOTHING \
               RETURNING id";
    let id = sqlx::query_scalar::<_, i64>(sql)
        .bind(kind)
        .bind(payload.to_string())
        .bind(scheduled_at)
        .fetch_optional(pool)
        .await?;

    Ok(id)
}

/// Снять ожидающие задачи вида `kind` по `task_id` из `payload`-а.
///
/// `keep` — ключ идемпотентности, который снимать не надо (`None` — снимать
/// все): повторное сохранение задачи не должно сбрасывать счётчик попыток уже
/// стоящей строки. Выполняющиеся строки (`status = 'running'`) не трогаются:
/// снять их безопасно нельзя, поэтому потребитель проверяет задачу заново
/// перед работой (напоминания — P6-T1).
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса.
pub async fn cancel_pending_for_task(
    pool: &PgPool,
    kind: &str,
    task_id: Uuid,
    keep: Option<&str>,
) -> Result<u64, AppError> {
    let deleted = sqlx::query(
        "DELETE FROM jobs WHERE kind = $1 AND status = 'pending' \
         AND payload->>'task_id' = $2 \
         AND ($3::text IS NULL OR payload->>'job_id' <> $3)",
    )
    .bind(kind)
    .bind(task_id.to_string())
    .bind(keep)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(deleted)
}

/// Взять до `limit` задач под аренду на `lease`.
///
/// Одним запросом: строки `pending` со сроком `scheduled_at <= now()` **и**
/// строки `running` с просроченной арендой (`lease_until <= now()`) переводятся
/// в `running`, `attempts` растёт, `lease_until = now() + lease`. Благодаря
/// `FOR UPDATE SKIP LOCKED` параллельный воркер пропускает уже занятые строки
/// вместо ожидания — одну задачу не возьмут двое.
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса.
pub async fn claim(pool: &PgPool, limit: i64, lease: Duration) -> Result<Vec<Job>, AppError> {
    claim_kinds(pool, &[], limit, lease).await
}

/// Как [`claim`], но только для перечисленных видов задач.
///
/// Пустой список — все виды: так работает воркер в проде (один процесс на всю
/// очередь). Испытаниям фильтр нужен потому, что таблица `jobs` общая на весь
/// прогон `cargo test --workspace`: неотфильтрованный тик забирал бы строки
/// соседних наборов, а неизвестный обработчику вид помечается `failed` — чужая
/// задача была бы испорчена, а её набор краснел бы не по своей вине.
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса.
pub async fn claim_kinds(
    pool: &PgPool,
    kinds: &[String],
    limit: i64,
    lease: Duration,
) -> Result<Vec<Job>, AppError> {
    let kinds = if kinds.is_empty() {
        None
    } else {
        Some(kinds.to_vec())
    };
    let sql = concat!(
        "UPDATE jobs SET \
           status = 'running', \
           attempts = attempts + 1, \
           lease_until = now() + make_interval(secs => $2::double precision), \
           last_error = NULL \
         WHERE id IN ( \
           SELECT id FROM jobs \
           WHERE ((status = 'pending' AND scheduled_at <= now()) \
              OR (status = 'running' AND lease_until IS NOT NULL AND lease_until <= now())) \
             AND ($3::text[] IS NULL OR kind = ANY($3)) \
           ORDER BY scheduled_at ASC, id ASC \
           LIMIT $1 \
           FOR UPDATE SKIP LOCKED \
         ) \
         RETURNING ",
        job_columns!()
    );

    let rows = sqlx::query(sql)
        .bind(limit)
        .bind(lease.as_secs_f64())
        .bind(kinds)
        .fetch_all(pool)
        .await?;

    rows.iter().map(job_from_row).collect()
}

/// Продлить аренду задачи (для долгих обработчиков).
///
/// `true` — аренда продлена; `false` — задача больше не в работе (её отобрал
/// другой воркер по просроченной аренде), продлевать нечего.
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса.
pub async fn heartbeat(pool: &PgPool, id: i64, lease: Duration) -> Result<bool, AppError> {
    let sql = "UPDATE jobs \
               SET lease_until = now() + make_interval(secs => $2::double precision) \
               WHERE id = $1 AND status = 'running' \
               RETURNING id";
    let updated = sqlx::query_scalar::<_, i64>(sql)
        .bind(id)
        .bind(lease.as_secs_f64())
        .fetch_optional(pool)
        .await?;

    Ok(updated.is_some())
}

/// Пометь задачу выполненной: `status = 'done'`, аренда и текст отказа сняты.
///
/// `true` — задача была в работе и закрыта; `false` — строки нет или её уже
/// закрыл/перехватил другой воркер.
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса.
pub async fn complete(pool: &PgPool, id: i64) -> Result<bool, AppError> {
    let sql = "UPDATE jobs \
               SET status = 'done', lease_until = NULL, last_error = NULL \
               WHERE id = $1 AND status = 'running' \
               RETURNING id";
    let updated = sqlx::query_scalar::<_, i64>(sql)
        .bind(id)
        .fetch_optional(pool)
        .await?;

    Ok(updated.is_some())
}

/// Отметить неудачу задачи.
///
/// `permanent = true` — отказ не зависит от попытки (неизвестный `kind`,
/// невосстановимые данные): задача сразу уходит в `failed` и не крутится
/// `max_attempts` раз. Иначе: пока `attempts < max_attempts` задача возвращается
/// в `pending` со сроком `now() + `[`backoff_seconds`]`; при исчерпании попыток —
/// `failed`. Возвращает новый статус; `None` — строки нет.
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса.
pub async fn fail(
    pool: &PgPool,
    id: i64,
    error: &str,
    permanent: bool,
    response_code: Option<i32>,
) -> Result<Option<JobStatus>, AppError> {
    // Задержку считаем в Rust (единственный источник правила), поэтому сначала
    // читаем `attempts`. Гонки нет: `fail` зовёт только владелец аренды строки.
    let attempts = sqlx::query_scalar::<_, i32>("SELECT attempts FROM jobs WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    let Some(attempts) = attempts else {
        return Ok(None);
    };

    let sql = "UPDATE jobs SET \
                 status = CASE WHEN $2::boolean OR attempts >= max_attempts \
                               THEN 'failed' ELSE 'pending' END, \
                 scheduled_at = CASE WHEN $2::boolean OR attempts >= max_attempts \
                                     THEN scheduled_at \
                                     ELSE now() + make_interval(secs => $3::double precision) END, \
                 lease_until = NULL, \
                 last_error = $4, \
                 response_code = $5 \
               WHERE id = $1 \
               RETURNING status";
    let raw = sqlx::query_scalar::<_, String>(sql)
        .bind(id)
        .bind(permanent)
        .bind(backoff_seconds(attempts))
        .bind(error)
        .bind(response_code)
        .fetch_optional(pool)
        .await?;

    match raw {
        Some(status) => Ok(Some(status.parse().map_err(|err| {
            tracing::error!(error = %err, "jobs: БД вернула неизвестный статус задачи");
            AppError::Internal
        })?)),
        None => Ok(None),
    }
}

/// Вернуть взятую задачу в очередь, не списывая попытку.
///
/// Нужно при остановке: строка уже помечена `running` с `attempts + 1`, но
/// обработчик не запускался, поэтому попытка не потрачена.
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса.
pub async fn release(pool: &PgPool, id: i64) -> Result<bool, AppError> {
    let sql = "UPDATE jobs \
               SET status = 'pending', \
                   attempts = GREATEST(attempts - 1, 0), \
                   lease_until = NULL \
               WHERE id = $1 AND status = 'running' \
               RETURNING id";
    let updated = sqlx::query_scalar::<_, i64>(sql)
        .bind(id)
        .fetch_optional(pool)
        .await?;

    Ok(updated.is_some())
}

/// Текущее состояние задачи по id (`None` — строки нет).
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса.
pub async fn state(pool: &PgPool, id: i64) -> Result<Option<Job>, AppError> {
    let sql = concat!("SELECT ", job_columns!(), " FROM jobs WHERE id = $1");
    let row = sqlx::query(sql).bind(id).fetch_optional(pool).await?;

    match row {
        Some(row) => Ok(Some(job_from_row(&row)?)),
        None => Ok(None),
    }
}

/// Глубина очереди: сколько задач ждёт выполнения (`status = 'pending'`).
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса.
pub async fn depth(pool: &PgPool) -> Result<i64, AppError> {
    let count = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM jobs WHERE status = 'pending'")
        .fetch_one(pool)
        .await?;

    Ok(count)
}

/// Сколько задач **этого вида** ждёт выполнения (`pending`).
///
/// Отличие от [`depth`]: та считает всю очередь (метрика «сколько всего не
/// сделано»), эта — один вид. Нужна там, где интересен один поток работ
/// (напоминания, синхронизация) и там, где по общей таблице нельзя утверждать
/// точное число: испытания соседних наборов пишут в `jobs` параллельно.
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса.
pub async fn depth_of_kind(pool: &PgPool, kind: &str) -> Result<i64, AppError> {
    let count = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM jobs WHERE status = 'pending' AND kind = $1",
    )
    .bind(kind)
    .fetch_one(pool)
    .await?;

    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_exponentially_and_caps() {
        assert_eq!(
            backoff_seconds(0),
            BACKOFF_BASE_SECS,
            "нулевая попытка — база"
        );
        assert_eq!(backoff_seconds(1), 5.0);
        assert_eq!(backoff_seconds(2), 10.0);
        assert_eq!(backoff_seconds(3), 20.0);
        assert_eq!(backoff_seconds(4), 40.0);
        assert_eq!(backoff_seconds(7), BACKOFF_MAX_SECS, "потолок держит");
        assert_eq!(
            backoff_seconds(1_000),
            BACKOFF_MAX_SECS,
            "и не переполняется"
        );
        assert!(backoff_seconds(2) > backoff_seconds(1), "задержка растёт");
    }
}
