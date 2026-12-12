//! P6-T1b · отправка напоминаний: повторная проверка задачи, джиттер, ретраи.
//!
//! Строка очереди `reminder.send` ставится планированием ([`super::schedule`]) и
//! попадает сюда, когда её взял воркер очереди (P4-T1). Что делает обработчик:
//!
//! 1. **Заново читает задачу.** Между постановкой и отправкой задача могла
//!    стать `done`/`canceled` или быть удалена — тогда напоминание не уходит
//!    вовсе. Это и есть AC «удаление задачи → отправки нет»: снять строку,
//!    которую воркер уже взял в работу (`status = 'running'`), безопасно нельзя
//!    (правило 6 в [`super::schedule`]), поэтому отмену догоняет проверка.
//! 2. **Проверяет настройку пользователя** (`notify_enabled`): выключенные
//!    уведомления — это не отправка, а тихое завершение строки.
//! 3. **Разводит одновременные напоминания** джиттером вверх: пачка задач с
//!    одним сроком не бьёт залпом в Telegram. Вверх, а не «±»: напомнить раньше
//!    срока хуже, чем на минуту позже (то же рассуждение, что в `bot::send`
//!    для пауз после `429`).
//! 4. **Отдаёт отправку очереди отправки** ([`SendQueue`]) — лимиты (P3-T3),
//!    дедупликация и остановка остаются её заботой. Отказ Bot API — временный:
//!    строка уходит в ретрай очереди (`max_attempts`), а не теряется.
//!
//! Обработчик — обычный [`JobHandler`]: регистрируется в `bin/jobs.rs` под видом
//! [`REMINDER_JOB_KIND`], никакого отдельного планировщика не требуется. «Тик
//! 30 с» — это пауза воркера очереди на пустой очереди ([`RunConfig::idle`]),
//! размер пачки — [`queue::DEFAULT_BATCH`]; оба берутся из P4-T1, а не
//! дублируются здесь.
//!
//! Отдельная забота — **глубина очереди**: если напоминаний скопилось больше
//! порога, это уже не «напоминания работают», а «очередь встала», и об этом надо
//! сказать оператору ([`check_depth`]).

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::bot::send::{SendQueue, SendRequest};
use crate::error::AppError;
use crate::jobs::worker::{JobError, JobFuture, JobHandler};
use crate::tasks::domain::TaskStatus;
use crate::tasks::repo as tasks_repo;

use super::schedule::REMINDER_JOB_KIND;

/// Верхняя граница разброса отправки (секунды): пачка одного срока расходится.
pub const DISPATCH_JITTER_SECS: u64 = 60;

/// Порог глубины очереди, после которого оператор получает алерт.
pub const DEPTH_ALERT_THRESHOLD: i64 = 10_000;

/// Как часто смотрим глубину очереди (секунды).
///
/// Раз в минуту: чаще смысла нет (очередь растёт часами, а не секундами), реже
/// — оператор узнаёт о заторе с опозданием.
pub const DEPTH_TICK_SECS: u64 = 60;

/// Почему напоминание не отправлено — факт, который попадает в лог.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkipReason {
    /// Задачи больше нет (удалена).
    Deleted,
    /// Задача завершена или отменена.
    Terminal(TaskStatus),
    /// Пользователь выключил уведомления.
    NotificationsOff,
    /// Нет очереди отправки (нет токена бота или Redis) — сказать нечем.
    NotConfigured,
}

impl SkipReason {
    /// Строка для лога.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Deleted => "задача удалена",
            Self::Terminal(_) => "задача завершена",
            Self::NotificationsOff => "уведомления выключены",
            Self::NotConfigured => "очередь отправки не собрана",
        }
    }
}

/// Что вышло из попытки отправки.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DispatchOutcome {
    /// Сообщение ушло в Telegram.
    Sent,
    /// Такую отправку уже делали (дедупликация очереди отправки).
    AlreadySent,
    /// Отправлять не стали — см. причину.
    Skipped(SkipReason),
}

/// Джиттер отправки: детерминированный от ключа задачи и момента.
///
/// Детерминированность — не украшение: по одному и тому же напоминанию повтор
/// (после ретрая) должен ждать столько же, а испытание может посчитать ожидание
/// без гаданий. Источник «случайности» — хеш ключа, новый крейт ради этого не
/// нужен.
pub fn dispatch_jitter(key: &str, max_secs: u64) -> Duration {
    if max_secs == 0 {
        return Duration::ZERO;
    }
    // FNV-1a: короткий, без зависимостей, распределение по модулю достаточное.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in key.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    Duration::from_secs(hash % max_secs)
}

/// Обработчик вида `reminder.send`.
pub struct ReminderDispatchHandler {
    /// Пул для повторного чтения задачи и профиля.
    pool: PgPool,
    /// Очередь отправки; `None` — нет токена бота или Redis (только лог).
    sender: Option<Arc<SendQueue>>,
    /// Верхняя граница джиттера (испытания берут меньшую).
    jitter: Duration,
}

impl ReminderDispatchHandler {
    /// Обработчик с настройками по умолчанию (джиттер [`DISPATCH_JITTER_SECS`]).
    pub fn new(pool: PgPool, sender: Option<Arc<SendQueue>>) -> Self {
        Self {
            pool,
            sender,
            jitter: Duration::from_secs(DISPATCH_JITTER_SECS),
        }
    }

    /// Обработчик с заданным джиттером (испытания: `Duration::ZERO`).
    pub fn with_jitter(mut self, jitter: Duration) -> Self {
        self.jitter = jitter;
        self
    }

    /// Отправить напоминание, если оно ещё нужно.
    ///
    /// # Ошибки
    /// [`JobError::Permanent`] — битая нагрузка (повторять нечего);
    /// [`JobError::Transient`] — сбой БД или Bot API (строка вернётся в очередь).
    pub async fn dispatch(&self, payload: Value) -> Result<DispatchOutcome, JobError> {
        let task_id = field_uuid(&payload, "task_id")?;
        let user_id = field_uuid(&payload, "user_id")?;
        let key = payload
            .get("job_id")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();

        // (1) Задача: удалена — молчим (AC «удаление задачи → отправки нет»).
        let task = match tasks_repo::get(&self.pool, user_id, task_id).await {
            Ok(Some(task)) => task,
            Ok(None) => return Ok(self.skip(task_id, SkipReason::Deleted)),
            Err(err) => return Err(JobError::Transient(err.to_string())),
        };

        // (2) Завершённая/отменённая задача не напоминает.
        if matches!(task.status, TaskStatus::Done | TaskStatus::Canceled) {
            return Ok(self.skip(task_id, SkipReason::Terminal(task.status)));
        }

        // (3) Профиль: чат получателя, включённость уведомлений и таймзона.
        let profile = sqlx::query(
            "SELECT tg_user_id, notify_enabled, tz_offset_minutes FROM users WHERE id = $1",
        )
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|err| JobError::Transient(err.to_string()))?;
        let Some(profile) = profile else {
            return Ok(self.skip(task_id, SkipReason::Deleted));
        };
        let notify_enabled: bool = profile
            .try_get("notify_enabled")
            .map_err(|err| JobError::Permanent(err.to_string()))?;
        if !notify_enabled {
            return Ok(self.skip(task_id, SkipReason::NotificationsOff));
        }
        let tg_user_id: i64 = profile
            .try_get("tg_user_id")
            .map_err(|err| JobError::Permanent(err.to_string()))?;
        let tz_offset_minutes: i32 = profile
            .try_get("tz_offset_minutes")
            .map_err(|err| JobError::Permanent(err.to_string()))?;

        // (4) Разброс отправки: пачка одного срока не бьёт залпом.
        if !self.jitter.is_zero() {
            let delay = dispatch_jitter(&key, self.jitter.as_secs().max(1));
            if !delay.is_zero() {
                tracing::debug!(%task_id, delay_secs = delay.as_secs(), "напоминание: разброс отправки");
                tokio::time::sleep(delay).await;
            }
        }

        let Some(sender) = self.sender.as_ref() else {
            return Ok(self.skip(task_id, SkipReason::NotConfigured));
        };

        let text = reminder_text(
            &task.title,
            task.due_at,
            tz_offset_minutes,
            task.due_has_time,
        );
        let request = SendRequest::new(tg_user_id, tg_user_id, &key, &text);
        match sender.send(request).await {
            Ok(crate::bot::send::SendOutcome::Sent) => {
                tracing::info!(%task_id, "напоминание отправлено");
                Ok(DispatchOutcome::Sent)
            }
            Ok(crate::bot::send::SendOutcome::AlreadySent) => {
                tracing::info!(%task_id, "напоминание уже отправлялось");
                Ok(DispatchOutcome::AlreadySent)
            }
            // Остановка: строку не теряем — она вернётся в очередь и уйдёт после
            // перезапуска (попытка спишется, но `max_attempts` рассчитан на это).
            Ok(crate::bot::send::SendOutcome::Stopped) => Err(JobError::Transient(
                "остановка: отправка не взята".to_owned(),
            )),
            Err(err) => Err(JobError::Transient(err.to_string())),
        }
    }

    /// Записать причину пропуска и вернуть её наружу.
    fn skip(&self, task_id: Uuid, reason: SkipReason) -> DispatchOutcome {
        tracing::info!(%task_id, reason = reason.as_str(), "напоминание не отправлено");
        DispatchOutcome::Skipped(reason)
    }
}

impl JobHandler for ReminderDispatchHandler {
    fn handle<'a>(&'a self, payload: Value) -> JobFuture<'a> {
        Box::pin(async move { self.dispatch(payload).await.map(|_| ()) })
    }
}

/// Текст напоминания: заголовок задачи и, если срок известен, срок.
///
/// ПДн в лог не попадает — этот текст уходит только в чат адресата.
pub fn reminder_text(
    title: &str,
    due_at: Option<DateTime<Utc>>,
    tz_offset_minutes: i32,
    due_has_time: bool,
) -> String {
    match due_at {
        Some(due) => format!(
            "⏰ Напоминание: {title}\nСрок: {}",
            crate::timefmt::fmt_full(due, tz_offset_minutes, due_has_time)
        ),
        None => format!("⏰ Напоминание: {title}"),
    }
}

/// Взять обязательное поле-идентификатор из нагрузки.
fn field_uuid(payload: &Value, field: &str) -> Result<Uuid, JobError> {
    let raw = payload
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| JobError::Permanent(format!("в нагрузке нет поля {field}")))?;
    Uuid::parse_str(raw).map_err(|err| JobError::Permanent(format!("{field}: {err}")))
}

/// Сколько напоминаний ждёт отправки прямо сейчас.
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса.
pub async fn reminder_depth(pool: &PgPool) -> Result<i64, AppError> {
    let depth: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM jobs WHERE kind = $1 AND status IN ('pending', 'running')",
    )
    .bind(REMINDER_JOB_KIND)
    .fetch_one(pool)
    .await?;
    Ok(depth)
}

/// Что вышло из проверки глубины.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepthReport {
    /// Сколько строк ждало отправки.
    pub depth: i64,
    /// Алерт оператору отправлен (или уже был отправлен для этого уровня).
    pub alerted: bool,
}

/// Посмотреть глубину очереди и, если она выше порога, сказать оператору.
///
/// Метрика — строка лога (`depth`), как и всё в проекте: сборщика метрик
/// (Prometheus и подобных) в нём пока нет, а лог читается и алертится снаружи.
/// Алерт идёт тем же каналом, что серия неудач синхронизации (P5-T5c): очередь
/// отправки бота, с ключом дедупликации — поэтому «одинаковый» затор не
/// превращается в поток сообщений, а рост уровня заметен.
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса.
pub async fn check_depth(
    pool: &PgPool,
    notifier: Option<&dyn crate::calendar::sync::NotifyAlert>,
    operator_tg_id: Option<i64>,
    threshold: i64,
) -> Result<DepthReport, AppError> {
    let depth = reminder_depth(pool).await?;
    tracing::info!(depth, threshold, "reminders: глубина очереди напоминаний");

    let (Some(notifier), Some(tg_user_id)) = (notifier, operator_tg_id) else {
        return Ok(DepthReport {
            depth,
            alerted: false,
        });
    };
    if depth <= threshold {
        return Ok(DepthReport {
            depth,
            alerted: false,
        });
    }

    // Уровень округляем вниз до тысячи: алерт приходит на «перешагнули ещё
    // тысячу», а не на каждое изменение глубины.
    let level = depth / 1_000 * 1_000;
    let text =
        format!("⚠️ Очередь напоминаний: больше {level} строк ждут отправки (порог {threshold})");
    // Адресат задан tg-чатом; в ключе дедупликации он же и nil-UUID.
    match notifier.alert(tg_user_id, Uuid::nil(), text).await {
        Ok(()) => Ok(DepthReport {
            depth,
            alerted: true,
        }),
        // Отказ канала алертов не должен выглядеть как «алерт отправлен»: причина
        // уходит в лог, наружу — честное «не отправлено».
        Err(err) => {
            tracing::warn!(error = %err, "reminders: алерт оператору не отправлен");
            Ok(DepthReport {
                depth,
                alerted: false,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::reminder_text;
    use chrono::{TimeZone as _, Utc};

    #[test]
    fn reminder_text_shows_local_time_not_utc() {
        let due = Utc.with_ymd_and_hms(2026, 12, 12, 10, 0, 0).unwrap();
        assert_eq!(
            reminder_text("Позвонить в банк", Some(due), 180, true),
            "⏰ Напоминание: Позвонить в банк\nСрок: 12.12.2026 13:00"
        );
    }

    #[test]
    fn reminder_text_is_honest_utc_when_offset_zero() {
        let due = Utc.with_ymd_and_hms(2026, 12, 12, 10, 0, 0).unwrap();
        assert_eq!(
            reminder_text("Позвонить в банк", Some(due), 0, true),
            "⏰ Напоминание: Позвонить в банк\nСрок: 12.12.2026 10:00 UTC"
        );
    }

    #[test]
    fn reminder_text_without_time_has_no_bogus_midnight() {
        let due = Utc.with_ymd_and_hms(2026, 12, 12, 0, 0, 0).unwrap();
        assert_eq!(
            reminder_text("Позвонить в банк", Some(due), 180, false),
            "⏰ Напоминание: Позвонить в банк\nСрок: 12.12.2026"
        );
    }
}
