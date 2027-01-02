//! Фаза pull одного прогона синхронизации: чтение календаря и запись в БД.
//!
//! P5-T5 · job `calendar.sync`. Один прогон: читает подключение, расшифровывает
//! `config`, [`CalendarProvider::connect`] + [`CalendarProvider::list`] с
//! `since = last_sync_at` (CalDAV дельту не умеет — P5-T3 — и отдаёт весь
//! список; «что изменилось» решает сверка `ETag`). Разбирает события
//! ([`parse_events`]) и делит на четыре части:
//!
//! * **чужое** — нет маркера [`TASK_MARKER`]: не трогаем и не записываем;
//! * **наше, задача есть, `ETag` совпадает с сохранённым** — ничего не пишем
//!   (на этом стоит идемпотентность повторного прогона);
//! * **наше, задача есть, `ETag` разошёлся** — перезапись из задачи
//!   (**task-wins**: источник истины — задача, P5-T5), `If-Match` по
//!   сохранённому `ETag`;
//! * **наше, задачи нет** — событие-сирота: удаляется из календаря вместе со
//!   строкой `calendar_events`. Так видно удаление задачи: строка `tasks`
//!   исчезает каскадом, а событие у провайдера остаётся.
//!
//! Граница локальных изменений берётся до pull — фаза push в этом же модуле.

use std::fmt;

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{PgPool, Row as _};
use uuid::Uuid;

use crate::calendar::ics::{TASK_MARKER, event_from_task, parse_events, uid_for_task};
use crate::calendar::provider::{CalendarProvider, ConnectionParams, ProviderError, RemoteEvent};
use crate::calendar::sync::config::params_from_config;
use crate::crypto::envelope::Keyring;
use crate::tasks::repo as tasks_repo;

pub use super::error::SyncError;

/// Строка `calendar_connections`, нужная синхронизации.
#[derive(Debug, Clone)]
struct ConnectionRow {
    /// Первичный ключ подключения.
    id: Uuid,
    /// Владелец подключения.
    user_id: Uuid,
    /// Провайдер (`caldav`/`google`).
    provider: String,
    /// Папка/аккаунт подключения.
    folder: String,
    /// Граница дельты: время предыдущего прогона.
    last_sync_at: Option<DateTime<Utc>>,
    /// JSONB: или конверт секретов, или открытые поля (dev).
    config: Value,
}

/// Провайдер, который реализован в v1 (Google перенесён в v1.1, решение D7).
const PROVIDER_CALDAV: &str = "caldav";

/// Маркер для документации: имя свойства, по которому событие опознаётся как наше.
pub const MARKER: &str = TASK_MARKER;

/// Связка, нужная каждой записи прогона: база, провайдер, параметры, подключение.
///
/// Собрана в структуру: у записи события четыре спутника, и функция с восемью
/// аргументами нечитаема (и отвергается `clippy`).
#[derive(Clone, Copy)]
struct SyncTarget<'a> {
    /// Пул базы.
    pool: &'a PgPool,
    /// Провайдер календаря.
    provider: &'a dyn CalendarProvider,
    /// Открытые параметры подключения.
    params: &'a ConnectionParams,
    /// Строка подключения.
    connection: &'a ConnectionRow,
}

/// Что случилось с одним событием прогона.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    /// Чужое событие — не трогали.
    Ignored,
    /// Наше, `ETag` совпал — писать нечего.
    Unchanged,
    /// Наше, строки не было — приняли.
    Adopted,
    /// Наше, `ETag` разошёлся — перезаписали из задачи.
    Overwritten,
    /// Наше, задачи нет — событие удалено.
    Deleted,
    /// Наше, но событие из задачи не построилось (в норме недостижимо: задача
    Skipped,
}

impl Outcome {
    /// Учесть исход в статистике прогона.
    fn merge(self, stats: &mut SyncStats) {
        match self {
            Self::Ignored => stats.ignored += 1,
            Self::Unchanged => stats.unchanged += 1,
            Self::Adopted => stats.adopted += 1,
            Self::Overwritten => stats.overwritten += 1,
            Self::Deleted => stats.deleted += 1,
            Self::Skipped => stats.skipped += 1,
        }
    }
}

/// Итог одного прогона синхронизации.
///
/// Числа, а не «успех»: по ним видно, делал ли прогон что-то вообще, — это и
/// есть проверка идемпотентности (`unchanged` растёт, стоят).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncStats {
    /// Сколько событий вернул провайдер.
    pub listed: usize,
    /// Наши события, у которых `ETag` совпал с сохранённым: писать нечего.
    pub unchanged: usize,
    /// Новые строки `calendar_events` (событие было, строки не было).
    pub adopted: usize,
    /// Строки обновлены: событие перезаписано из задачи (task-wins).
    pub overwritten: usize,
    /// События-сироты удалены: задачи больше нет.
    pub deleted: usize,
    /// Чужие события (нет маркера) — пропущены.
    pub ignored: usize,
    /// Наши события, нельзя перестроить (у задачи нет срока).
    pub skipped: usize,
    /// Локальные изменения, отправленные в календарь (фаза push).
    pub pushed: usize,
    /// Локальные изменения, пропущенные в push: событие уже записал pull.
    pub push_skipped: usize,
}

impl fmt::Display for SyncStats {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "событий {}, без изменений {}, принято {}, перезаписано {}, удалено {}, чужих {}, \
             пропущено {}, отправлено {}, push-пропусков {}",
            self.listed,
            self.unchanged,
            self.adopted,
            self.overwritten,
            self.deleted,
            self.ignored,
            self.skipped,
            self.pushed,
            self.push_skipped
        )
    }
}

/// Синхронизировать одно подключение целиком.
///
/// # Ошибки
///
/// [`SyncError::NotActive`] — подключения нет/выключено; [`SyncError::Crypto`]
/// — конверт не расшифрован; [`SyncError::Provider`] — отказ календаря;
/// [`SyncError::Database`]/[`SyncError::Tasks`] — отказ базы;
/// [`SyncError::Ics`] — ICS провайдера не разобран.
pub async fn sync_connection(
    pool: &PgPool,
    provider: &dyn CalendarProvider,
    keyring: Option<&Keyring>,
    connection_id: Uuid,
) -> Result<SyncStats, SyncError> {
    let outcome = sync_connection_inner(pool, provider, keyring, connection_id).await;
    if outcome.is_err() {
        crate::metrics::record_calendar_sync_failure(&connection_id.to_string());
    }
    outcome
}

/// Синхронизировать подключение по его режиму доступа (v0.8.0-3 · t_45356f10).
///
/// Развилка целиком здесь: [`ACCESS_READ`] — только чтение занятости через
/// `expand-report` (PUT/DELETE/MKCALENDAR не вызывается никогда),
/// [`ACCESS_READ_WRITE`] — expand-чтение занятости плюс обычная задача-
/// синхронизация с фильтром [`TASK_MARKER`], [`ACCESS_WRITE`] — прежнее
/// поведение ([`sync_connection`]).
///
/// Ошибки — как у [`sync_connection`], плюс [`SyncError::UnsupportedProvider`]
/// для неизвестного режима: режим пишетCHECK-констрейнт, но строка из чужой
/// БД — внешние данные, и молча толкованный режим синхронизировал бы не то.
pub async fn sync_connection_by_mode(
    pool: &PgPool,
    provider: &dyn CalendarProvider,
    keyring: Option<&Keyring>,
    connection_id: Uuid,
) -> Result<SyncStats, SyncError> {
    let mode: String =
        sqlx::query_scalar("SELECT access_mode FROM calendar_connections WHERE id = $1")
            .bind(connection_id)
            .fetch_optional(pool)
            .await?
            .ok_or(SyncError::NotActive(connection_id))?;
    match mode.as_str() {
        crate::calendar::store::ACCESS_READ => {
            sync_read_only(pool, provider, keyring, connection_id).await
        }
        crate::calendar::store::ACCESS_READ_WRITE => {
            sync_read_write(pool, provider, keyring, connection_id).await
        }
        crate::calendar::store::ACCESS_WRITE => {
            sync_connection(pool, provider, keyring, connection_id).await
        }
        other => Err(SyncError::UnsupportedProvider(other.to_owned())),
    }
}

/// Режим `read`: только expand-чтение занятости в окно `now−7д..now+60д`.
///
/// Сервер не получает ни одного mutating-вызова: только `connect` и
/// `sync_busy` (REPORT с `calendar-multiset`). Задачи в календарь не пишутся.
async fn sync_read_only(
    pool: &PgPool,
    provider: &dyn CalendarProvider,
    keyring: Option<&Keyring>,
    connection_id: Uuid,
) -> Result<SyncStats, SyncError> {
    let params = expand_params(pool, provider, keyring, connection_id).await?;
    let user_id: Uuid =
        sqlx::query_scalar("SELECT user_id FROM calendar_connections WHERE id = $1")
            .bind(connection_id)
            .fetch_one(pool)
            .await?;
    let now = Utc::now();
    let from = now - chrono::Duration::days(7);
    let to = now + chrono::Duration::days(60);
    let stats = sync_busy_slots(pool, provider, &params, connection_id, user_id, from, to).await?;
    sqlx::query("UPDATE calendar_connections SET last_sync_at = now() WHERE id = $1")
        .bind(connection_id)
        .execute(pool)
        .await?;
    tracing::info!(
        connection_id = %connection_id,
        stats = %stats,
        "calendar.sync(read): прогон занятости завершён"
    );
    Ok(stats)
}

/// Режим `read_write`: expand-занятость плюс обычная задача-синхронизация.
///
/// Занятость читается тем же expand-запросом, что и у `read`; затем обычный
/// [`sync_connection`], но фаза pull дополнительно пропускает чужие события —
/// у `read_write` календарь чужой, свои события опознаются по [`TASK_MARKER`].
async fn sync_read_write(
    pool: &PgPool,
    provider: &dyn CalendarProvider,
    keyring: Option<&Keyring>,
    connection_id: Uuid,
) -> Result<SyncStats, SyncError> {
    let params = expand_params(pool, provider, keyring, connection_id).await?;
    let user_id: Uuid =
        sqlx::query_scalar("SELECT user_id FROM calendar_connections WHERE id = $1")
            .bind(connection_id)
            .fetch_one(pool)
            .await?;
    let now = Utc::now();
    let from = now - chrono::Duration::days(7);
    let to = now + chrono::Duration::days(60);
    let busy = sync_busy_slots(pool, provider, &params, connection_id, user_id, from, to).await?;
    // Обычный прогон задач (push/pull с task-wins); занятость уже синхронизирована.
    let tasks = sync_connection(pool, provider, keyring, connection_id).await?;
    Ok(SyncStats {
        listed: busy.listed + tasks.listed,
        ..tasks
    })
}

/// Подключиться и расшифровать параметры для expand-режима (общий кусок).
async fn expand_params(
    pool: &PgPool,
    provider: &dyn CalendarProvider,
    keyring: Option<&Keyring>,
    connection_id: Uuid,
) -> Result<ConnectionParams, SyncError> {
    let row = sqlx::query(
        "SELECT provider, folder, config FROM calendar_connections WHERE id = $1 AND active",
    )
    .bind(connection_id)
    .fetch_optional(pool)
    .await?;
    let Some(row) = row else {
        return Err(SyncError::NotActive(connection_id));
    };
    let provider_name: String = row.try_get("provider")?;
    let folder: String = row.try_get("folder")?;
    let config: Value = row.try_get("config")?;
    if provider_name != PROVIDER_CALDAV {
        return Err(SyncError::UnsupportedProvider(provider_name));
    }
    let params = params_from_config(&config, &folder, keyring)?;
    provider.connect(&params).await?;
    Ok(params)
}

/// Прочитать занятость через expand-report и записать слоты в БД.
///
/// Слоты из expand-ответа (одно вхождение = одна строка) пишутся
/// upsert'ом с ключом `(connection_id, remote_uid, recurrence_id, starts_at)`:
/// RRULE с несколькими вхождениями даёт несколько строк без конфликта UNIQUE
/// (t_45356f10 · блокер 1). `recurrence_id` по умолчанию — `''`.
///
/// Провайдер, который не умеет expand (`ProviderError::Protocol`), трактуется
/// как «занятости нет»: read-режим не должен падать на серверах без expand.
///
/// Возвращает статистику: `listed` — сколько вхождений вернул провайдер,
/// `unchanged` — сколько слотов записано (первый или повторный upsert).
async fn sync_busy_slots(
    pool: &PgPool,
    provider: &dyn CalendarProvider,
    params: &ConnectionParams,
    connection_id: Uuid,
    user_id: Uuid,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Result<SyncStats, SyncError> {
    let slots = match provider.list_busy(params, from, to).await {
        Ok(slots) => slots,
        Err(crate::calendar::provider::ProviderError::Protocol(reason)) => {
            // Сервер без expand — занятость неизвестна, это не ошибка прогона.
            tracing::info!(
                %connection_id,
                error = %reason,
                "calendar: expand-report не поддерживается — слоты занятости не обновлены"
            );
            return Ok(SyncStats::default());
        }
        Err(other) => return Err(SyncError::Provider(other)),
    };
    let mut stats = SyncStats {
        listed: slots.len(),
        ..SyncStats::default()
    };
    for slot in &slots {
        // Событие с маркером — наша задача, не чужая занятость (read_write).
        // t_8a0b02a2 · блокер 2: пропускаем события с TASK_MARKER.
        if let Some(summary) = slot.summary.as_deref()
            && summary.contains(crate::calendar::ics::TASK_MARKER)
        {
            continue;
        }
        upsert_busy_slot(
            pool,
            connection_id,
            user_id,
            &slot.uid,
            slot.recurrence_id.as_deref().unwrap_or(""),
            slot.starts_at,
            slot.ends_at,
            slot.is_all_day,
            slot.summary.as_deref().unwrap_or(""),
        )
        .await?;
        stats.unchanged += 1;
    }
    Ok(stats)
}

/// Upsert одного слота занятости по ключу `(connection_id, remote_uid,
/// recurrence_id, starts_at)`. Bind-параметры: `summary` с SQL-символами
/// не ломает запрос (t_45356f10 · блокер 6).
#[allow(clippy::too_many_arguments)]
async fn upsert_busy_slot(
    pool: &PgPool,
    connection_id: Uuid,
    user_id: Uuid,
    remote_uid: &str,
    recurrence_id: &str,
    starts_at: DateTime<Utc>,
    ends_at: DateTime<Utc>,
    is_all_day: bool,
    summary: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO calendar_busy_slots \
         (connection_id, user_id, remote_uid, recurrence_id, starts_at, ends_at, is_all_day, summary) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) \
         ON CONFLICT (connection_id, remote_uid, recurrence_id, starts_at) DO UPDATE SET \
         ends_at = EXCLUDED.ends_at, is_all_day = EXCLUDED.is_all_day, \
         summary = EXCLUDED.summary, updated_at = now()",
    )
    .bind(connection_id)
    .bind(user_id)
    .bind(remote_uid)
    .bind(recurrence_id)
    .bind(starts_at)
    .bind(ends_at)
    .bind(is_all_day)
    .bind(if summary.is_empty() {
        None
    } else {
        Some(summary)
    })
    .execute(pool)
    .await
    .map(|_| ())
}

/// Тело синхронизации одного подключения (см. [`sync_connection`]).
async fn sync_connection_inner(
    pool: &PgPool,
    provider: &dyn CalendarProvider,
    keyring: Option<&Keyring>,
    connection_id: Uuid,
) -> Result<SyncStats, SyncError> {
    let row = sqlx::query(
        "SELECT id, user_id, provider, folder, last_sync_at, config \
         FROM calendar_connections WHERE id = $1 AND active",
    )
    .bind(connection_id)
    .fetch_optional(pool)
    .await?;

    let Some(row) = row else {
        return Err(SyncError::NotActive(connection_id));
    };
    let connection = ConnectionRow {
        id: row.try_get("id")?,
        user_id: row.try_get("user_id")?,
        provider: row.try_get("provider")?,
        folder: row.try_get("folder")?,
        last_sync_at: row.try_get("last_sync_at")?,
        config: row.try_get("config")?,
    };

    if connection.provider != PROVIDER_CALDAV {
        return Err(SyncError::UnsupportedProvider(connection.provider));
    }
    let params = params_from_config(&connection.config, &connection.folder, keyring)?;

    // Граница локальных изменений берётся **до** pull: `last_sync_at`
    // обновится в конце прогона, и push должен видеть ровно то, что изменилось
    // с прошлого прогона, а не «ничего» (`updated_at > now()`).
    let since = connection.last_sync_at;

    // Отказ авторизации/сети виден до первой записи — прогон падает целиком,
    // а не оставляет половину событий переписанными.
    provider.connect(&params).await?;
    let remote = provider.list(&params, connection.last_sync_at).await?;

    let target = SyncTarget {
        pool,
        provider,
        params: &params,
        connection: &connection,
    };

    let mut stats = SyncStats {
        listed: remote.len(),
        ..SyncStats::default()
    };
    // Задачи, события которых pull уже записал в этом прогоне: их содержимое
    // в календаре актуально, повторная отправка была бы лишней записью.
    let mut written: Vec<Uuid> = Vec::new();
    for event in &remote {
        let (outcome, recorded) = sync_event(&target, event).await?;
        if let Some(task_id) = recorded {
            written.push(task_id);
        }
        outcome.merge(&mut stats);
    }
    let listed: Vec<String> = remote.iter().map(|event| event.uid.clone()).collect();
    push_changes(&target, since, &written, &listed, &mut stats).await?;

    sqlx::query("UPDATE calendar_connections SET last_sync_at = now() WHERE id = $1")
        .bind(connection.id)
        .execute(pool)
        .await?;

    tracing::info!(
        connection_id = %connection.id,
        user_id = %connection.user_id,
        stats = %stats,
        "calendar.sync: прогон завершён"
    );
    Ok(stats)
}

/// Разобрать одно событие провайдера.
///
/// Возвращает исход и `Some(task_id)`, если событие в календаре оказалось
/// записано из задачи этим прогоном: такие задачи фаза push не отправляет
/// второй раз (`written` в [`sync_connection`]).
async fn sync_event(
    target: &SyncTarget<'_>,
    event: &RemoteEvent,
) -> Result<(Outcome, Option<Uuid>), SyncError> {
    let SyncTarget {
        pool,
        provider,
        params,
        connection,
    } = *target;
    let parsed = parse_events(&event.ics)?;
    // Событие в коллекции одно: сервер адресует файл целиком. Если `UID`
    // не совпал ни с одним `VEVENT`, берём единственный разобранный.
    let ours = parsed
        .iter()
        .find(|item| item.uid.as_deref() == Some(event.uid.as_str()))
        .or_else(|| parsed.first());
    let Some(parsed) = ours else {
        tracing::debug!(uid = %event.uid, "calendar.sync: пустой ICS — пропуск");
        return Ok((Outcome::Ignored, None));
    };
    // Маркера нет — событие чужое: не пишем и не удаляем.
    let Some(task_id) = parsed.task_id else {
        return Ok((Outcome::Ignored, None));
    };
    // Маркер есть, `UID` не наш: чужой копии мы не хозяева. Вторую копию той
    // же задачи не создаём — иначе в календаре пользователя будет два события
    // об одной задаче; поэтому задача попадает в push-пропуски.
    let expected_uid = uid_for_task(task_id);
    if event.uid != expected_uid {
        tracing::warn!(
            uid = %event.uid,
            %task_id,
            "calendar.sync: событие с маркером, но чужим UID — пропуск"
        );
        return Ok((Outcome::Ignored, Some(task_id)));
    }

    let stored: Option<String> = sqlx::query_scalar(
        "SELECT e_tag FROM calendar_events WHERE connection_id = $1 AND remote_uid = $2",
    )
    .bind(connection.id)
    .bind(&event.uid)
    .fetch_optional(pool)
    .await?;

    let task = tasks_repo::get(pool, connection.user_id, task_id).await?;

    match task {
        // Задача исчезла, событие осталось: убираем событие и строку привязки.
        None => {
            match provider
                .delete(params, &event.uid, event.etag.as_deref())
                .await
            {
                Ok(()) | Err(ProviderError::NotFound) => {}
                Err(err) => return Err(err.into()),
            }
            sqlx::query("DELETE FROM calendar_events WHERE connection_id = $1 AND remote_uid = $2")
                .bind(connection.id)
                .bind(&event.uid)
                .execute(pool)
                .await?;
            tracing::info!(
                uid = %event.uid,
                %task_id,
                "calendar.sync: задачи нет — событие удалено из календаря"
            );
            Ok((Outcome::Deleted, None))
        }
        Some(task) => {
            // Задача без срока — нашей копии в календаре быть не должно.
            // Удаляем её, как удалённую задачу: привязка и событие исчезают
            // вместе. Проверка до сравнения ETag — без срока события не должно
            // быть «как есть»: иначе в календаре висит мёртвое событие, которое
            // pull больше не переписывает.
            if task.due_at.is_none() {
                match provider
                    .delete(params, &event.uid, event.etag.as_deref())
                    .await
                {
                    Ok(()) | Err(ProviderError::NotFound) => {}
                    Err(err) => return Err(err.into()),
                }
                sqlx::query(
                    "DELETE FROM calendar_events WHERE connection_id = $1 AND remote_uid = $2",
                )
                .bind(connection.id)
                .bind(&event.uid)
                .execute(pool)
                .await?;
                tracing::info!(
                    uid = %event.uid,
                    %task_id,
                    "calendar.sync: у задачи нет срока — событие удалено из календаря"
                );
                return Ok((Outcome::Deleted, None));
            }

            if let (Some(stored), Some(remote)) = (stored.as_deref(), event.etag.as_deref())
                && stored == remote
            {
                return Ok((Outcome::Unchanged, None));
            }
            // task-wins: содержимое события собирается из задачи. Срок есть:
            // задача без срока выше ушла в удаление, поэтому `NoDueAt` здесь
            // недостижим. Остальные отказы построения — повод доложить и не
            // переписывать событие наугад; `expect` тут неуместен, данные
            // задачи пришли из БД, а инвариант держится порядком проверок выше.
            let ics = match event_from_task(&task) {
                Ok(ics) => ics,
                Err(err) => {
                    tracing::warn!(
                        uid = %event.uid,
                        %task_id,
                        error = %err,
                        "calendar.sync: событие из задачи не построить — пропуск"
                    );
                    return Ok((Outcome::Skipped, None));
                }
            };
            let rewrite = RemoteEvent {
                uid: event.uid.clone(),
                // `If-Match` — по версии, которую мы только что прочитали:
                // перезаписываем ровно её. Если между листингом и записью
                // событие изменил кто-то ещё, провайдер ответит `Conflict`.
                etag: event.etag.clone(),
                ics,
            };
            let etag = provider.put(params, &rewrite).await?;
            upsert_event(
                pool,
                connection.id,
                &event.uid,
                Some(&etag),
                task_id,
                parsed.starts_at,
                parsed.ends_at,
            )
            .await?;
            tracing::info!(
                uid = %event.uid,
                %task_id,
                "calendar.sync: событие перезаписано из задачи (task-wins)"
            );
            Ok((
                if stored.is_some() {
                    Outcome::Overwritten
                } else {
                    Outcome::Adopted
                },
                Some(task_id),
            ))
        }
    }
}

/// Отправить локальные изменения задач в календарь (фаза push).
///
/// Две работы, в этом порядке:
///
/// 1. **Восстановление пропавших событий.** Привязки, чьи `UID` не пришли в
///    листинге, — это события, удалённые в календаре (CalDAV отдаёт коллекцию
///    целиком, дельты по времени у него нет). Если задача жива, событие
///    создаётся заново; если задача удалена — строка привязки убирается.
/// 2. **Локальные изменения.** Задачи с `updated_at > since` (та же граница,
///    что у pull — [`changed_tasks`]). Задачи, событие которых pull уже записал
///    в этом прогоне (`written`), пропускаются: их содержимое в календаре
///    актуально, а второй `put` — лишняя запись. Исход «без изменений» из
///    пропуска **не** исключается: если задача изменилась локально, а событие
///    никто не трогал, `ETag` совпадает, pull ничего не пишет — и именно такую
///    задачу push обязан перезаписать.
///
/// `If-Match` берётся по `ETag` сохранённой привязки, а не по версии из
/// листинга: перезаписывается версия, которую мы сами писали последней.
///
/// # Ошибки
///
/// [`SyncError::Provider`] — отказ календаря, кроме разобранных случаев;
/// [`SyncError::Database`]/[`SyncError::Tasks`]/[`SyncError::Ics`] — отказ базы
/// или нечитаемая задача.
async fn push_changes(
    target: &SyncTarget<'_>,
    since: Option<DateTime<Utc>>,
    written: &[Uuid],
    listed: &[String],
    stats: &mut SyncStats,
) -> Result<(), SyncError> {
    let SyncTarget {
        pool, connection, ..
    } = *target;
    // Задачи, которые push уже записал в этом прогоне: второй записи не делаем.
    let mut recorded: Vec<Uuid> = Vec::new();

    // (1) Привязки, чьих событий в календаре больше нет.
    let bindings = sqlx::query(
        "SELECT remote_uid, task_id FROM calendar_events WHERE connection_id = $1 ORDER BY remote_uid",
    )
    .bind(connection.id)
    .fetch_all(pool)
    .await?;
    for row in bindings {
        let uid: String = row.try_get("remote_uid")?;
        let task_id: Uuid = row.try_get("task_id")?;
        if listed.iter().any(|item| item == &uid) {
            continue;
        }
        let Some(task) = tasks_repo::get(pool, connection.user_id, task_id).await? else {
            // Задачи нет и события нет — строка привязки больше не нужна.
            sqlx::query("DELETE FROM calendar_events WHERE connection_id = $1 AND remote_uid = $2")
                .bind(connection.id)
                .bind(&uid)
                .execute(pool)
                .await?;
            continue;
        };
        let ics = match event_from_task(&task) {
            Ok(ics) => ics,
            Err(err) => {
                tracing::warn!(
                    %task_id,
                    error = %err,
                    "calendar.sync: событие из задачи не построить — восстановление пропущено"
                );
                stats.skipped += 1;
                continue;
            }
        };
        write_event(target, &uid, task_id, &ics, None).await?;
        recorded.push(task_id);
        stats.pushed += 1;
        tracing::info!(
            %task_id,
            %uid,
            "calendar.sync: событие исчезло из календаря — создано заново"
        );
    }

    // (2) Изменённые задачи.
    let changed = changed_tasks(pool, connection.user_id, since).await?;
    for task_id in changed {
        // Событие этой задачи уже записано фазой pull — второй раз не пишем.
        if written.contains(&task_id) {
            stats.push_skipped += 1;
            continue;
        }
        if recorded.contains(&task_id) {
            continue;
        }
        // Удалённую задачу здесь не обрабатываем: её событие убирает pull
        // (строка `tasks` ушла каском, событие вернулось в листинге).
        let Some(task) = tasks_repo::get(pool, connection.user_id, task_id).await? else {
            continue;
        };
        let ics = match event_from_task(&task) {
            Ok(ics) => ics,
            Err(err) => {
                tracing::warn!(
                    %task_id,
                    error = %err,
                    "calendar.sync: событие из задачи не построить — push пропущен"
                );
                stats.skipped += 1;
                continue;
            }
        };
        let uid = uid_for_task(task_id);
        let stored: Option<String> = sqlx::query_scalar(
            "SELECT e_tag FROM calendar_events WHERE connection_id = $1 AND remote_uid = $2",
        )
        .bind(connection.id)
        .bind(&uid)
        .fetch_optional(pool)
        .await?;

        write_event(target, &uid, task_id, &ics, stored.as_deref()).await?;
        stats.pushed += 1;
        tracing::info!(
            %task_id,
            %uid,
            "calendar.sync: локальное изменение отправлено в календарь"
        );
    }
    Ok(())
}

/// Записать событие задачи в календарь и связать его с задачей.
///
/// `if_match` — версия, которую перезаписываем (`None` — создание). Если
/// провайдер отвечает «события нет», оно создаётся заново: расхождение
/// «строка привязки есть, события нет» разрешается в пользу задачи.
async fn write_event(
    target: &SyncTarget<'_>,
    uid: &str,
    task_id: Uuid,
    ics: &str,
    if_match: Option<&str>,
) -> Result<(), SyncError> {
    let SyncTarget {
        pool,
        provider,
        params,
        connection,
    } = *target;
    let rewrite = RemoteEvent {
        uid: uid.to_owned(),
        etag: if_match.map(|etag| etag.to_owned()),
        ics: ics.to_owned(),
    };
    let etag = match if_match {
        Some(_) => match provider.put(params, &rewrite).await {
            Ok(etag) => etag,
            // Событие удаляли в календаре — возвращаем его, а не падаем.
            Err(ProviderError::NotFound) => {
                let create = RemoteEvent {
                    uid: uid.to_owned(),
                    etag: None,
                    ics: ics.to_owned(),
                };
                provider.put(params, &create).await?
            }
            Err(err) => return Err(err.into()),
        },
        None => provider.put(params, &rewrite).await?,
    };

    let parsed = parse_events(ics)?;
    let (starts_at, ends_at) = parsed
        .first()
        .map(|item| (item.starts_at, item.ends_at))
        .unwrap_or((None, None));
    upsert_event(
        pool,
        connection.id,
        uid,
        Some(&etag),
        task_id,
        starts_at,
        ends_at,
    )
    .await?;
    Ok(())
}

/// Записать связь «событие ↔ задача» (по ключу `(connection_id, remote_uid)`).
async fn upsert_event(
    pool: &PgPool,
    connection_id: Uuid,
    remote_uid: &str,
    etag: Option<&str>,
    task_id: Uuid,
    starts_at: Option<DateTime<Utc>>,
    ends_at: Option<DateTime<Utc>>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO calendar_events \
         (connection_id, remote_uid, e_tag, task_id, ical_utcstart, ical_utcend) \
         VALUES ($1, $2, $3, $4, $5, $6) \
         ON CONFLICT (connection_id, remote_uid) DO UPDATE SET \
         e_tag = EXCLUDED.e_tag, task_id = EXCLUDED.task_id, \
         ical_utcstart = EXCLUDED.ical_utcstart, ical_utcend = EXCLUDED.ical_utcend",
    )
    .bind(connection_id)
    .bind(remote_uid)
    .bind(etag)
    .bind(task_id)
    .bind(starts_at)
    .bind(ends_at)
    .execute(pool)
    .await
    .map(|_| ())
}

/// Сколько задач пользователя изменилось после `since` (для карты push, P5-T5b).
///
/// Оставлено здесь, чтобы контракт «what считается локальным изменением» жил
/// рядом с синхронизацией: `updated_at > last_sync_at`.
///
/// # Ошибки
///
/// `sqlx::Error` — сбой запроса.
pub async fn changed_tasks(
    pool: &PgPool,
    user_id: Uuid,
    since: Option<DateTime<Utc>>,
) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT id FROM tasks WHERE user_id = $1 \
         AND ($2::timestamptz IS NULL OR updated_at > $2) ORDER BY updated_at",
    )
    .bind(user_id)
    .bind(since)
    .fetch_all(pool)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_are_printed_as_numbers() {
        let stats = SyncStats {
            listed: 5,
            unchanged: 3,
            overwritten: 1,
            ignored: 1,
            ..SyncStats::default()
        };
        let text = stats.to_string();
        assert!(
            text.contains('5') && text.contains('3'),
            "числа на месте: {text}"
        );
    }
}
