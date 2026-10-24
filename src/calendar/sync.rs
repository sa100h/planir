//! P5-T5 · синхронизация задач и календаря, фаза **pull** (job `calendar.sync`).
//!
//! # Что делает один прогон
//!
//! 1. Читает активное подключение (`calendar_connections`) и **расшифровывает**
//!    его `config`: провайдер получает уже открытые [`ConnectionParams`]
//!    (контракт P5-T2 — «расшифровку делает вызывающий»).
//! 2. [`CalendarProvider::connect`] — discovery/авторизация: отказ виден до
//!    того, как что-то записано. Затем [`CalendarProvider::list`] с
//!    `since = last_sync_at` (CalDAV дельту не умеет — P5-T3 — и отдаёт весь
//!    список; «что изменилось» решает сверка `ETag`).
//! 3. Каждое событие разбирается ([`parse_events`]) и делится на четыре части:
//!    * **чужое** — нет маркера [`TASK_MARKER`]: не трогаем и не записываем;
//!    * **наше, задача есть, `ETag` совпадает с сохранённым** — ничего не
//!      пишем (на этом стоит идемпотентность повторного прогона);
//!    * **наше, задача есть, `ETag` разошёлся** — перезапись события из задачи
//!      (**task-wins**: источник истины — задача, P5-T5), `If-Match` по
//!      сохранённому `ETag`;
//!    * **наше, задачи нет** — событие-сирота: удаляется из календаря вместе
//!      со строкой `calendar_events`. Так видно удаление задачи: строка
//!      `tasks` исчезает каскадом, а событие у провайдера остаётся.
//! 4. `last_sync_at = now()` — граница для следующего прогона.
//!
//! # Границы карты
//!
//! Отправка локальных изменений (задачи с `updated_at > last_sync_at`),
//! дебаунс и ежедневный realign — отдельные карты (P5-T5b/P5-T5c). «Своим»
//! событие считается только при `UID == uid_for_task(task_id)`: событие с
//! маркером, но чужим `UID`, — постороннее, его не перезаписываем и **не
//! удаляем** (удаление чужого события по одному маркеру было бы разрушительным).
//!
//! # Секреты
//!
//! Ни `config`, ни `ConnectionParams` не попадают в логи и тексты ошибок:
//! наружу выходит только причина ([`SyncError`]) и идентификаторы.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use sqlx::{PgPool, Row as _};
use uuid::Uuid;

use crate::calendar::ics::{TASK_MARKER, event_from_task, parse_events, uid_for_task};
use crate::calendar::provider::{CalendarProvider, ConnectionParams, ProviderError, RemoteEvent};
use crate::crypto::envelope::{CryptoError, Keyring};
use crate::error::AppError;
use crate::jobs::queue;
use crate::jobs::worker::{JobError, JobFuture, JobHandler};
use crate::tasks::repo as tasks_repo;

/// Тип задачи очереди: синхронизация календаря подключения.
///
/// То же значение пишет подтверждение голосовой задачи (`voice.confirm`),
/// поэтому константа здесь одна на оба места.
pub const SYNC_JOB_KIND: &str = "calendar.sync";

/// Окно дебаунса триггеров синхронизации, секунды (P5-T5c).
///
/// Декомпозиция P5-T5: «3 триггера за 5 минут → 1 job». Триггер — подтверждение
/// задачи (голос или Mini App); прогон синхронизации читает коллекцию целиком
/// (CalDAV дельты по времени не отдаёт), поэтому чаще, чем раз в окно, его
/// гонять нечего.
pub const SYNC_DEBOUNCE_WINDOW_SECS: i64 = 300;

/// После скольких неудачных попыток одного прогона уведомляем владельца (P5-T5c).
pub const ALERT_AFTER_ATTEMPTS: i32 = 3;

/// Период проверки «сутки без синхронизации», секунды (тик воркера, P5-T5c).
pub const REALIGN_TICK_SECS: u64 = 600;

/// Номер окна дебаунса для момента `now` (`now / окно`).
fn sync_window(now: DateTime<Utc>) -> i64 {
    now.timestamp().div_euclid(SYNC_DEBOUNCE_WINDOW_SECS)
}

/// Момент окончания окна дебаунса, в которое попадает `now`.
fn window_end(now: DateTime<Utc>) -> DateTime<Utc> {
    let end = (sync_window(now) + 1) * SYNC_DEBOUNCE_WINDOW_SECS;
    now + Duration::seconds(end - now.timestamp())
}

/// Что вышло из постановки синхронизации с дебаунсом (P5-T5c).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncEnqueue {
    /// Строка очереди создана (`jobs.id`).
    Queued(i64),
    /// Строка этого окна уже стоит: второй и третий триггер работу не удваивают.
    AlreadyQueued,
    /// Активного подключения нет — синхронизировать нечего.
    NoConnection,
}

impl SyncEnqueue {
    /// Есть ли активное подключение.
    ///
    /// Нужно вызывающему для текста подтверждения: «синхронизация поставлена» и
    /// «уже поставлена в этом окне» — для пользователя одно и то же, а
    /// [`SyncEnqueue::NoConnection`] — другое.
    pub fn has_connection(self) -> bool {
        !matches!(self, Self::NoConnection)
    }
}

/// Поставить синхронизацию с дебаунсом триггеров (P5-T5c).
///
/// Ключ идемпотентности считается от **подключения и окна**, а не от задачи:
/// три подтверждения за пять минут дают одну строку очереди вместо трёх.
/// Запуск планируется на конец окна — тогда прогон один на окно и видит все
/// локальные правки, накопленные за это время (`push` берёт всё с
/// `updated_at > last_sync_at`). Цена — задержка до конца окна; её закрывает
/// [`realign_connections`] как страховка на сутки.
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса.
pub async fn enqueue_sync(
    pool: &PgPool,
    user_id: Uuid,
    task_id: Option<Uuid>,
) -> Result<SyncEnqueue, AppError> {
    let connection_id: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM calendar_connections \
         WHERE user_id = $1 AND active ORDER BY created_at DESC LIMIT 1",
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?;

    let Some(connection_id) = connection_id else {
        return Ok(SyncEnqueue::NoConnection);
    };

    enqueue_sync_for(pool, user_id, connection_id, task_id).await
}

/// Поставить синхронизацию и не потерять отказ очереди молча.
///
/// Постановка — побочный эффект правки задачи, поэтому отказ очереди не должен
/// менять ответ клиенту. Но и бесследно исчезать он не должен: без строки в
/// логе отказ неотличим от «синхронизация поставлена». Образец того же
/// решения — логирование исхода подтверждения (`voice/confirm.rs`).
pub async fn enqueue_sync_logged(pool: &PgPool, user_id: Uuid, task_id: Option<Uuid>) {
    if let Err(err) = enqueue_sync(pool, user_id, task_id).await {
        tracing::warn!(
            task_id = ?task_id,
            error = %err,
            "calendar.sync: постановка синхронизации не удалась — правка не доедет до календаря"
        );
    }
}

/// Ключ идемпотентности окна: `calendar.sync:{подключение}:{номер окна}`.
///
/// Один и тот же ключ используют постановка задачи и ответ
/// `POST /calendars/{id}/sync`: клиент видит ровно то, что лежит в очереди.
pub fn sync_window_key(connection_id: Uuid, now: DateTime<Utc>) -> String {
    format!("{SYNC_JOB_KIND}:{connection_id}:{}", sync_window(now))
}

/// Поставить синхронизацию конкретного подключения.
///
/// Нужна там, где подключение уже выбрано и проверено (ручной запуск из Mini
/// App, `POST /calendars/{id}/sync`), — в отличие от [`enqueue_sync`], которая
/// сама ищет последнее активное подключение пользователя.
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса.
pub async fn enqueue_sync_for(
    pool: &PgPool,
    user_id: Uuid,
    connection_id: Uuid,
    task_id: Option<Uuid>,
) -> Result<SyncEnqueue, AppError> {
    let now = Utc::now();
    let mut payload = json!({
        "connection_id": connection_id.to_string(),
        "user_id": user_id.to_string(),
    });
    // `job_id` — ключ идемпотентности окна; `task_id` оставлен справкой (по нему
    // голосовое подтверждение видит, что синхронизация поставлена).
    if let Some(map) = payload.as_object_mut() {
        map.insert(
            "job_id".to_owned(),
            Value::String(sync_window_key(connection_id, now)),
        );
        if let Some(task_id) = task_id {
            map.insert("task_id".to_owned(), Value::String(task_id.to_string()));
        }
    }

    Ok(
        match queue::enqueue(pool, SYNC_JOB_KIND, &payload, window_end(now)).await? {
            Some(id) => SyncEnqueue::Queued(id),
            None => SyncEnqueue::AlreadyQueued,
        },
    )
}

/// Зашифровать параметры подключения в JSONB-конверт (P5-T6).
///
/// Формат — тот же, что читает [`params_from_config`]: закрытая часть лежит
/// целиком в `blob` (`{base_url, username, secret}`), а `key_id` пишется
/// открытым: это не секрет, по нему видно, каким ключом запись зашифрована
/// (нужно при ротации).
///
/// # Ошибки
/// [`SyncError::Crypto`] — ключ не принят шифром; [`SyncError::Config`] —
/// параметры не сериализованы.
pub fn secret_envelope(
    keyring: &Keyring,
    base_url: &str,
    username: Option<&str>,
    secret: Option<&str>,
) -> Result<Value, SyncError> {
    let mut plain = serde_json::Map::new();
    plain.insert(KEY_BASE_URL.to_owned(), Value::String(base_url.to_owned()));
    if let Some(username) = username {
        plain.insert(KEY_USERNAME.to_owned(), Value::String(username.to_owned()));
    }
    if let Some(secret) = secret {
        plain.insert(KEY_SECRET.to_owned(), Value::String(secret.to_owned()));
    }
    let bytes = serde_json::to_vec(&Value::Object(plain))
        .map_err(|err| SyncError::Config(format!("параметры не сериализованы: {err}")))?;
    let sealed = keyring.seal(&bytes)?;

    let mut envelope = serde_json::Map::new();
    envelope.insert(
        KEY_ENVELOPE_VERSION.to_owned(),
        Value::from(ENVELOPE_JSON_VERSION),
    );
    envelope.insert(
        KEY_KEY_ID.to_owned(),
        Value::String(keyring.primary_key_id().unwrap_or_default().to_owned()),
    );
    envelope.insert(KEY_BLOB.to_owned(), Value::String(BASE64.encode(sealed)));
    Ok(Value::Object(envelope))
}

/// Поставить синхронизацию подключениям, которые сутки не сверялись (P5-T5c).
///
/// Плановое выравнивание: подключение, по которому давно не было триггеров,
/// всё равно сверяется с календарём, поэтому правки и удаления на стороне
/// календаря не копятся. Ключ идемпотентности — подключение, сутки и слово
/// `realign`: повторный тик в те же сутки вторую строку не создаёт.
///
/// Возвращает число поставленных задач.
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса.
pub async fn realign_connections(pool: &PgPool) -> Result<usize, AppError> {
    let rows: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT id, user_id FROM calendar_connections \
         WHERE active AND (last_sync_at IS NULL OR last_sync_at < now() - interval '24 hours')",
    )
    .fetch_all(pool)
    .await?;

    let day = Utc::now().timestamp().div_euclid(86_400);
    let mut queued = 0;
    for (connection_id, user_id) in rows {
        let payload = json!({
            "job_id": format!("{SYNC_JOB_KIND}:{connection_id}:realign:{day}"),
            "connection_id": connection_id.to_string(),
            "user_id": user_id.to_string(),
        });
        if queue::enqueue(pool, SYNC_JOB_KIND, &payload, Utc::now())
            .await?
            .is_some()
        {
            queued += 1;
            tracing::info!(
                %connection_id,
                %user_id,
                "calendar.sync: подключение сутки не сверялось — выравнивание поставлено"
            );
        }
    }
    Ok(queued)
}

/// Ключ JSONB-конверта: версия формата.
const KEY_ENVELOPE_VERSION: &str = "v";
/// Ключ JSONB-конверта: имя ключа шифрования (для ротации).
const KEY_KEY_ID: &str = "key_id";
/// Ключ JSONB-конверта: base64 от [`Keyring::seal`].
const KEY_BLOB: &str = "blob";
/// Ключи открытого `config` (dev-стенд и испытания, без ключа шифрования).
const KEY_BASE_URL: &str = "base_url";
/// Логин открытого `config`.
const KEY_USERNAME: &str = "username";
/// Секрет открытого `config`.
const KEY_SECRET: &str = "secret";
/// Единственная поддерживаемая версия конверта в JSONB.
const ENVELOPE_JSON_VERSION: u8 = 1;
/// Провайдер, который реализован в v1 (Google перенесён в v1.1, решение D7).
const PROVIDER_CALDAV: &str = "caldav";

/// Итог одного прогона синхронизации.
///
/// Числа, а не «успех»: по ним видно, делал ли прогон что-то вообще, — это и
/// есть проверка идемпотентности (`unchanged` растёт, остальные стоят).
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
    /// Наши события, которые нельзя перестроить (у задачи нет срока).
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

/// Отказ синхронизации.
///
/// Секретов не несёт: варианты называют причину и идентификаторы.
#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    /// Подключения нет или оно выключено — синхронизировать нечего.
    #[error("подключение {0} не найдено или выключено")]
    NotActive(Uuid),
    /// Провайдер подключения в v1 не поддержан.
    #[error("провайдер «{0}» в v1 не поддержан")]
    UnsupportedProvider(String),
    /// `config` не разобран (нет ни открытых полей, ни конверта).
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
    /// Строка `tasks` не читается.
    #[error("задачи: {0}")]
    Tasks(#[from] crate::tasks::repo::TaskRepoError),
    /// ICS от провайдера не разобран.
    #[error("икалендарь: {0}")]
    Ics(#[from] crate::calendar::ics::IcsError),
}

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
    /// без срока выше уходит в удаление).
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

/// Синхронизировать одно подключение целиком.
///
/// # Ошибки
///
/// [`SyncError::NotActive`] — подключения нет/выключено; [`SyncError::Crypto`]
/// — конверт не расшифрован; [`SyncError::Provider`] — отказ календаря;
/// [`SyncError::Database`]/[`SyncError::Tasks`] — отказ базы;
/// [`SyncError::Ics`] — ICS провайдера не разобран.
///
/// Обёртка над [`sync_connection_inner`]: единая точка съёма счётчика неудачных
/// синхронизаций (P9-T2, `CalendarSyncFailures`). Считаем здесь, а не в теле, —
/// тогда в метрику попадают отказы всех видов, включая ранние (`NotActive`,
/// `UnsupportedProvider`), которые внутренняя функция возвращает до первой записи.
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
        // (строка `tasks` ушла каскадом, событие вернулось в листинге).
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
            // Событие удалили в календаре — возвращаем его, а не падаем.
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

/// Собрать параметры подключения из `config` (конверт или открытые поля).
///
/// Открытые поля (`base_url`) — путь dev-стенда и испытаний: там ключа
/// шифрования нет. Конверт (`{"v":1,"key_id":…,"blob":"…"}`) требует
/// [`Keyring`]; без него — явный отказ, а не «попробуем как открытый текст».
///
/// # Ошибки
///
/// [`SyncError::Config`] — в `config` нет ни `base_url`, ни конверта;
/// [`SyncError::Crypto`] — base64 не разобран, конверт не расшифрован,
/// содержимое конверта не JSON, или ключа нет.
pub fn params_from_config(
    config: &Value,
    folder: &str,
    keyring: Option<&Keyring>,
) -> Result<ConnectionParams, SyncError> {
    if let Some(blob) = config.get(KEY_BLOB).and_then(Value::as_str) {
        let version = config
            .get(KEY_ENVELOPE_VERSION)
            .and_then(Value::as_u64)
            .unwrap_or_default();
        if version != u64::from(ENVELOPE_JSON_VERSION) {
            return Err(SyncError::Config(format!(
                "версия конверта {version} не поддержана"
            )));
        }
        let Some(keyring) = keyring else {
            return Err(SyncError::Config(
                "секреты подключения зашифрованы, а ключа шифрования нет".to_owned(),
            ));
        };
        let sealed = BASE64
            .decode(blob)
            .map_err(|_| SyncError::Config("blob не base64".to_owned()))?;
        let opened = keyring.open(&sealed)?;
        // `key_id` конверта — не секрет: по нему видно, каким ключом запись
        // зашифрована (нужно при ротации, ошибки сюда не попадают).
        tracing::debug!(
            key_id = config
                .get(KEY_KEY_ID)
                .and_then(|id| id.as_str())
                .unwrap_or_default(),
            "calendar.sync: config расшифрован из конверта"
        );
        let plain: Value = serde_json::from_slice(&opened)
            .map_err(|_| SyncError::Config("содержимое конверта не JSON".to_owned()))?;
        return params_from_plain(&plain, folder);
    }

    params_from_plain(config, folder)
}

/// Собрать параметры из открытого JSON (`{"base_url","username","secret"}`).
fn params_from_plain(plain: &Value, folder: &str) -> Result<ConnectionParams, SyncError> {
    let base_url = plain
        .get(KEY_BASE_URL)
        .and_then(Value::as_str)
        .filter(|url| !url.trim().is_empty())
        .ok_or_else(|| SyncError::Config("нет base_url".to_owned()))?;
    let mut params = ConnectionParams::new(base_url, folder);
    params.username = plain
        .get(KEY_USERNAME)
        .and_then(Value::as_str)
        .map(str::to_owned);
    params.secret = plain
        .get(KEY_SECRET)
        .and_then(Value::as_str)
        .map(str::to_owned);
    Ok(params)
}

/// Обработчик очереди для `calendar.sync`.
///
/// Обработчик `calendar.sync` и канал уведомлений владельца.
///
/// Подключение берётся по `user_id` из payload-а (или по явному `connection_id`,
/// который ставят [`enqueue_sync`] и [`realign_connections`]): подтверждение
/// голосовой задачи ставит задачу с `task_id`, но синхронизируется подключение
/// целиком, а не одна задача, — иначе прогон на каждое событие был бы лишней
/// работой.
///
/// Канал уведомления владельца подключения (P5-T5c).
///
/// Отдельный трейт, а не `SendQueue` напрямую: обработчику нужен только факт
/// отправки, а испытания подставляют счётчик вместо телеграма.
pub trait NotifyAlert: Send + Sync {
    /// Отправить владельцу одну строку текста (без секретов).
    fn alert<'a>(&'a self, tg_user_id: i64, user_id: Uuid, text: String) -> AlertFuture<'a>;
}

/// Будущее отправки уведомления.
pub type AlertFuture<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;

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

    /// Предупредить владельца, если у строки очереди накопилось
    /// [`ALERT_AFTER_ATTEMPTS`] неудачных попыток.
    ///
    /// Считаются попытки **строки очереди** (`jobs.attempts`): воркер увеличивает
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
        .bind(SYNC_JOB_KIND)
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

/// Сколько задач пользователя изменилось после `since` (для карты push, P5-T5b).
///
/// Оставлено здесь, чтобы контракт «что считается локальным изменением» жил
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

/// Маркер для документации: имя свойства, по которому событие опознаётся как наше.
pub const MARKER: &str = TASK_MARKER;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Ключ 32 байта для испытаний (в репозитории секретов нет — фикстура).
    const TEST_KEY: [u8; 32] = [7u8; 32];

    /// Окно дебаунса: внутри окна номер один, на границе — следующий (P5-T5c).
    #[test]
    fn debounce_window_number_changes_only_at_the_boundary() {
        let start = DateTime::from_timestamp(1_700_000_000, 0).expect("момент");
        // 1_700_000_000 = 300 * 5 666 666 + 200, то есть 200-я секунда окна:
        // до его конца остаётся 100 секунд.
        let boundary = start + Duration::seconds(100);
        assert_eq!(window_end(start), boundary, "запуск — на конец окна");
        assert_eq!(
            window_end(start).timestamp() % SYNC_DEBOUNCE_WINDOW_SECS,
            0,
            "конец окна лежит на его границе"
        );
        assert_eq!(
            sync_window(start),
            sync_window(start + Duration::seconds(99)),
            "последняя секунда окна даёт тот же ключ"
        );
        assert_ne!(
            sync_window(start),
            sync_window(boundary),
            "с началом нового окна ключ меняется — триггер снова ставит задачу"
        );
        assert_eq!(
            window_end(boundary),
            boundary + Duration::seconds(SYNC_DEBOUNCE_WINDOW_SECS),
            "на границе окно уже следующее"
        );
    }

    fn keyring() -> Keyring {
        let key = crate::crypto::envelope::EnvelopeKey::new("test", &TEST_KEY).expect("ключ");
        Keyring::new(key)
    }

    #[test]
    fn plain_config_gives_params_and_folder_from_row() {
        let config = json!({"base_url": "https://caldav.example.com", "username": "me@example.com",
                            "secret": "app-pass"});
        let params = params_from_config(&config, "/tasks", None).expect("параметры");
        assert_eq!(params.base_url, "https://caldav.example.com");
        assert_eq!(params.folder, "/tasks");
        assert_eq!(params.username.as_deref(), Some("me@example.com"));
        assert_eq!(params.secret.as_deref(), Some("app-pass"));
    }

    #[test]
    fn envelope_config_is_opened_with_keyring() {
        let inner = json!({"base_url": "https://caldav.icloud.com", "secret": "app-pass"});
        let sealed = keyring()
            .seal(serde_json::to_vec(&inner).expect("json").as_slice())
            .expect("шифрование");
        let config = json!({"v": 1, "key_id": "test", "blob": BASE64.encode(&sealed)});

        let params = params_from_config(&config, "/tasks", Some(&keyring())).expect("параметры");
        assert_eq!(params.base_url, "https://caldav.icloud.com");
        assert_eq!(params.secret.as_deref(), Some("app-pass"));
    }

    #[test]
    fn envelope_without_keyring_is_an_explicit_refusal() {
        let config = json!({"v": 1, "key_id": "test", "blob": BASE64.encode("что-то".as_bytes())});
        let err = params_from_config(&config, "/tasks", None).expect_err("отказ");
        assert!(matches!(err, SyncError::Config(_)));
        assert!(
            !err.to_string().contains("что-то"),
            "текст ошибки не несёт содержимого конверта"
        );
    }

    #[test]
    fn config_without_base_url_and_blob_is_a_refusal() {
        let err = params_from_config(&json!({}), "/tasks", None).expect_err("отказ");
        assert!(matches!(err, SyncError::Config(_)));
    }

    #[test]
    fn unsupported_envelope_version_is_a_refusal() {
        let config = json!({"v": 99, "key_id": "test", "blob": "AAAA"});
        let err = params_from_config(&config, "/tasks", Some(&keyring())).expect_err("отказ");
        assert!(err.to_string().contains("99"), "в отказе названа версия");
    }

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
