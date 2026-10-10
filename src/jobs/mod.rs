//! Фоновая очередь работ (P4-T1).
//!
//! Очередь лежит в `PostgreSQL` (таблица `jobs`, миграция
//! `20261003000000_initial_schema.sql`): постановка с ключом идемпотентности,
//! взятие строки через `FOR UPDATE SKIP LOCKED` с арендой (lease), продление
//! аренды, завершение/провал с экспоненциальным повтором и реестр обработчиков
//! по `kind`.
//!
//! Модуль разделён на два слоя:
//! * [`queue`] — SQL-слой (все запросы — статические литералы с bind-параметрами,
//!   инвариант `AGENTS.md`: сборки SQL строкой нет);
//! * [`worker`] — реестр обработчиков ([`worker::JobHandler`]) и цикл
//!   воркер-процесса с корректной остановкой.
//!
//! Конкретные обработчики (`voice`, `calendar`, `reminder`) в P4-T1 не входят:
//! реестр отдаётся точкой входа пустым.
//!
//! Статус `running` означает «арендована» — вместе с `lease_until`; отдельного
//! статуса `leased` нет. Просроченная аренда возвращается в оборот тем же
//! запросом [`queue::claim`], поэтому падение воркера не теряет задачу.

pub mod queue;
pub mod worker;

use std::str::FromStr;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::Row;

use crate::error::AppError;

/// Тип задачи (колонка `jobs.kind`, plain `TEXT`).
///
/// Держим строкой, а не энумом: список `kind` расширяется обработчиками
/// (`voice.process`, `calendar.connect`, `calendar.sync`, `reminder.send`),
/// а неизвестный `kind` в очереди не должен ломать чтение — его обрабатывает
/// реестр ([`worker::Handlers`]).
pub type JobKind = String;

/// Статус задачи (колонка `jobs.status`, `TEXT` ∈ {pending, running, done, failed}).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    /// Ждёт выполнения (`status = 'pending'`).
    Pending,
    /// Арендована воркером (`status = 'running'` + `lease_until`).
    Running,
    /// Успешно завершена (`status = 'done'`).
    Done,
    /// Провалена после исчерпания попыток (`status = 'failed'`).
    Failed,
}

impl JobStatus {
    /// Строка для колонки `jobs.status`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }
}

impl FromStr for JobStatus {
    type Err = UnknownJobStatus;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        match raw {
            "pending" => Ok(Self::Pending),
            "running" => Ok(Self::Running),
            "done" => Ok(Self::Done),
            "failed" => Ok(Self::Failed),
            other => Err(UnknownJobStatus(other.to_owned())),
        }
    }
}

impl std::fmt::Display for JobStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// В колонке `jobs.status` оказалось значение вне CHECK-а схемы.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownJobStatus(String);

impl std::fmt::Display for UnknownJobStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "неизвестный статус задачи: {}", self.0)
    }
}

impl std::error::Error for UnknownJobStatus {}

/// Строка таблицы `jobs`, прочитанная из БД.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Job {
    /// Первичный ключ (колонка `id`).
    pub id: i64,
    /// Тип задачи (колонка `kind`).
    pub kind: JobKind,
    /// Полезная нагрузка (колонка `payload`, JSONB) — разобранный JSON.
    pub payload: Value,
    /// Ключ идемпотентности (колонка `uidemp`, GENERATED из `payload->>'job_id'`).
    pub uidemp: Option<String>,
    /// Когда задача доступна к выполнению (колонка `scheduled_at`).
    pub scheduled_at: DateTime<Utc>,
    /// Текущий статус (колонка `status`).
    pub status: JobStatus,
    /// Сколько раз задачу брали в работу (колонка `attempts`).
    pub attempts: i32,
    /// Предел попыток (колонка `max_attempts`).
    pub max_attempts: i32,
    /// До какого момента действительна аренда (колонка `lease_until`).
    pub lease_until: Option<DateTime<Utc>>,
    /// Текст последнего отказа (колонка `last_error`).
    pub last_error: Option<String>,
    /// Когда строка создана (колонка `created_at`).
    pub created_at: DateTime<Utc>,
}

/// Список колонок строки `jobs` для `RETURNING`/`SELECT`.
///
/// Макрос, а не константа: запросы остаются статическими литералами
/// (`concat!` раскрывается на этапе компиляции), а список колонок — в одном
/// месте. `payload` читается как `TEXT` (не через `sqlx::types::Json`), поэтому
/// сборка не требует фичи `sqlx/json`: список зависимостей §4 ТЗ не меняется.
macro_rules! job_columns {
    () => {
        "id, kind, payload::text AS payload, uidemp, scheduled_at, status, \
         attempts, max_attempts, lease_until, last_error, created_at"
    };
}

pub(crate) use job_columns;

/// Собрать [`Job`] из строки БД.
///
/// # Ошибки
/// [`AppError::Internal`] — битая строка: неизвестный `status` или нечитаемый
/// JSON в `payload`. Детали уходят в лог, наружу — ничего (инвариант: наружу
/// внутренние детали не отдаются).
pub(crate) fn job_from_row(row: &sqlx::postgres::PgRow) -> Result<Job, AppError> {
    let raw_status: String = row.try_get("status")?;
    let status = JobStatus::from_str(&raw_status).map_err(|err| {
        tracing::error!(error = %err, "jobs: некорректный статус в строке БД");
        AppError::Internal
    })?;
    let raw_payload: String = row.try_get("payload")?;
    let payload: Value = serde_json::from_str(&raw_payload).map_err(|err| {
        tracing::error!(error = %err, "jobs: payload не разбирается как JSON");
        AppError::Internal
    })?;

    Ok(Job {
        id: row.try_get("id")?,
        kind: row.try_get("kind")?,
        payload,
        uidemp: row.try_get("uidemp")?,
        scheduled_at: row.try_get("scheduled_at")?,
        status,
        attempts: row.try_get("attempts")?,
        max_attempts: row.try_get("max_attempts")?,
        lease_until: row.try_get("lease_until")?,
        last_error: row.try_get("last_error")?,
        created_at: row.try_get("created_at")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_round_trips_through_db_strings() {
        for status in [
            JobStatus::Pending,
            JobStatus::Running,
            JobStatus::Done,
            JobStatus::Failed,
        ] {
            assert_eq!(status.as_str().parse::<JobStatus>(), Ok(status));
            assert_eq!(status.to_string(), status.as_str());
        }
        assert_eq!(
            "banana".parse::<JobStatus>(),
            Err(UnknownJobStatus("banana".to_owned()))
        );
    }
}
