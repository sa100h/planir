//! P6-T1 · планирование напоминаний: постановка, перенос, отмена.
//!
//! Правила, зафиксированные здесь:
//!
//! 1. **Один момент — одна строка очереди.** Ключ идемпотентности —
//!    `{задача}:{момент}` (`jobs.uidemp`), поэтому повторное сохранение задачи
//!    без смены срока строку не плодит: `ON CONFLICT (kind, uidemp) DO NOTHING`.
//! 2. **Перенос срока снимает старое напоминание** — иначе пользователь получил
//!    бы два: по старому сроку и по новому. Снятие идёт по `task_id` из
//!    `payload`-а и не трогает строку с новым ключом.
//! 3. **Завершённая задача не напоминает.** `done`/`canceled` снимают ожидающие
//!    напоминания, новых не ставят (`TaskStatus::Done`/`Canceled`).
//! 4. **Выключенные уведомления (`notify_enabled = false`) — тоже снятие:**
//!    профиль говорит «не писать», и держать строку в очереди незачем.
//! 5. **Момент в прошлом отправляется сразу** (`scheduled_at = max(момент, now)`):
//!    задача с просроченным сроком должна напомнить о себе, а не молчать.
//! 6. **Отмена не удаляет выполняющуюся строку** (`status = 'running'`): её
//!    нельзя снять безопасно, поэтому диспетчер перед отправкой обязан заново
//!    проверить задачу — карта диспетчера (следующая часть P6-T1) делает это
//!    первым же шагом.
//!
//! Ошибки планирования не отменяют саму задачу: вызывающий (HTTP-маршрут,
//! голосовое подтверждение, кнопка бота) уже сохранил её, и падать с 500 из-за
//! очереди — значит показывать пользователю отказ там, где работа сделана.
//! Поэтому спутник изменений — [`reschedule`]/[`cancel`] с логом причины, а не
//! перевод отказа в ответ.

use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use crate::error::AppError;
use crate::jobs::queue;
use crate::tasks::domain::{Task, TaskStatus};

/// Вид задачи очереди: отправка напоминания.
pub const REMINDER_JOB_KIND: &str = "reminder.send";

/// Ключ идемпотентности напоминания: задача и момент отправки.
///
/// Момент — с микросекундной точностью и `Z`: это ровно та точность, которую
/// хранит `timestamptz`, поэтому ключ не меняется от круга через базу.
pub fn reminder_key(task_id: Uuid, remind_at: DateTime<Utc>) -> String {
    format!(
        "{task_id}:{}",
        remind_at.to_rfc3339_opts(SecondsFormat::Micros, true)
    )
}

/// Момент напоминания задачи.
///
/// Источник истины — `remind_at` задачи: его проставляет репозиторий при
/// создании и обновлении (`due_at − offset` профиля, если явного напоминания
/// нет). `offset_min` нужен только для строк без `remind_at` — например,
/// записанных до появления напоминаний.
pub fn remind_at_for(task: &Task, offset_min: i32) -> Option<DateTime<Utc>> {
    task.remind_at.or_else(|| {
        task.due_at
            .map(|due| due - chrono::Duration::minutes(i64::from(offset_min)))
    })
}

/// Что вышло из планирования — числами, а не «успех».
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReminderOutcome {
    /// Момент, на который должно сработать напоминание; `None` — не нужно.
    pub remind_at: Option<DateTime<Utc>>,
    /// Момент постановки в очередь (может быть «сейчас» для просроченного).
    pub scheduled_at: Option<DateTime<Utc>>,
    /// Сколько ожидающих строк снято этим вызовом.
    pub cancelled: u64,
    /// Строка создана именно сейчас; `false` — такая уже стояла.
    pub queued: bool,
}

impl ReminderOutcome {
    /// Стоит ли напоминание в очереди после этого вызова.
    pub fn is_scheduled(&self) -> bool {
        self.scheduled_at.is_some()
    }
}

/// Поставить (или пересчитать) напоминание задачи.
///
/// Снимает ожидающие напоминания этой задачи, кроме того, которое ставится
/// сейчас, и при необходимости создаёт новое.
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса.
pub async fn reschedule(
    pool: &PgPool,
    user_id: Uuid,
    task: &Task,
    offset_min: i32,
    notify_enabled: bool,
) -> Result<ReminderOutcome, AppError> {
    let wanted = match task.status {
        TaskStatus::Done | TaskStatus::Canceled => None,
        _ if !notify_enabled => None,
        _ => remind_at_for(task, offset_min),
    };

    let Some(remind_at) = wanted else {
        let cancelled = cancel(pool, task.id).await?;
        return Ok(ReminderOutcome {
            remind_at: None,
            scheduled_at: None,
            cancelled,
            queued: false,
        });
    };

    let key = reminder_key(task.id, remind_at);
    // Снимаем всё, что стояло на другие моменты, — но не строку с этим ключом:
    // повторное сохранение задачи не должно сбрасывать счётчик попыток.
    let cancelled =
        queue::cancel_pending_for_task(pool, REMINDER_JOB_KIND, task.id, Some(&key)).await?;

    let now = Utc::now();
    let at = if remind_at > now { remind_at } else { now };
    let payload = json!({
        "job_id": key,
        "task_id": task.id.to_string(),
        "user_id": user_id.to_string(),
        "remind_at": remind_at.to_rfc3339_opts(SecondsFormat::Micros, true),
    });
    let queued = queue::enqueue(pool, REMINDER_JOB_KIND, &payload, at)
        .await?
        .is_some();

    Ok(ReminderOutcome {
        remind_at: Some(remind_at),
        scheduled_at: Some(at),
        cancelled,
        queued,
    })
}

/// Снять все ожидающие напоминания задачи.
///
/// Нужна там, где задача исчезает или становится ненужной: `done`, `canceled`,
/// удаление. Возвращает число снятых строк.
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса.
pub async fn cancel(pool: &PgPool, task_id: Uuid) -> Result<u64, AppError> {
    queue::cancel_pending_for_task(pool, REMINDER_JOB_KIND, task_id, None).await
}

/// Пересчитать напоминание и **не** пропустить наружу отказ очереди.
///
/// Вызывается сразу после изменения задачи (HTTP, бот, голосовое подтверждение):
/// задача уже сохранена, и возвращать пользователю отказ из-за напоминания —
/// значит врать, что работа не сделана. Причина отказа остаётся в логе.
pub async fn reschedule_logged(
    pool: &PgPool,
    user_id: Uuid,
    task: &Task,
    offset_min: i32,
    notify_enabled: bool,
) {
    match reschedule(pool, user_id, task, offset_min, notify_enabled).await {
        Ok(outcome) => tracing::debug!(
            task_id = %task.id,
            remind_at = ?outcome.remind_at,
            queued = outcome.queued,
            cancelled = outcome.cancelled,
            "напоминание пересчитано"
        ),
        Err(err) => tracing::warn!(
            task_id = %task.id,
            error = %err,
            "напоминание не пересчитано"
        ),
    }
}

/// Снять напоминания задачи, не пропуская наружу отказ очереди (см.
/// [`reschedule_logged`]).
pub async fn cancel_logged(pool: &PgPool, task_id: Uuid) {
    match cancel(pool, task_id).await {
        Ok(0) => {}
        Ok(removed) => tracing::debug!(%task_id, removed, "напоминания сняты"),
        Err(err) => tracing::warn!(%task_id, error = %err, "напоминания не сняты"),
    }
}
