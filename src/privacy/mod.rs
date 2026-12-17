//! Модуль `privacy` (P8-T1 · privacy-152fz): согласие, ретеншн, удаление данных.
//!
//! Три обязанности, которые закрывает модуль:
//!
//! * **удаление по требованию субъекта** — [`delete_user_data`]: строки
//!   пользователя во всех таблицах, объекты аудио в приватном хранилище и
//!   записи очереди, в которых лежит расшифровка голоса. Работу выполняет
//!   задача вида [`DELETION_JOB_KIND`], а HTTP-запрос её только ставит
//!   (`DELETE /api/v1/me` отвечает 202 — см. `http::routes::privacy`);
//! * **ретеншн** — [`run_retention`]: аудио и следы очереди 7 суток, аудит 90
//!   суток (сроки — [`AUDIO_TTL_DAYS`], [`JOBS_TTL_DAYS`], [`AUDIT_TTL_DAYS`]);
//! * **трансграничная передача** — отдельная метка `users.cross_border_consent_at`
//!   (ставится вместе с основным согласием: `users::repo::grant_consent`).
//!
//! Инварианты репозитория соблюдены: все запросы — статические литералы с
//! bind-параметрами (сборки SQL строкой нет), сроки считает
//! `make_interval(days => $n)`, наружу внутренние детали не отдаются.
//!
//! Порядок удаления принципиален: **сначала объекты в хранилище, потом строки**.
//! Ключи объектов живут в `voice_uploads`; удалив строки раньше, мы потеряли бы
//! ключи и оставили аудио в бакете навсегда. Если хранилище недоступно или не
//! сконфигурировано, задача возвращается в очередь временным отказом: «удалено»
//! без удаления объектов было бы ложью.

use std::sync::Arc;

use chrono::{DateTime, Duration as ChronoDuration, Utc};
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::PgConnection;
use sqlx::postgres::PgPool;
use uuid::Uuid;

use crate::error::AppError;
use crate::feedback::repo::screenshot_keys_for_user;
use crate::jobs::queue;
use crate::jobs::worker::{JobError, JobFuture, JobHandler};
use crate::storage::{ObjectStore, StorageError};

/// Вид задачи удаления данных пользователя (§3 ТЗ).
pub const DELETION_JOB_KIND: &str = "data_delete";

/// Вид задачи обслуживания сроков хранения (ретеншн).
pub const RETENTION_JOB_KIND: &str = "retention.sweep";

/// Срок хранения аудио и записей очереди, суток.
pub const AUDIO_TTL_DAYS: i32 = 7;

/// Срок хранения записей очереди, суток (`jobs`).
pub const JOBS_TTL_DAYS: i32 = 7;

/// Срок хранения технического журнала, суток (`audit_log`).
pub const AUDIT_TTL_DAYS: i32 = 90;

/// Сколько строк берём за один проход ретеншна.
///
/// Ограничение намеренное: удаление проходами не держит длинную транзакцию и
/// переживает остановку воркера. Остаток снимет следующий запуск.
pub const RETENTION_BATCH: i64 = 500;

/// Период между проходами ретеншна, секунды (сутки).
pub const RETENTION_PERIOD_SECS: i64 = 24 * 60 * 60;

/// Сроки хранения для одного прохода ретеншна.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetentionTtl {
    /// Аудио и расшифровки (`voice_uploads`), суток.
    pub audio_days: i32,
    /// Записи очереди (`jobs`), суток.
    pub jobs_days: i32,
    /// Технический журнал (`audit_log`), суток.
    pub audit_days: i32,
}

impl Default for RetentionTtl {
    fn default() -> Self {
        Self {
            audio_days: AUDIO_TTL_DAYS,
            jobs_days: JOBS_TTL_DAYS,
            audit_days: AUDIT_TTL_DAYS,
        }
    }
}

/// Что удалено при выполнении задачи `data_delete`.
///
/// Числа — для отчёта и лога: по ним видно, что удаление действительно
/// произошло, а не «прошло без ошибок».
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeletionReport {
    /// Идентификатор записи пользователя (`None` — удалять было нечего).
    pub user_id: Option<Uuid>,
    /// Строки `voice_uploads` пользователя.
    pub audio_uploads_deleted: u64,
    /// Объекты аудио, удалённые из приватного хранилища.
    pub audio_objects_deleted: u64,
    /// Строки `feedback`, удалённые в транзакции удаления аккаунта.
    pub feedback_screenshots_deleted: u64,
    /// Скриншоты, удалённые из приватного хранилища.
    pub feedback_screenshot_objects_deleted: u64,
    /// Записи очереди, в которых лежали данные пользователя.
    pub queue_rows_deleted: u64,
    /// Строки технического журнала по пользователю.
    pub audit_rows_deleted: u64,
    /// Строки `users` (каскадом уносит задачи, календарь, подтверждения, аудио).
    pub users_deleted: u64,
}

/// Что удалено при проходе ретеншна.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetentionReport {
    /// Строки `voice_uploads` старше срока.
    pub audio_uploads_deleted: u64,
    /// Объекты аудио старше срока, удалённые из хранилища.
    pub audio_objects_deleted: u64,
    /// Записи очереди старше срока (только завершённые и проваленные).
    pub queue_rows_deleted: u64,
    /// Строки технического журнала старше срока.
    pub audit_rows_deleted: u64,
    /// Ключ идемпотентности следующего прохода (для отчёта и лога).
    pub next_run_job_id: Option<String>,
}

/// Ключ идемпотентности прохода ретеншна на дату.
///
/// Ключ — сутки UTC: повторная постановка в те же сутки вторую строку не
/// создаст (`UNIQUE (kind, uidemp)`), поэтому саморасписание не плодит проходы.
pub fn retention_job_id(at: DateTime<Utc>) -> String {
    format!("retention:{}", at.format("%Y-%m-%d"))
}

/// Поставить проход ретеншна на момент `at`.
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса; [`AppError::BadRequest`] — внутренняя
/// ошибка формирования нагрузки (недостижима: `job_id` непустой).
pub async fn schedule_retention(pool: &PgPool, at: DateTime<Utc>) -> Result<Option<i64>, AppError> {
    let job_id = retention_job_id(at);
    let payload = json!({ "job_id": job_id, "scheduled_for": at.to_rfc3339() });
    queue::enqueue(pool, RETENTION_JOB_KIND, &payload, at).await
}

/// Поставить задачу удаления данных пользователя.
///
/// `job_id` формирует вызывающий (UUID из HTTP-запроса): он же возвращается
/// клиенту как `deletionId`, поэтому пользователь видит, какая именно задача
/// поставлена. Повторная постановка с тем же `job_id` второй строки не создаёт.
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса; [`AppError::BadRequest`] — пустой
/// `job_id`.
pub async fn enqueue_deletion(
    pool: &PgPool,
    tg_user_id: i64,
    job_id: &str,
) -> Result<Option<i64>, AppError> {
    let payload = json!({ "job_id": job_id, "tg_user_id": tg_user_id });
    queue::enqueue(pool, DELETION_JOB_KIND, &payload, Utc::now()).await
}

/// Удалить все данные пользователя: строки в БД и объекты аудио и скриншотов.
///
/// Последовательность: ключи объектов → объекты в хранилище → записи очереди →
/// журнал аудита → строка `users` (каскады снимают `tasks`,
/// `calendar_connections` вместе с `calendar_events`, `pending_confirms`,
/// `voice_uploads` и `feedback`).
///
/// Записи очереди самого вида [`DELETION_JOB_KIND`] не удаляются: это
/// технический след выполнения (в них нет расшифровки), его снимает ретеншн по
/// семидневному сроку. Расшифровки лежат в нагрузке `voice.process` — эти строки
/// удаляются.
///
/// # Ошибки
/// [`JobError::Transient`] — БД или хранилище недоступны, либо хранилище не
/// сконфигурировано, а объекты есть: задачу нужно повторить. `Ok` с нулями —
/// пользователя в базе нет (удалять нечего).
pub async fn delete_user_data(
    pool: &PgPool,
    store: Option<&Arc<dyn ObjectStore>>,
    tg_user_id: i64,
) -> Result<DeletionReport, JobError> {
    let user_id: Option<Uuid> = sqlx::query_scalar("SELECT id FROM users WHERE tg_user_id = $1")
        .bind(tg_user_id)
        .fetch_optional(pool)
        .await
        .map_err(db_error)?;

    let Some(user_id) = user_id else {
        return Ok(DeletionReport::default());
    };

    let keys: Vec<String> =
        sqlx::query_scalar("SELECT object_key FROM voice_uploads WHERE user_id = $1")
            .bind(user_id)
            .fetch_all(pool)
            .await
            .map_err(db_error)?;

    // Скриншоты заявок: ключи живут в `feedback`, но строки уносятся каскадом
    // `DELETE FROM users` — ключи собираем до этого, иначе файлы сиротами
    // останутся в бакете (ТЗ §5).
    let screenshot_keys: Vec<String> = screenshot_keys_for_user(pool, user_id)
        .await
        .map_err(db_error)?;

    let mut report = DeletionReport {
        user_id: Some(user_id),
        audio_uploads_deleted: keys.len() as u64,
        ..DeletionReport::default()
    };

    // Объекты — до строк: ключи живут в `voice_uploads` и `feedback`, и то,
    // что не удалено сейчас, придётся удалять вслепую.
    if !keys.is_empty() || !screenshot_keys.is_empty() {
        let Some(store) = store else {
            return Err(JobError::transient(
                "хранилище объектов не сконфигурировано: объекты пользователя удалить нечем",
            ));
        };
        for key in &keys {
            store.delete(key.clone()).await.map_err(storage_error)?;
            report.audio_objects_deleted += 1;
        }
        for key in &screenshot_keys {
            store.delete(key.clone()).await.map_err(storage_error)?;
            report.feedback_screenshot_objects_deleted += 1;
        }
    }

    let mut tx = pool.begin().await.map_err(db_error)?;
    let queue_rows = delete_queue_rows(&mut tx, user_id, tg_user_id).await?;
    report.queue_rows_deleted = queue_rows;

    let audit_rows = sqlx::query("DELETE FROM audit_log WHERE user_id = $1")
        .bind(tg_user_id)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?
        .rows_affected();
    report.audit_rows_deleted = audit_rows;

    // Строки `feedback` удаляем явно, а не полагаемся на DB-каскад: ключи
    // уже ушли в хранилище выше, а каскад может отсутствовать там, где
    // схема отставала от миграции (локальный стенд). Кросс-проверка
    // счётчиков смысла не теряет — строки всё равно удаляются.
    let feedback_deleted = sqlx::query("DELETE FROM feedback WHERE user_id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?
        .rows_affected();
    report.feedback_screenshots_deleted = feedback_deleted;

    let users_deleted = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?
        .rows_affected();
    report.users_deleted = users_deleted;

    tx.commit().await.map_err(db_error)?;

    Ok(report)
}

/// Снять записи очереди с данными пользователя (кроме самой задачи удаления).
async fn delete_queue_rows(
    tx: &mut PgConnection,
    user_id: Uuid,
    tg_user_id: i64,
) -> Result<u64, JobError> {
    let rows = sqlx::query(
        "DELETE FROM jobs \
         WHERE (payload->>'user_id' = $1 OR payload->>'tg_user_id' = $2) \
           AND kind <> $3",
    )
    .bind(user_id.to_string())
    .bind(tg_user_id.to_string())
    .bind(DELETION_JOB_KIND)
    .execute(tx)
    .await
    .map_err(db_error)?
    .rows_affected();

    Ok(rows)
}

/// Один проход ретеншна: снять данные, срок которых истёк, и назначить следующий.
///
/// # Ошибки
/// [`JobError::Transient`] — БД или хранилище недоступны, либо хранилище не
/// сконфигурировано, а просроченные объекты есть. Повтор безопасен: удаление
/// идемпотентно.
pub async fn run_retention(
    pool: &PgPool,
    store: Option<&Arc<dyn ObjectStore>>,
    ttl: RetentionTtl,
) -> Result<RetentionReport, JobError> {
    let mut report = RetentionReport::default();

    let expired: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT id, object_key FROM voice_uploads \
         WHERE created_at < now() - make_interval(days => $1) \
         ORDER BY created_at ASC LIMIT $2",
    )
    .bind(ttl.audio_days)
    .bind(RETENTION_BATCH)
    .fetch_all(pool)
    .await
    .map_err(db_error)?;

    if !expired.is_empty() {
        let Some(store) = store else {
            return Err(JobError::transient(
                "хранилище объектов не сконфигурировано: просроченное аудио удалить нечем",
            ));
        };
        for (_, key) in &expired {
            store.delete(key.clone()).await.map_err(storage_error)?;
            report.audio_objects_deleted += 1;
        }

        let ids: Vec<Uuid> = expired.iter().map(|(id, _)| *id).collect();
        report.audio_uploads_deleted = sqlx::query("DELETE FROM voice_uploads WHERE id = ANY($1)")
            .bind(&ids)
            .execute(pool)
            .await
            .map_err(db_error)?
            .rows_affected();
    }

    // Очередь: только завершённые записи. Незавершённую работу по возрасту не
    // удаляем — строка в `pending`/`running` это ещё не сделанная задача.
    report.queue_rows_deleted = sqlx::query(
        "DELETE FROM jobs \
         WHERE created_at < now() - make_interval(days => $1) \
           AND status IN ('done','failed')",
    )
    .bind(ttl.jobs_days)
    .execute(pool)
    .await
    .map_err(db_error)?
    .rows_affected();

    report.audit_rows_deleted =
        sqlx::query("DELETE FROM audit_log WHERE created_at < now() - make_interval(days => $1)")
            .bind(ttl.audit_days)
            .execute(pool)
            .await
            .map_err(db_error)?
            .rows_affected();

    let next_at = Utc::now() + ChronoDuration::seconds(RETENTION_PERIOD_SECS);
    match schedule_retention(pool, next_at).await {
        Ok(_) => report.next_run_job_id = Some(retention_job_id(next_at)),
        // Следующий проход не поставлен — отказ временный: повтор прохода
        // безопасен (удаления идемпотентны), а без повтора ретеншн встал бы.
        Err(err) => {
            tracing::error!(error = %err, "privacy: следующий проход ретеншна не поставлен");
            return Err(JobError::transient(
                "следующий проход ретеншна не поставлен",
            ));
        }
    }

    Ok(report)
}

/// Обработчик задачи [`DELETION_JOB_KIND`].
pub struct DeletionHandler {
    pool: PgPool,
    store: Option<Arc<dyn ObjectStore>>,
}

impl DeletionHandler {
    /// Обработчик удаления данных; `store` — приватное хранилище аудио.
    pub fn new(pool: PgPool, store: Option<Arc<dyn ObjectStore>>) -> Self {
        Self { pool, store }
    }
}

impl JobHandler for DeletionHandler {
    fn handle<'a>(&'a self, payload: Value) -> JobFuture<'a> {
        Box::pin(async move {
            let tg_user_id = payload
                .get("tg_user_id")
                .and_then(Value::as_i64)
                .ok_or_else(|| JobError::permanent("нагрузка задачи удаления без tg_user_id"))?;

            let report = delete_user_data(&self.pool, self.store.as_ref(), tg_user_id).await?;
            tracing::info!(
                users_deleted = report.users_deleted,
                audio_objects_deleted = report.audio_objects_deleted,
                queue_rows_deleted = report.queue_rows_deleted,
                audit_rows_deleted = report.audit_rows_deleted,
                "privacy: данные пользователя удалены по требованию"
            );
            Ok(())
        })
    }
}

/// Обработчик задачи [`RETENTION_JOB_KIND`].
pub struct RetentionHandler {
    pool: PgPool,
    store: Option<Arc<dyn ObjectStore>>,
}

impl RetentionHandler {
    /// Обработчик ретеншна; `store` — приватное хранилище аудио.
    pub fn new(pool: PgPool, store: Option<Arc<dyn ObjectStore>>) -> Self {
        Self { pool, store }
    }
}

impl JobHandler for RetentionHandler {
    fn handle<'a>(&'a self, payload: Value) -> JobFuture<'a> {
        Box::pin(async move {
            // Нагрузка прохода не несёт данных, кроме расписания: полезных
            // сведений о пользователе в ней нет.
            let scheduled_for = payload
                .get("scheduled_for")
                .and_then(Value::as_str)
                .unwrap_or("неизвестно");
            let report =
                run_retention(&self.pool, self.store.as_ref(), RetentionTtl::default()).await?;
            tracing::info!(
                scheduled_for,
                audio_uploads_deleted = report.audio_uploads_deleted,
                queue_rows_deleted = report.queue_rows_deleted,
                audit_rows_deleted = report.audit_rows_deleted,
                next_run = report.next_run_job_id.as_deref().unwrap_or("-"),
                "privacy: проход ретеншна выполнен"
            );
            Ok(())
        })
    }
}

/// Отказ БД → временный отказ задачи (повтор через очередь).
fn db_error(err: sqlx::Error) -> JobError {
    tracing::error!(error = %err, "privacy: запрос к базе не выполнен");
    JobError::transient("сбой базы данных")
}

/// Отказ хранилища → временный отказ задачи.
fn storage_error(err: StorageError) -> JobError {
    tracing::error!(error = %err, "privacy: хранилище объектов не ответило");
    JobError::transient("хранилище объектов недоступно")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retention_key_is_unique_per_utc_day() {
        let day = DateTime::parse_from_rfc3339("2026-10-13T05:00:00Z")
            .expect("метка времени разбирается")
            .with_timezone(&Utc);
        let same_day = DateTime::parse_from_rfc3339("2026-10-13T23:59:59Z")
            .expect("метка времени разбирается")
            .with_timezone(&Utc);
        let next_day = DateTime::parse_from_rfc3339("2026-10-14T00:00:01Z")
            .expect("метка времени разбирается")
            .with_timezone(&Utc);

        assert_eq!(retention_job_id(day), "retention:2026-10-13");
        assert_eq!(retention_job_id(day), retention_job_id(same_day));
        assert_ne!(retention_job_id(day), retention_job_id(next_day));
    }

    #[test]
    fn default_ttl_matches_152fz_periods() {
        let ttl = RetentionTtl::default();
        assert_eq!(ttl.audio_days, 7, "аудио хранится 7 суток");
        assert_eq!(ttl.jobs_days, 7, "следы очереди — 7 суток");
        assert_eq!(ttl.audit_days, 90, "аудит — 90 суток");
        assert!(ttl.audit_days > ttl.audio_days, "аудит живёт дольше аудио");
    }

    #[test]
    fn deletion_report_serializes_in_camel_case() {
        let report = DeletionReport {
            user_id: None,
            audio_uploads_deleted: 2,
            audio_objects_deleted: 2,
            feedback_screenshots_deleted: 1,
            feedback_screenshot_objects_deleted: 1,
            queue_rows_deleted: 1,
            audit_rows_deleted: 3,
            users_deleted: 1,
        };
        let json = serde_json::to_value(&report).expect("отчёт сериализуется");
        assert_eq!(json["usersDeleted"], 1);
        assert_eq!(json["audioObjectsDeleted"], 2);
        assert_eq!(json["feedbackScreenshotsDeleted"], 1);
        assert_eq!(json["feedbackScreenshotObjectsDeleted"], 1);
        assert_eq!(json["auditRowsDeleted"], 3);
    }
}
