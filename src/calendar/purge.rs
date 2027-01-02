//! P5-T6: задача `calendar.purge` — чистка календаря при отключении.
//!
//! Зачем отдельная задача, а не удаление в HTTP-обработчике: чистка «наших»
//! событий у провайдера — это сетевой круг (connect + list + delete по каждому
//! `UID`). В обработчике `DELETE /calendars/{id}` он блокировал бы ответ на
//! секунды и падал бы при недоступности CalDAV, оставляя пользователя без
//! ответа. Задача очереди получает повторы и backoff бесплатно.
//!
//! Порядок действий (важен именно такой):
//! 1. HTTP-слой помечает подключение `active = false` — синхронизация по нему
//!    больше не идёт, а `config` остаётся на месте;
//! 2. задача читает `config`, подключается к провайдеру и удаляет события с
//!    маркером [`TASK_MARKER`], чужие не трогает;
//! 3. строки `calendar_events` и сама строка подключения убираются **после**
//!    успешной чистки: удалить строку раньше — значит потерять `config` (и
//!    указатели на события в чужом календаре) до того, как они убраны.
//!
//! Если чистка не удалась после всех попыток, подключение остаётся выключенным
//! и видно в `GET /calendars` как `active = false`, а причина — в логе.

use std::sync::Arc;

use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

use crate::calendar::ics::parse_events;
use crate::calendar::provider::{CalendarProvider, ProviderError};
use crate::calendar::store;
use crate::calendar::sync::{SyncError, params_from_config};
use crate::crypto::envelope::{CryptoError, Keyring};
use crate::error::AppError;
use crate::jobs::queue;
use crate::jobs::worker::{JobError, JobFuture, JobHandler};

/// Вид задачи очереди: чистка календаря при отключении.
pub const PURGE_JOB_KIND: &str = "calendar.purge";

/// Вид задачи очереди: очистка серверных событий при понижении до read (t_8a0b02a2 · блокер 3).
pub const CLEANUP_REMOTE_JOB_KIND: &str = "calendar.cleanup_remote";

/// Строка `payload`-а с подключением.
const KEY_CONNECTION_ID: &str = "connection_id";
/// Строка `payload`-а с владельцем подключения.
const KEY_USER_ID: &str = "user_id";
/// Строка `payload`-а с ключом идемпотентности.
const KEY_JOB_ID: &str = "job_id";

/// Ключ идемпотентности чистки: подключение, и только оно.
///
/// Повторный `DELETE /calendars/{id}` (например, после сбоя сети у клиента) не
/// ставит вторую задачу: строка с тем же `(kind, job_id)` уже есть.
pub fn purge_job_key(connection_id: Uuid) -> String {
    format!("{PURGE_JOB_KIND}:{connection_id}")
}

/// Итог чистки.
///
/// Числа, а не «успех»: по ним видно, что именно осталось в календаре.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PurgeStats {
    /// Сколько событий вернул провайдер.
    pub listed: usize,
    /// Сколько наших событий удалено (включая уже исчезнувшие: `NotFound`).
    pub deleted: usize,
    /// Чужие события (без маркера) — не тронуты.
    pub foreign: usize,
    /// События, чей ICS не разобран: удалять «на глаз» нельзя, пропущены.
    pub unparsable: usize,
    /// Сколько локальных привязок удалено (t_45356f10 · блокер 2: read-чистка).
    pub local_bindings: u64,
    /// Удалено ли подключение (t_45356f10 · блокер 2: read-чистка).
    pub connection_removed: bool,
}

/// Отказ чистки.
///
/// Секретов не несёт: варианты называют причину и идентификаторы.
#[derive(Debug, thiserror::Error)]
pub enum PurgeError {
    /// Подключения нет: чистка уже прошла раньше.
    #[error("подключение {0} не найдено")]
    Gone(Uuid),
    /// Провайдер подключения в v1 не поддержан — чистить нечем.
    #[error("провайдер «{0}» в v1 не поддержан")]
    Unsupported(String),
    /// `config` не разобран.
    #[error("config подключения не разобран: {0}")]
    Config(String),
    /// Конверт не расшифрован (нет ключа, подмена байтов, чужой `key_id`).
    #[error("секреты подключения не расшифрованы: {0}")]
    Crypto(#[from] CryptoError),
    /// Отказ провайдера.
    #[error("календарь: {0}")]
    Provider(#[from] ProviderError),
    /// Отказ базы.
    #[error("база: {0}")]
    Database(#[from] sqlx::Error),
}

/// Отказ чистки как отказ задачи очереди.
///
/// Отсутствующее подключение — не отказ: строку уже убрали (например, каскадом
/// при удалении пользователя), чистить нечего. Отказ базы и провайдера —
/// временные (повтор осмыслен), остальное — постоянное.
fn job_error(err: &PurgeError) -> JobError {
    let text = format!("calendar.purge: {err}");
    match err {
        PurgeError::Gone(_) => JobError::permanent(text),
        PurgeError::Unsupported(_) | PurgeError::Config(_) | PurgeError::Crypto(_) => {
            JobError::permanent(text)
        }
        PurgeError::Provider(_) | PurgeError::Database(_) => JobError::transient(text),
    }
}

/// Поставить чистку подключения.
///
/// Возвращает ключ идемпотентности и признак «строка создана сейчас».
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса.
pub async fn enqueue_purge(
    pool: &PgPool,
    user_id: Uuid,
    connection_id: Uuid,
) -> Result<(String, bool), AppError> {
    let job_id = purge_job_key(connection_id);
    let payload = serde_json::json!({
        KEY_JOB_ID: job_id,
        KEY_CONNECTION_ID: connection_id.to_string(),
        KEY_USER_ID: user_id.to_string(),
    });
    let queued = queue::enqueue(pool, PURGE_JOB_KIND, &payload, chrono::Utc::now())
        .await?
        .is_some();
    Ok((job_id, queued))
}

/// Ключ идемпотентности очистки серверных событий.
pub fn cleanup_remote_job_key(connection_id: Uuid) -> String {
    format!("{CLEANUP_REMOTE_JOB_KIND}:{connection_id}")
}

/// Поставить очистку серверных событий при понижении до read (t_8a0b02a2 · блокер 3).
///
/// Возвращает ключ идемпотентности и признак «строка создана сейчас».
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса.
pub async fn enqueue_cleanup_remote(
    pool: &PgPool,
    user_id: Uuid,
    connection_id: Uuid,
) -> Result<(String, bool), AppError> {
    let job_id = cleanup_remote_job_key(connection_id);
    let payload = serde_json::json!({
        KEY_JOB_ID: job_id,
        KEY_CONNECTION_ID: connection_id.to_string(),
        KEY_USER_ID: user_id.to_string(),
    });
    let queued = queue::enqueue(pool, CLEANUP_REMOTE_JOB_KIND, &payload, chrono::Utc::now())
        .await?
        .is_some();
    Ok((job_id, queued))
}

/// Удалить из календаря «наши» события, не трогая строку подключения.
///
/// Используется при понижении режима до `read` с `cleanupRemote=true`
/// (t_8a0b02a2 · блокер 3): серверные события удаляются, но подключение
/// остаётся (пользователь может переключить режим обратно).
///
/// # Ошибки
///
/// [`PurgeError::Gone`] — подключения нет;
/// [`PurgeError::Config`]/[`PurgeError::Crypto`] — `config` не разобран;
/// [`PurgeError::Provider`] — отказ календаря;
/// [`PurgeError::Database`] — база.
pub async fn cleanup_remote_events(
    pool: &PgPool,
    provider: &dyn CalendarProvider,
    keyring: Option<&Keyring>,
    connection_id: Uuid,
) -> Result<PurgeStats, PurgeError> {
    let Some(row) = store::load_with_config(pool, connection_id).await? else {
        return Err(PurgeError::Gone(connection_id));
    };
    if row.connection.provider != store::PROVIDER_CALDAV {
        return Err(PurgeError::Unsupported(row.connection.provider));
    }

    let params = params_from_config(&row.config, &row.connection.folder, keyring).map_err(
        |err| match err {
            SyncError::Crypto(err) => PurgeError::Crypto(err),
            SyncError::Config(reason) => PurgeError::Config(reason),
            other => PurgeError::Config(other.to_string()),
        },
    )?;

    let events = provider.list(&params, None).await?;
    let mut stats = PurgeStats {
        listed: events.len(),
        ..PurgeStats::default()
    };
    for event in &events {
        // Удаляем только своё: у чужого события маркера нет, и оно не наше.
        let ours = match parse_events(&event.ics) {
            Ok(parsed) => parsed.iter().any(|item| item.task_id.is_some()),
            Err(err) => {
                tracing::warn!(
                    %connection_id,
                    uid = %event.uid,
                    error = %err,
                    "calendar.cleanup: событие не разобрано — оставлено как чужое"
                );
                stats.unparsable += 1;
                continue;
            }
        };
        if !ours {
            stats.foreign += 1;
            continue;
        }
        match provider
            .delete(&params, &event.uid, event.etag.as_deref())
            .await
        {
            Ok(()) => stats.deleted += 1,
            // Событие уже исчезло (удалено руками в календаре) — цель достигнута.
            Err(ProviderError::NotFound) => stats.deleted += 1,
            Err(err) => return Err(err.into()),
        }
    }

    // Локальные привязки и busy-слоты убираем: события удалены с сервера.
    let dropped = store::drop_events(pool, connection_id).await?;
    crate::calendar::busy::clear_busy_slots(pool, connection_id).await?;
    tracing::info!(
        %connection_id,
        listed = stats.listed,
        deleted = stats.deleted,
        foreign = stats.foreign,
        unparsable = stats.unparsable,
        bindings = dropped,
        "calendar.cleanup: серверные события удалены, строки привязок убраны"
    );
    Ok(stats)
}

/// Удалить из календаря «наши» события, затем строки привязок и подключение.
///
/// Режимы доступа (t_45356f10 · блокер 2):
/// * `read`/`read_write` — сервер НЕ трогается: только локальные строки
///   (busy_slots, bindings, connection). Провайдер (`list`/`delete`) не
///   вызывается никогда: `read`-подключение не имеет права писать на сервере,
///   а `read_write` чужие события не наши.
/// * `write` — прежнее поведение: `list` + удаление только своих событий.
///
/// # Ошибки
///
/// [`PurgeError::Unsupported`] — провайдер v1 не знает (строку не трогаем,
/// `config` остаётся единственным указателем на события в календаре);
/// [`PurgeError::Config`]/[`PurgeError::Crypto`] — `config` не разобран;
/// [`PurgeError::Provider`] — отказ календаря; [`PurgeError::Database`] — база.
pub async fn purge_connection(
    pool: &PgPool,
    provider: &dyn CalendarProvider,
    keyring: Option<&Keyring>,
    connection_id: Uuid,
) -> Result<PurgeStats, PurgeError> {
    let Some(row) = store::load_with_config(pool, connection_id).await? else {
        return Err(PurgeError::Gone(connection_id));
    };
    if row.connection.provider != store::PROVIDER_CALDAV {
        return Err(PurgeError::Unsupported(row.connection.provider));
    }

    // read/read_write: серверные события не трогаем — только локальные строки.
    if matches!(
        row.connection.access_mode.as_str(),
        store::ACCESS_READ | store::ACCESS_READ_WRITE
    ) {
        crate::calendar::busy::clear_busy_slots(pool, connection_id).await?;
        let dropped = store::drop_events(pool, connection_id).await?;
        let removed = store::remove(pool, connection_id).await?;
        tracing::info!(
            %connection_id,
            bindings = dropped,
            connection_removed = removed,
            "calendar.purge(read): локальные строки убраны, сервер не тронут"
        );
        return Ok(PurgeStats {
            listed: 0,
            deleted: 0,
            foreign: 0,
            unparsable: 0,
            local_bindings: dropped,
            connection_removed: removed,
        });
    }

    let params = params_from_config(&row.config, &row.connection.folder, keyring).map_err(
        |err| match err {
            SyncError::Crypto(err) => PurgeError::Crypto(err),
            SyncError::Config(reason) => PurgeError::Config(reason),
            other => PurgeError::Config(other.to_string()),
        },
    )?;

    let events = provider.list(&params, None).await?;
    let mut stats = PurgeStats {
        listed: events.len(),
        ..PurgeStats::default()
    };
    for event in &events {
        // Удаляем только своё: у чужого события маркера нет, и оно не наше,
        // даже если лежит в той же коллекции (`X-PERSONAL-PLANNER-TASK-ID`).
        let ours = match parse_events(&event.ics) {
            Ok(parsed) => parsed.iter().any(|item| item.task_id.is_some()),
            Err(err) => {
                tracing::warn!(
                    %connection_id,
                    uid = %event.uid,
                    error = %err,
                    "calendar.purge: событие не разобрано — оставлено как чужое"
                );
                stats.unparsable += 1;
                continue;
            }
        };
        if !ours {
            stats.foreign += 1;
            continue;
        }
        match provider
            .delete(&params, &event.uid, event.etag.as_deref())
            .await
        {
            Ok(()) => stats.deleted += 1,
            // Событие уже исчезло (удалено руками в календаре) — цель достигнута.
            Err(ProviderError::NotFound) => stats.deleted += 1,
            Err(err) => return Err(err.into()),
        }
    }

    let dropped = store::drop_events(pool, connection_id).await?;
    let removed = store::remove(pool, connection_id).await?;
    tracing::info!(
        %connection_id,
        listed = stats.listed,
        deleted = stats.deleted,
        foreign = stats.foreign,
        unparsable = stats.unparsable,
        bindings = dropped,
        connection_removed = removed,
        "calendar.purge: календарь очищен, строки убраны"
    );
    Ok(stats)
}

/// Обработчик очереди `calendar.purge`.
pub struct CalendarPurgeHandler {
    /// Пул PostgreSQL.
    pool: PgPool,
    /// Провайдер календаря (в v1 — [`crate::calendar::caldav::CalDavProvider`]).
    provider: Arc<dyn CalendarProvider>,
    /// Ключи конверта секретов; `None` — только открытые `config` (dev).
    keyring: Option<Keyring>,
}

impl CalendarPurgeHandler {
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
        }
    }

    /// Чистка по конкретному подключению (испытания и ручной запуск).
    ///
    /// # Ошибки
    ///
    /// Как у [`purge_connection`].
    pub async fn purge(&self, connection_id: Uuid) -> Result<PurgeStats, PurgeError> {
        purge_connection(
            &self.pool,
            self.provider.as_ref(),
            self.keyring.as_ref(),
            connection_id,
        )
        .await
    }
}

impl JobHandler for CalendarPurgeHandler {
    fn handle<'a>(&'a self, payload: Value) -> JobFuture<'a> {
        Box::pin(async move {
            let Some(connection_id) = payload
                .get(KEY_CONNECTION_ID)
                .and_then(Value::as_str)
                .and_then(|raw| Uuid::parse_str(raw).ok())
            else {
                return Err(JobError::permanent(
                    "calendar.purge: в payload-е нет connection_id".to_owned(),
                ));
            };

            match self.purge(connection_id).await {
                Ok(stats) => {
                    tracing::info!(%connection_id, deleted = stats.deleted, "calendar.purge: сделано");
                    Ok(())
                }
                // Подключения нет — чистка уже прошла: задача выполнена.
                Err(PurgeError::Gone(_)) => {
                    tracing::info!(%connection_id, "calendar.purge: подключения нет — чистить нечего");
                    Ok(())
                }
                Err(err) => {
                    tracing::warn!(%connection_id, error = %err, "calendar.purge: отказ");
                    Err(job_error(&err))
                }
            }
        })
    }
}

/// Обработчик очереди `calendar.cleanup_remote` (t_8a0b02a2 · блокер 3).
///
/// Выполняет очистку серверных событий при понижении режима до `read` с
/// `cleanupRemote=true`. Строка подключения остаётся (пользователь может
/// переключить режим обратно), удаляются только события с сервера.
pub struct CalendarCleanupRemoteHandler {
    /// Пул PostgreSQL.
    pool: PgPool,
    /// Провайдер календаря.
    provider: Arc<dyn CalendarProvider>,
    /// Ключи конверта секретов.
    keyring: Option<Keyring>,
}

impl CalendarCleanupRemoteHandler {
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
        }
    }

    /// Очистка по конкретному подключению (испытания и ручной запуск).
    ///
    /// # Ошибки
    ///
    /// Как у [`cleanup_remote_events`].
    pub async fn cleanup(&self, connection_id: Uuid) -> Result<PurgeStats, PurgeError> {
        cleanup_remote_events(
            &self.pool,
            self.provider.as_ref(),
            self.keyring.as_ref(),
            connection_id,
        )
        .await
    }
}

impl JobHandler for CalendarCleanupRemoteHandler {
    fn handle<'a>(&'a self, payload: Value) -> JobFuture<'a> {
        Box::pin(async move {
            let Some(connection_id) = payload
                .get(KEY_CONNECTION_ID)
                .and_then(Value::as_str)
                .and_then(|raw| Uuid::parse_str(raw).ok())
            else {
                return Err(JobError::permanent(
                    "calendar.cleanup_remote: в payload-е нет connection_id".to_owned(),
                ));
            };

            match self.cleanup(connection_id).await {
                Ok(stats) => {
                    tracing::info!(%connection_id, deleted = stats.deleted, "calendar.cleanup_remote: сделано");
                    Ok(())
                }
                Err(PurgeError::Gone(_)) => {
                    tracing::info!(%connection_id, "calendar.cleanup_remote: подключения нет — чистить нечего");
                    Ok(())
                }
                Err(err) => {
                    tracing::warn!(%connection_id, error = %err, "calendar.cleanup_remote: отказ");
                    Err(job_error(&err))
                }
            }
        })
    }
}
