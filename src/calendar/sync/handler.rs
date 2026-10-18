//! Обработчик очереди `calendar.sync` и канал уведомлений владельца.
//!
//! P5-T5c: обработчик `calendar.sync` и канал уведомлений владельца.
//!
//! Подключение берётся по `user_id` из payload-а (или по явному `connection_id`,
//! который ставят [`enqueue_sync`] и [`realign_connections`]): подтверждение
//! голосовой задачи ставит задачу с `task_id`, но синхронизируется подключение
//! целиком, а не одна задача, — иначе прогон на каждое событие был бы лишней
//! работой.
//!
//! Канал уведомления владельца подключения (P5-T5c).
//!
//! Отдельный трейт, а не `SendQueue` напрямую: обработчику нужен только факт
//! отправки, а испытания подставляют счётчик вместо телеграма.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{PgPool, Row as _};
use uuid::Uuid;

use crate::calendar::ics::IcsError;
use crate::calendar::provider::{CalendarProvider, ProviderError};
use crate::crypto::envelope::Keyring;
use crate::jobs::worker::{JobError, JobFuture, JobHandler};

use crate::calendar::sync::pull::{SyncError, SyncStats, changed_tasks, sync_connection};

/// После скольких неудачных попыток одного прогона уведомляем владельца (P5-T5c).
pub const ALERT_AFTER_ATTEMPTS: i32 = 3;

/// Будущее отправки уведомления.
pub type AlertFuture<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;

/// Отправить владельцу одну строку текста (без секретов).
pub trait NotifyAlert: Send + Sync {
    /// Отправить владельцу одну строку текста (без секретов).
    fn alert<'a>(&'a self, tg_user_id: i64, user_id: Uuid, text: String) -> AlertFuture<'a>;
}

/// Отказ синхронизации → отказ очереди: временный или постоянный.
///
/// Деление по смыслу: сеть и БД отказывают временно (повтор осмыслен), а
/// отвергнутые учётные данные, отсутствие ключа, битый ICS и неподдержанный
/// провайдер сами не пройдут — повтор только жёг бы попытки.
fn job_error(err: &SyncError) -> JobError {
    match err {
        SyncError::Database(_) | SyncError::Tasks(_) => JobError::transient(err.to_string()),
        SyncError::Provider(ProviderError::Transport(_) | ProviderError::Conflict { .. }) => {
            JobError::transient(err.to_string())
        }
        SyncError::NotActive(_)
        | SyncError::UnsupportedProvider(_)
        | SyncError::Config(_)
        | SyncError::Crypto(_)
        | SyncError::Provider(_)
        | SyncError::Ics(_) => JobError::permanent(err.to_string()),
    }
}

/// Обработчик `calendar.sync`.
pub struct CalendarSyncHandler {
    /// Пул PostgreSQL.
    pool: PgPool,
    /// Провайдер календаря (в v1 — [`crate::calendar::caldav::CalDavProvider`]).
    provider: Arc<dyn CalendarProvider>,
    /// Ключи конверта секретов; `None` — только открытые `config` (dev).
    keyring: Option<Keyring>,
    /// Куда сообщать о серии неудач; `None` — только лог.
    notifier: Option<Arc<dyn NotifyAlert>>,
}

impl CalendarSyncHandler {
    /// Обработчик с готовым провайдером и (необязательным) набором ключей.
    pub fn new(
        pool: PgPool,
        provider: Arc<dyn CalendarProvider>,
        keyring: Option<Keyring>,
    ) -> Self {
        Self {
            pool,
            provider,
            keyring,
            notifier: None,
        }
    }

    /// Добавить канал уведомлений о серии неудач (P5-T5c).
    pub fn with_notifier(mut self, notifier: Option<Arc<dyn NotifyAlert>>) -> Self {
        self.notifier = notifier;
        self
    }

    /// Прогон по конкретному подключению (испытания и ручной запуск).
    ///
    /// # Ошибки
    ///
    /// Как у [`sync_connection`].
    pub async fn sync(&self, connection_id: Uuid) -> Result<SyncStats, SyncError> {
        sync_connection(
            &self.pool,
            self.provider.as_ref(),
            self.keyring.as_ref(),
            connection_id,
        )
        .await
    }

    /// Предупреди владельца, если у строки очереди накопилось
    /// [`ALERT_AFTER_ATTEMPTS`] неудачных попыток.
    ///
    /// Считаются попытки **строки очереди** (`jobs.attempts`): ворер увеличивает
    /// счётчик при взятии задачи, поэтому третья неудача видна обработчику как
    /// `attempts = 3`. Условие строгое (`==`), а не «не меньше»: иначе повторный
    /// claim той же строки отправил бы второй алерт об одной и той же неудаче.
    /// Текст собирается из варианта [`SyncError`], который пароль не несёт.
    async fn alert_if_exhausted(&self, payload: &Value, user_id: Uuid, err: &SyncError) {
        let Some(notifier) = self.notifier.as_ref() else {
            return;
        };
        let Some(job_id) = payload.get("job_id").and_then(Value::as_str) else {
            return;
        };
        let attempts: Option<i32> = match sqlx::query_scalar(
            "SELECT attempts FROM jobs WHERE kind = $1 AND payload->>'job_id' = $2",
        )
        .bind(crate::calendar::sync::queue::SYNC_JOB_KIND)
        .bind(job_id)
        .fetch_optional(&self.pool)
        .await
        {
            Ok(attempts) => attempts,
            Err(err) => {
                tracing::warn!(error = %err, "calendar.sync: счётчик попыток не прочитан");
                return;
            }
        };
        if attempts != Some(ALERT_AFTER_ATTEMPTS) {
            return;
        }

        let tg_user_id: Option<i64> =
            match sqlx::query_scalar("SELECT tg_user_id FROM users WHERE id = $1")
                .bind(user_id)
                .fetch_optional(&self.pool)
                .await
            {
                Ok(value) => value,
                Err(err) => {
                    tracing::warn!(error = %err, "calendar.sync: получатель алерта не найден");
                    return;
                }
            };
        let Some(tg_user_id) = tg_user_id else {
            return;
        };

        let text = format!(
            "Не удаётся синхронизировать календарь: {ALERT_AFTER_ATTEMPTS} неудачные попытки подряд.\n\
             Причина: {err}\nПроверьте подключение календаря в настройках."
        );
        match notifier.alert(tg_user_id, user_id, text).await {
            Ok(()) => tracing::info!(
                %user_id,
                attempts = ALERT_AFTER_ATTEMPTS,
                "calendar.sync: владельцу отправлен алерт о серии неудач"
            ),
            Err(reason) => tracing::warn!(
                %user_id,
                reason = %reason,
                "calendar.sync: алерт не отправлен"
            ),
        }
    }
}

impl JobHandler for CalendarSyncHandler {
    fn handle<'a>(&'a self, payload: Value) -> JobFuture<'a> {
        Box::pin(async move {
            let Some(user_id) = payload
                .get("user_id")
                .and_then(Value::as_str)
                .and_then(|raw| Uuid::parse_str(raw).ok())
            else {
                return Err(JobError::permanent(
                    "calendar.sync: в payload нет корректного user_id",
                ));
            };

            // Подключение: явное из payload-а (ставит [`enqueue_sync`] и
            // [`realign_connections`]) или последнее активное у пользователя —
            // так работает подтверждение голосовой задачи.
            let explicit = payload
                .get("connection_id")
                .and_then(Value::as_str)
                .and_then(|raw| Uuid::parse_str(raw).ok());
            let connection_id: Option<Uuid> = sqlx::query_scalar(
                "SELECT id FROM calendar_connections \
                 WHERE user_id = $1 AND active \
                 AND ($2::uuid IS NULL OR id = $2) \
                 ORDER BY created_at DESC LIMIT 1",
            )
            .bind(user_id)
            .bind(explicit)
            .fetch_optional(&self.pool)
            .await
            .map_err(|err| JobError::transient(format!("calendar.sync: база: {err}")))?;

            let Some(connection_id) = connection_id else {
                // Подключение выключили между постановкой и запуском — работы нет.
                tracing::info!(
                    %user_id,
                    "calendar.sync: активного подключения нет — синхронизировать нечего"
                );
                return Ok(());
            };

            match self.sync(connection_id).await {
                Ok(stats) => {
                    tracing::info!(
                        %user_id,
                        %connection_id,
                        stats = %stats,
                        "calendar.sync: задача очереди выполнена"
                    );
                    Ok(())
                }
                // Подключение выключили/удалили во время прогона — не отказ.
                Err(SyncError::NotActive(_)) => {
                    tracing::info!(%user_id, %connection_id, "calendar.sync: подключение уже неактивно");
                    Ok(())
                }
                Err(err) => {
                    tracing::warn!(%user_id, %connection_id, error = %err, "calendar.sync: отказ");
                    // Алерт после серии неудач: только при исчерпании попыток.
                    self.alert_if_exhausted(&payload, user_id, &err).await;
                    Err(job_error(&err))
                }
            }
        })
    }
}
