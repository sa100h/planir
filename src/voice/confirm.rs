//! P4-T5 · сквозной путь «голос → подтверждённая задача».
//!
//! Слои модуля:
//! * **pending** — `pending_confirms` с TTL [`PENDING_TTL_MINUTES`]:
//!   [`save_pending`], [`load_pending`], [`delete_pending`], [`purge_expired`];
//! * **пайплайн** — [`VoiceProcessHandler`]: аудио из хранилища → STT (P4-T3) →
//!   извлечение полей (P4-T4) → строка pending → превью с кнопками;
//! * **подтверждение** — [`confirm_pending`] / [`cancel_pending`] /
//!   [`apply_edit`]: их зовут и кнопки бота (P4-T5, шаг 3), и эндпоинты Mini App
//!   (шаг 4), поэтому правила живут в одном месте.
//!
//! Решения, важные для чтения:
//!
//! 1. **Права проверяются по БД, не по `callback_data`.** Кнопка несёт только
//!    `pending_id`; владелец сверяется со строкой `pending_confirms`
//!    (`tg_user_id` для бота, `user_id` для Mini App). Чужая кнопка не меняет
//!    ничего и выглядит как несуществующая.
//! 2. **Идемпотентность подтверждения — отметкой в строке pending, а не
//!    удалением.** После успешного создания задачи строка помечается
//!    (`consumed = true`, `task_id`), а не удаляется: повторное нажатие обязано
//!    ответить «задача уже создана» и назвать **ту же** задачу, чего при
//!    удалении строки сделать нечем. Строка уходит по истечении TTL
//!    ([`purge_expired`]) — новых таблиц карта не заводит.
//! 3. **Правка полей («✏️ Изменить») хранится в самой строке pending**
//!    (`editing = true`): состояние диалога переживает перезапуск процесса,
//!    потому что лежит в БД. Больше [`MAX_EDIT_ATTEMPTS`] повторных извлечений
//!    не делается — дальше пользователю предлагается ручной ввод.
//! 4. **`voice.process` берёт владельца из `voice_uploads`.** Payload задачи
//!    (P4-T2) несёт `upload_id`/`object_key`, но не `user_id`: источник истины —
//!    таблица приёмника. Отсутствие полей/строки — `JobError::permanent`, а не
//!    паника; сбой STT — `transient` (очередь сама сделает backoff).
//!
//! Транскрипт, текст фразы и ключи в лог не пишутся (СЗ §12): в лог уходят
//! длины, идентификаторы и коды ошибок.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::Row as _;
use sqlx::postgres::{PgPool, PgRow};
use teloxide::types::{InlineKeyboardButton, InlineKeyboardMarkup};
use uuid::Uuid;

use crate::bot::handlers::callbacks::CallbackAction;
use crate::bot::send::{SendQueue, SendRequest, dedup_key};
use crate::config::Config;
use crate::error::AppError;
use crate::jobs::worker::{JobError, JobFuture, JobHandler};
use crate::reminders;
use crate::storage::{ObjectStore, StorageError};
use crate::tasks::domain::{NewTask, TaskStatus};
use crate::tasks::repo as tasks_repo;
use crate::users::repo as users_repo;
use crate::voice::extract::{DateParser, ExtractProviderKind, LlmExtractor, from_transcript};
use crate::voice::stt::{SttProvider, transcribe_with_retry};

/// Срок жизни подтверждения (ТЗ §6: 30 минут).
pub const PENDING_TTL_MINUTES: i64 = 30;

/// Сколько раз пользователь может править формулировку автоматически.
pub const MAX_EDIT_ATTEMPTS: i32 = 2;

/// Сдвиг таймзоны по умолчанию (MSK, +180) — как в P4-T4: время из фразы
/// местное. Берётся, когда у пользователя настройка не задана (P4-T4b).
///
/// Определение живёт рядом с парсером (`dates.rs`) — там же, где значение
/// читается; здесь переизлучается, чтобы имя осталось доступным у пайплайна
/// подтверждений.
pub use crate::voice::extract::dates::DEFAULT_TZ_OFFSET_MINUTES;

/// `chat_type` строки pending: подтверждение из личного чата с ботом.
pub const CHAT_TYPE_PRIVATE: &str = "private";

/// `chat_type` строки pending: подтверждение из Mini App.
pub const CHAT_TYPE_MINIAPP: &str = "miniapp";

/// Тип задачи синхронизации календаря (P5 разберёт её).
pub const CALENDAR_SYNC_KIND: &str = "calendar.sync";

/// Вид уведомления для ключа дедупликации превью.
pub const PREVIEW_DEDUP_KIND: &str = "voice-confirm";

/// Ключ payload-а `pending_confirms` с признаком «задача уже создана».
const KEY_CONSUMED: &str = "consumed";

/// Ключ payload-а с идентификатором созданной задачи.
const KEY_TASK_ID: &str = "task_id";

/// Ключ payload-а с признаком «ждём новую формулировку».
const KEY_EDITING: &str = "editing";

/// Ключ payload-а со счётчиком повторных извлечений.
const KEY_EDIT_ATTEMPTS: &str = "edit_attempts";

/// Строка `pending_confirms`.
#[derive(Debug, Clone)]
pub struct PendingConfirm {
    /// Первичный ключ.
    pub id: Uuid,
    /// Владелец (UUID из `users`).
    pub user_id: Uuid,
    /// Telegram user id — им проверяется право нажатия кнопки.
    pub tg_user_id: i64,
    /// `private` (бот) или `miniapp`.
    pub chat_type: String,
    /// Поля задачи: `{transcript, title, due_at, remind_at, priority, tags, confidence, …}`.
    pub payload: Value,
    /// Момент истечения подтверждения.
    pub expires_at: DateTime<Utc>,
}

impl PendingConfirm {
    /// Строка выборки → структура (колонки — как в `SELECT`/`RETURNING`).
    fn from_row(row: &PgRow) -> Result<Self, AppError> {
        Ok(Self {
            id: row.try_get("id")?,
            user_id: row.try_get("user_id")?,
            tg_user_id: row.try_get("tg_user_id")?,
            chat_type: row.try_get("chat_type")?,
            payload: row.try_get("payload")?,
            expires_at: row.try_get("expires_at")?,
        })
    }

    /// Задача уже создана по этому подтверждению.
    pub fn is_consumed(&self) -> bool {
        self.payload
            .get(KEY_CONSUMED)
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    /// Идентификатор созданной задачи (если она уже создана).
    pub fn task_id(&self) -> Option<Uuid> {
        self.payload
            .get(KEY_TASK_ID)
            .and_then(Value::as_str)
            .and_then(|raw| Uuid::parse_str(raw).ok())
    }

    /// Ждём новую формулировку от пользователя.
    pub fn is_editing(&self) -> bool {
        self.payload
            .get(KEY_EDITING)
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    /// Сколько повторных извлечений уже потрачено.
    pub fn edit_attempts(&self) -> i32 {
        self.payload
            .get(KEY_EDIT_ATTEMPTS)
            .and_then(Value::as_i64)
            .and_then(|value| i32::try_from(value).ok())
            .unwrap_or(0)
    }

    /// Подтверждение истекло относительно `now`.
    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        self.expires_at <= now
    }
}

/// Что произошло при подтверждении.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfirmOutcome {
    /// Задача создана этим нажатием.
    Created {
        /// Идентификатор задачи.
        task_id: Uuid,
        /// Поставлена ли синхронизация календаря.
        calendar_sync: bool,
    },
    /// Задача уже была создана раньше — второй `INSERT` не делался.
    AlreadyConfirmed {
        /// Та же задача, что и при первом подтверждении.
        task_id: Uuid,
    },
    /// Подтверждение истекло: строка удалена, задача не создана.
    Expired,
    /// Строки нет или она чужая — для вызывающего это одно и то же.
    NotFound,
}

/// Строка `voice_uploads`, нужная пайплайну.
#[derive(Debug, Clone)]
struct UploadRow {
    id: Uuid,
    user_id: Uuid,
    tg_user_id: i64,
    object_key: String,
    mime_type: String,
}

/// Записать подтверждение в `pending_confirms`.
///
/// # Ошибки
/// `AppError::BadRequest` — `chat_type` вне CHECK-а схемы (`private`/`miniapp`);
/// `AppError::Database` — сбой запроса.
pub async fn save_pending(
    pool: &PgPool,
    user_id: Uuid,
    tg_user_id: i64,
    chat_type: &str,
    payload: &Value,
    ttl_minutes: i64,
) -> Result<PendingConfirm, AppError> {
    if !matches!(chat_type, CHAT_TYPE_PRIVATE | CHAT_TYPE_MINIAPP) {
        return Err(AppError::BadRequest(
            "chat_type подтверждения — private или miniapp".to_owned(),
        ));
    }

    let row = sqlx::query(
        "INSERT INTO pending_confirms (user_id, tg_user_id, chat_type, payload, expires_at) \
         VALUES ($1, $2, $3, $4::jsonb, now() + make_interval(mins => $5::int)) \
         RETURNING id, user_id, tg_user_id, chat_type, payload, expires_at",
    )
    .bind(user_id)
    .bind(tg_user_id)
    .bind(chat_type)
    .bind(payload.to_string())
    // `make_interval(mins => …)` ждёт целое: секунды-дроби здесь не нужны, а
    // f64 в этом месте Postgres отвергает как несовпадение типов.
    .bind(i32::try_from(ttl_minutes).unwrap_or(i32::MAX))
    .fetch_one(pool)
    .await
    .map_err(|err| {
        tracing::error!(error = %err, "подтверждение не записано");
        AppError::Database(err)
    })?;

    PendingConfirm::from_row(&row)
}

/// Прочитать подтверждение.
///
/// Истёкшая строка удаляется и возвращается как `None`: подтверждать её нельзя,
/// а мусор в таблице не копится до общего прохода [`purge_expired`].
///
/// # Ошибки
/// `AppError::Database` — сбой запроса.
pub async fn load_pending(pool: &PgPool, id: Uuid) -> Result<Option<PendingConfirm>, AppError> {
    let row = sqlx::query(
        "SELECT id, user_id, tg_user_id, chat_type, payload, expires_at \
         FROM pending_confirms WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;

    let Some(row) = row else {
        return Ok(None);
    };
    let pending = PendingConfirm::from_row(&row)?;
    if !pending.is_expired(Utc::now()) {
        return Ok(Some(pending));
    }

    tracing::info!(pending_id = %id, "подтверждение истекло — строка удалена");
    delete_pending(pool, id).await?;
    Ok(None)
}

/// Удалить подтверждение (идемпотентно: отсутствие строки — не ошибка).
///
/// # Ошибки
/// `AppError::Database` — сбой запроса.
pub async fn delete_pending(pool: &PgPool, id: Uuid) -> Result<(), AppError> {
    sqlx::query("DELETE FROM pending_confirms WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Удалить все подтверждения со сроком не позже `now`; возвращает их число.
///
/// # Ошибки
/// `AppError::Database` — сбой запроса.
pub async fn purge_expired(pool: &PgPool, now: DateTime<Utc>) -> Result<u64, AppError> {
    let removed = sqlx::query("DELETE FROM pending_confirms WHERE expires_at <= $1")
        .bind(now)
        .execute(pool)
        .await?
        .rows_affected();
    Ok(removed)
}

/// Пометить, что ждём новую формулировку от пользователя.
///
/// # Ошибки
/// `AppError::Database` — сбой запроса.
pub async fn mark_editing(pool: &PgPool, id: Uuid, attempts: i32) -> Result<(), AppError> {
    let patch = json!({ KEY_EDITING: true, KEY_EDIT_ATTEMPTS: attempts });
    sqlx::query("UPDATE pending_confirms SET payload = payload || $2::jsonb WHERE id = $1")
        .bind(id)
        .bind(patch.to_string())
        .execute(pool)
        .await?;
    Ok(())
}

/// Последнее не истёкшее подтверждение, которое ждёт правки от `tg_user_id`.
///
/// # Ошибки
/// `AppError::Database` — сбой запроса.
pub async fn find_editing(
    pool: &PgPool,
    tg_user_id: i64,
) -> Result<Option<PendingConfirm>, AppError> {
    let row = sqlx::query(
        "SELECT id, user_id, tg_user_id, chat_type, payload, expires_at \
         FROM pending_confirms \
         WHERE tg_user_id = $1 AND payload->>'editing' = 'true' AND expires_at > now() \
         ORDER BY expires_at DESC LIMIT 1",
    )
    .bind(tg_user_id)
    .fetch_optional(pool)
    .await?;

    row.as_ref().map(PendingConfirm::from_row).transpose()
}

/// Живое (не истёкшее и не подтверждённое) подтверждение по загрузке.
///
/// Нужно пайплайну: повторная обработка той же задачи `voice.process` не должна
/// плодить второе подтверждение — у пользователя будет ровно одно превью.
///
/// # Ошибки
/// `AppError::Database` — сбой запроса.
pub async fn find_pending_for_upload(
    pool: &PgPool,
    user_id: Uuid,
    upload_id: Uuid,
) -> Result<Option<PendingConfirm>, AppError> {
    let row = sqlx::query(
        "SELECT id, user_id, tg_user_id, chat_type, payload, expires_at \
         FROM pending_confirms \
         WHERE user_id = $1 AND payload->>'upload_id' = $2 AND expires_at > now() \
           AND payload->>'consumed' IS DISTINCT FROM 'true' \
         ORDER BY expires_at DESC LIMIT 1",
    )
    .bind(user_id)
    .bind(upload_id.to_string())
    .fetch_optional(pool)
    .await?;

    row.as_ref().map(PendingConfirm::from_row).transpose()
}

/// Есть ли у пользователя активное подключение календаря.
///
/// # Ошибки
/// `AppError::Database` — сбой запроса.
pub async fn has_active_calendar(pool: &PgPool, user_id: Uuid) -> Result<bool, AppError> {
    let exists = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM calendar_connections \
         WHERE user_id = $1 AND active)",
    )
    .bind(user_id)
    .fetch_one(pool)
    .await?;
    Ok(exists)
}

/// Текст превью для бота: транскрипт, заголовок и срок.
pub fn preview_text(payload: &Value) -> String {
    let transcript = payload
        .get("transcript")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let title = payload
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let due = payload.get("due_at").and_then(Value::as_str);

    let mut text = String::from("🎤 Разобрал голосовое:\n«");
    text.push_str(transcript);
    text.push_str("»\n\nЗадача: ");
    text.push_str(title);
    text.push('\n');
    match due {
        Some(due) => {
            text.push_str("Срок: ");
            text.push_str(due);
            text.push('\n');
        }
        None => text.push_str("Срок: не указан\n"),
    }
    text.push_str("\nПодтвердите создание:");
    text
}

/// Клавиатура подтверждения: «✅ Создать / ✏️ Изменить / 🗑 Отменить».
pub fn confirm_keyboard(pending_id: Uuid) -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::new(vec![
        vec![InlineKeyboardButton::callback(
            "✅ Создать",
            CallbackAction::ConfirmCreate { pending_id }.encode(),
        )],
        vec![
            InlineKeyboardButton::callback(
                "✏️ Изменить",
                CallbackAction::ConfirmEdit { pending_id }.encode(),
            ),
            InlineKeyboardButton::callback(
                "🗑 Отменить",
                CallbackAction::ConfirmCancel { pending_id }.encode(),
            ),
        ],
    ])
}

/// Ключ дедупликации превью: подтверждение и адресат.
fn preview_dedup_key(pending_id: Uuid, tg_user_id: i64) -> String {
    // `dedup_key` принимает i64: берём младшие 8 байт UUID — стабильно для
    // одного и того же pending и уникально в пределах пользователя.
    let bytes = pending_id.as_bytes();
    let mut low = [0_u8; 8];
    low.copy_from_slice(&bytes[8..]);
    let id = i64::from_be_bytes(low);
    dedup_key(PREVIEW_DEDUP_KIND, id, tg_user_id)
}

/// Подтвердить голосовую задачу: создать задачу (и поставить `calendar.sync`).
///
/// Право проверяется по `user_id` строки pending — не по данным клиента.
/// Повторный вызов возвращает [`ConfirmOutcome::AlreadyConfirmed`] без второго
/// `INSERT`; истёкшее подтверждение удаляется.
///
/// # Ошибки
/// `AppError::Validation` — поля извлечения не проходят доменные правила;
/// `AppError::Database` — сбой запроса.
pub async fn confirm_pending(
    pool: &PgPool,
    user_id: Uuid,
    id: Uuid,
) -> Result<ConfirmOutcome, AppError> {
    let Some(pending) = load_pending(pool, id).await? else {
        return Ok(ConfirmOutcome::NotFound);
    };
    if pending.user_id != user_id {
        return Ok(ConfirmOutcome::NotFound);
    }
    if pending.is_consumed() {
        return match pending.task_id() {
            Some(task_id) => Ok(ConfirmOutcome::AlreadyConfirmed { task_id }),
            // Помеченное подтверждение без задачи — рассинхрон: повторять
            // INSERT нельзя, но и «уже создано» сказать нечего.
            None => {
                tracing::error!(pending_id = %id, "подтверждение помечено, но задачи нет");
                Ok(ConfirmOutcome::NotFound)
            }
        };
    }

    let profile =
        sqlx::query("SELECT reminder_offset_min, notify_enabled FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
    let Some(profile) = profile else {
        return Ok(ConfirmOutcome::NotFound);
    };
    let offset_min: i32 = profile.try_get("reminder_offset_min")?;
    let notify_enabled: bool = profile.try_get("notify_enabled")?;

    let new_task = task_from_payload(&pending.payload)?;
    let task = tasks_repo::insert(pool, user_id, &new_task, offset_min)
        .await
        .map_err(|err| match err {
            tasks_repo::TaskRepoError::Domain(domain) => match domain.fields() {
                Some(fields) => AppError::Validation {
                    fields: fields.clone(),
                },
                None => AppError::Conflict(domain.to_string()),
            },
            tasks_repo::TaskRepoError::Database(err) => AppError::Database(err),
        })?;

    // P6-T1: задача из голосового подтверждения тоже получает напоминание.
    reminders::reschedule_logged(pool, user_id, &task, offset_min, notify_enabled).await;

    let mark = json!({ KEY_CONSUMED: true, KEY_TASK_ID: task.id.to_string() });
    sqlx::query("UPDATE pending_confirms SET payload = payload || $2::jsonb WHERE id = $1")
        .bind(id)
        .bind(mark.to_string())
        .execute(pool)
        .await?;

    let mut calendar_sync = false;
    if new_task.due_at.is_some() {
        // Дебаунс (P5-T5c): ключ идемпотентности считается от подключения и
        // пятиминутного окна, поэтому три подтверждения за пять минут дают один
        // прогон, а не три. Для текста подтверждения важно только, есть ли
        // активное подключение.
        calendar_sync = crate::calendar::sync::enqueue_sync(pool, user_id, Some(task.id))
            .await?
            .has_connection();
    }

    tracing::info!(
        task_id = %task.id,
        calendar_sync,
        "голосовая задача подтверждена"
    );
    Ok(ConfirmOutcome::Created {
        task_id: task.id,
        calendar_sync,
    })
}

/// Отменить подтверждение: строка удаляется, задача не создаётся.
///
/// # Ошибки
/// `AppError::Database` — сбой запроса.
pub async fn cancel_pending(pool: &PgPool, user_id: Uuid, id: Uuid) -> Result<bool, AppError> {
    let Some(pending) = load_pending(pool, id).await? else {
        return Ok(false);
    };
    if pending.user_id != user_id {
        return Ok(false);
    }
    delete_pending(pool, id).await?;
    Ok(true)
}

/// Что произошло при попытке правки.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditOutcome {
    /// Поля пересчитаны по новой формулировке; сколько попыток потрачено.
    Updated {
        /// Номер текущей попытки (1 — первая правка).
        attempt: i32,
        /// Заголовок после извлечения — для ответа пользователю.
        title: String,
    },
    /// Лимит повторных извлечений исчерпан: дальше только ручной ввод.
    AttemptsExhausted,
    /// Строки нет, она истекла или чужая.
    NotFound,
}

/// Пересчитать поля по новой формулировке.
///
/// Повторных извлечений не больше [`MAX_EDIT_ATTEMPTS`]; дальше возвращается
/// [`EditOutcome::AttemptsExhausted`] и пользователю предлагается ручной ввод.
///
/// # Ошибки
/// `AppError::Database` — сбой запроса.
pub async fn apply_edit(
    pool: &PgPool,
    config: &Config,
    user_id: Uuid,
    id: Uuid,
    phrase: &str,
) -> Result<EditOutcome, AppError> {
    let Some(pending) = load_pending(pool, id).await? else {
        return Ok(EditOutcome::NotFound);
    };
    if pending.user_id != user_id || pending.is_consumed() {
        return Ok(EditOutcome::NotFound);
    }
    let attempts = pending.edit_attempts();
    if attempts >= MAX_EDIT_ATTEMPTS {
        return Ok(EditOutcome::AttemptsExhausted);
    }

    // P4-T4b: срок пересчитывается по таймзоне владельца подтверждения.
    let tz_offset_minutes = user_tz_offset_minutes(pool, user_id).await;
    let extraction = extract_fields(config, phrase, tz_offset_minutes).await;
    let transcript = phrase.trim();
    let fields = json!({
        "transcript": transcript,
        "title": extraction.task.title,
        "due_at": extraction.task.due_at.map(|due| due.to_rfc3339()),
        "remind_offset_min": extraction.task.remind_offset_min,
        "priority": extraction.task.priority,
        "tags": extraction.task.tags,
        "confidence": extraction.task.confidence,
        "source": extraction.source,
        "needs_review": extraction.needs_review,
        KEY_EDITING: false,
        KEY_EDIT_ATTEMPTS: attempts + 1,
    });

    sqlx::query("UPDATE pending_confirms SET payload = payload || $2::jsonb WHERE id = $1")
        .bind(id)
        .bind(fields.to_string())
        .execute(pool)
        .await?;

    Ok(EditOutcome::Updated {
        attempt: attempts + 1,
        title: extraction.task.title,
    })
}

/// Собрать [`NewTask`] из payload-а подтверждения.
///
/// Значения приходят из БД, которую наполнил наш же пайплайн, но доверия «на
/// слово» нет: отсутствующий/нестроковый заголовок — отказ, а не паника.
/// Статус новой задачи — `backlog`, напоминание считается репозиторием от
/// профиля пользователя (ТЗ §6).
fn task_from_payload(payload: &Value) -> Result<NewTask, AppError> {
    let title = payload
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .ok_or_else(|| AppError::Validation {
            fields: std::collections::BTreeMap::from([(
                "title".to_owned(),
                "в подтверждении нет заголовка задачи".to_owned(),
            )]),
        })?;

    let due_at = payload
        .get("due_at")
        .and_then(Value::as_str)
        .and_then(|raw| DateTime::parse_from_rfc3339(raw).ok())
        .map(|due| due.with_timezone(&Utc));

    let priority = payload
        .get("priority")
        .and_then(Value::as_i64)
        .and_then(|value| i32::try_from(value).ok())
        .unwrap_or(crate::tasks::domain::DEFAULT_PRIORITY);

    let tags = payload
        .get("tags")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    Ok(NewTask {
        title: title.to_owned(),
        description: None,
        due_at,
        remind_at: None,
        priority,
        tags,
        status: TaskStatus::Backlog,
    })
}

/// Извлечь поля задачи из фразы: LLM при `EXTRACT_PROVIDER=llm`, иначе деградация.
///
/// `tz_offset_minutes` — сдвиг таймзоны пользователя (P4-T4b): по нему парсер
/// считает местное время фразы. Значение готовит [`user_tz_offset_minutes`].
async fn extract_fields(
    config: &Config,
    phrase: &str,
    tz_offset_minutes: i32,
) -> crate::voice::extract::Extraction {
    let parser = DateParser::new(Utc::now(), tz_offset_minutes);
    match config.extract_provider {
        ExtractProviderKind::Llm => {
            LlmExtractor::from_config(config)
                .extract(phrase, &parser)
                .await
        }
        ExtractProviderKind::Disabled => from_transcript(phrase),
    }
}

/// Сдвиг таймзоны пользователя для парсера сроков (P4-T4b).
///
/// Значение — из настроек (`users.tz_offset_minutes`); настройка не задана
/// (строки нет) или не читается — [`DEFAULT_TZ_OFFSET_MINUTES`] (MSK). Сбой
/// чтения не отменяет разбор фразы: срок важнее точности сдвига, а сам сбой
/// виден в журнале.
async fn user_tz_offset_minutes(pool: &PgPool, user_id: Uuid) -> i32 {
    match users_repo::get_tz_offset_minutes(pool, user_id).await {
        Ok(Some(offset)) => offset,
        Ok(None) => DEFAULT_TZ_OFFSET_MINUTES,
        Err(err) => {
            tracing::warn!(error = %err, "сдвиг таймзоны пользователя не прочитан — дефолт");
            DEFAULT_TZ_OFFSET_MINUTES
        }
    }
}

/// Payload подтверждения: транскрипт и поля задачи.
pub fn pending_payload(transcript: &str, extraction: &crate::voice::extract::Extraction) -> Value {
    json!({
        "transcript": transcript.trim(),
        "title": extraction.task.title,
        "due_at": extraction.task.due_at.map(|due| due.to_rfc3339()),
        "remind_offset_min": extraction.task.remind_offset_min,
        "priority": extraction.task.priority,
        "tags": extraction.task.tags,
        "confidence": extraction.task.confidence,
        "source": extraction.source,
        "needs_review": extraction.needs_review,
        KEY_EDITING: false,
        KEY_EDIT_ATTEMPTS: 0,
        KEY_CONSUMED: false,
    })
}

/// Обработчик задачи `voice.process`: голос → подтверждение с кнопками.
pub struct VoiceProcessHandler {
    pool: PgPool,
    config: Config,
    store: Option<Arc<dyn ObjectStore>>,
    sender: Option<Arc<SendQueue>>,
}

impl VoiceProcessHandler {
    /// Собрать обработчик из состояния процесса.
    pub fn new(
        pool: PgPool,
        config: Config,
        store: Option<Arc<dyn ObjectStore>>,
        sender: Option<Arc<SendQueue>>,
    ) -> Self {
        Self {
            pool,
            config,
            store,
            sender,
        }
    }
}

impl JobHandler for VoiceProcessHandler {
    fn handle<'a>(&'a self, payload: Value) -> JobFuture<'a> {
        Box::pin(async move {
            run_voice_job(
                &self.pool,
                &self.config,
                self.store.as_deref(),
                self.sender.as_deref(),
                &payload,
            )
            .await
        })
    }
}

/// Разобрать одно голосовое сообщение и положить результат в подтверждения.
///
/// Шаги: владелец и ключ объекта из `voice_uploads` → аудио из хранилища → STT →
/// извлечение полей → `save_pending` (TTL 30 мин) → превью с кнопками.
///
/// # Ошибки
/// [`JobError::Transient`] — сбой, который может пройти сам (сеть, STT,
/// хранилище недоступно): очередь повторит задачу. [`JobError::Permanent`] —
/// битые данные и пустой транскрипт: повторять нечего.
pub async fn run_voice_job(
    pool: &PgPool,
    config: &Config,
    store: Option<&dyn ObjectStore>,
    sender: Option<&SendQueue>,
    payload: &Value,
) -> Result<(), JobError> {
    let job_id = payload
        .get("job_id")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| JobError::permanent("в payload нет непустого job_id"))?;

    let Some(upload) = resolve_upload(pool, payload, job_id).await? else {
        return Err(JobError::permanent(
            "аудио не найдено в voice_uploads — нечего разбирать",
        ));
    };

    let Some(store) = store else {
        return Err(JobError::permanent(
            "объектное хранилище не подключено — аудио недоступно",
        ));
    };

    // Повтор задачи `voice.process` (перезапуск очереди после сбоя) не должен
    // создавать второе подтверждение: у пользователя остаётся одно живое превью.
    // Проверка идёт до STT — платить за распознавание дважды незачем.
    match find_pending_for_upload(pool, upload.user_id, upload.id).await {
        Ok(Some(existing)) => {
            tracing::info!(
                pending_id = %existing.id,
                job_id,
                "голосовое уже разобрано — подтверждение ждёт решения"
            );
            return Ok(());
        }
        Ok(None) => {}
        Err(err) => {
            // Проверка не удалась — разбор не теряем: ниже появится новое
            // подтверждение (в худшем случае их будет два, оба истекут по TTL).
            tracing::error!(error = %err, job_id, "проверка живого подтверждения не удалась");
        }
    }

    let audio = match store.get(upload.object_key.clone()).await {
        Ok(bytes) => bytes,
        Err(StorageError::NotFound) => {
            return Err(JobError::permanent("объект аудио не найден в хранилище"));
        }
        Err(err @ (StorageError::TooLarge | StorageError::Unavailable)) => {
            return Err(JobError::transient(err.to_string()));
        }
        Err(err) => return Err(JobError::transient(err.to_string())),
    };

    let provider = SttProvider::from_config(config);
    let transcript = match transcribe_with_retry(&provider, &audio, &upload.mime_type).await {
        Ok(transcript) => transcript,
        Err(err) if err.is_transient() => return Err(JobError::transient(err.to_string())),
        Err(err) => return Err(JobError::permanent(err.to_string())),
    };
    if transcript.text.trim().is_empty() {
        return Err(JobError::permanent("STT вернул пустой транскрипт"));
    }

    let tz_offset_minutes = user_tz_offset_minutes(pool, upload.user_id).await;
    let extraction = extract_fields(config, &transcript.text, tz_offset_minutes).await;
    let mut pending_payload = pending_payload(&transcript.text, &extraction);
    // Связь подтверждения с загрузкой и задачей разбора: по ней Mini App
    // находит живое подтверждение по `GET /api/v1/voice/jobs/{job_id}` (шаг 4).
    pending_payload["upload_id"] = json!(upload.id.to_string());
    pending_payload["job_id"] = json!(job_id);
    let pending = save_pending(
        pool,
        upload.user_id,
        upload.tg_user_id,
        CHAT_TYPE_PRIVATE,
        &pending_payload,
        PENDING_TTL_MINUTES,
    )
    .await
    .map_err(|err| match err {
        // Данные из БД нечитаемы/неполны — повтор не поможет.
        AppError::BadRequest(reason) => JobError::permanent(reason),
        other => JobError::transient(other.to_string()),
    })?;

    tracing::info!(
        pending_id = %pending.id,
        audio_bytes = audio.len(),
        source = extraction.source,
        "голосовое разобрано и ждёт подтверждения"
    );

    match sender {
        Some(queue) => {
            let text = preview_text(&pending.payload);
            let keyboard = confirm_keyboard(pending.id);
            let dedup = preview_dedup_key(pending.id, upload.tg_user_id);
            let request = SendRequest::new(upload.tg_user_id, upload.tg_user_id, &dedup, &text)
                .with_keyboard(&keyboard);
            match queue.send(request).await {
                Ok(_) => {}
                // Подтверждение уже лежит в БД: пользователь увидит его в Mini App
                // (`GET /api/v1/voice/jobs/{job_id}`), а повтор задачи создал бы
                // второе подтверждение — поэтому не ошибка, а запись в лог.
                Err(err) => tracing::error!(
                    pending_id = %pending.id,
                    error = %err,
                    "превью подтверждения не отправлено"
                ),
            }
        }
        None => tracing::warn!(
            pending_id = %pending.id,
            "очередь отправки недоступна — превью подтверждения не отправлено"
        ),
    }

    Ok(())
}

/// Найти строку `voice_uploads` для payload-а задачи.
///
/// # Ошибки
/// [`JobError::Transient`] — сбой запроса к БД.
async fn resolve_upload(
    pool: &PgPool,
    payload: &Value,
    job_id: &str,
) -> Result<Option<UploadRow>, JobError> {
    let upload_id = payload
        .get("upload_id")
        .and_then(Value::as_str)
        .and_then(|raw| Uuid::parse_str(raw).ok());
    let object_key = payload.get("object_key").and_then(Value::as_str);

    let row = match (upload_id, object_key) {
        (Some(id), _) => {
            sqlx::query(
                "SELECT id, user_id, tg_user_id, object_key, mime_type \
                 FROM voice_uploads WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
        }
        (None, Some(key)) => {
            sqlx::query(
                "SELECT id, user_id, tg_user_id, object_key, mime_type \
                 FROM voice_uploads WHERE object_key = $1",
            )
            .bind(key)
            .fetch_optional(pool)
            .await
        }
        // Ни `upload_id`, ни `object_key` — искать нечего; `job_id` только
        // логируем, чтобы отказ было с чем сопоставить.
        (None, None) => {
            tracing::warn!(job_id, "в payload нет ни upload_id, ни object_key");
            return Ok(None);
        }
    }
    .map_err(|err| {
        tracing::error!(error = %err, job_id, "чтение voice_uploads не удалось");
        JobError::transient("БД недоступна при чтении загрузки")
    })?;

    let Some(row) = row else {
        return Ok(None);
    };
    Ok(Some(UploadRow {
        id: row.try_get("id").map_err(|err| {
            tracing::error!(error = %err, "voice_uploads.id не читается");
            JobError::permanent("строка загрузки повреждена")
        })?,
        user_id: row.try_get("user_id").map_err(|err| {
            tracing::error!(error = %err, "voice_uploads.user_id не читается");
            JobError::permanent("строка загрузки повреждена")
        })?,
        tg_user_id: row.try_get("tg_user_id").map_err(|err| {
            tracing::error!(error = %err, "voice_uploads.tg_user_id не читается");
            JobError::permanent("строка загрузки повреждена")
        })?,
        object_key: row.try_get("object_key").map_err(|err| {
            tracing::error!(error = %err, "voice_uploads.object_key не читается");
            JobError::permanent("строка загрузки повреждена")
        })?,
        mime_type: row.try_get("mime_type").map_err(|err| {
            tracing::error!(error = %err, "voice_uploads.mime_type не читается");
            JobError::permanent("строка загрузки повреждена")
        })?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voice::stt::SttError;

    fn extraction(title: &str) -> crate::voice::extract::Extraction {
        from_transcript(title)
    }

    #[test]
    fn payload_keeps_fields_and_starts_unconfirmed() {
        let payload = pending_payload(
            "позвонить маме завтра",
            &extraction("позвонить маме завтра"),
        );
        assert_eq!(payload["transcript"], "позвонить маме завтра");
        assert_eq!(payload["title"], "позвонить маме завтра");
        assert_eq!(payload[KEY_CONSUMED], false);
        assert_eq!(payload[KEY_EDITING], false);
        assert_eq!(payload[KEY_EDIT_ATTEMPTS], 0);
    }

    #[test]
    fn task_from_payload_rejects_missing_title() {
        let err = task_from_payload(&json!({ "due_at": null }));
        assert!(
            matches!(err, Err(AppError::Validation { .. })),
            "без заголовка задача не собирается: {err:?}"
        );
        let blank = task_from_payload(&json!({ "title": "   " }));
        assert!(matches!(blank, Err(AppError::Validation { .. })));
    }

    #[test]
    fn task_from_payload_reads_due_and_priority() {
        let task = task_from_payload(&json!({
            "title": "позвонить маме",
            "due_at": "2026-10-12T15:00:00+00:00",
            "priority": 2,
            "tags": ["дом", "звонок"],
        }))
        .expect("payload корректен");
        assert_eq!(task.title, "позвонить маме");
        assert_eq!(task.priority, 2);
        assert_eq!(task.tags, vec!["дом".to_owned(), "звонок".to_owned()]);
        assert_eq!(task.status, TaskStatus::Backlog);
        assert!(task.remind_at.is_none(), "напоминание считает репозиторий");
        assert_eq!(
            task.due_at.map(|due| due.to_rfc3339()),
            Some("2026-10-12T15:00:00+00:00".to_owned())
        );
    }

    #[test]
    fn task_from_payload_defaults_priority_when_broken() {
        let task = task_from_payload(&json!({ "title": "задача", "priority": "высокий" }))
            .expect("битый приоритет не роняет сборку задачи");
        assert_eq!(task.priority, crate::tasks::domain::DEFAULT_PRIORITY);
    }

    #[test]
    fn preview_text_shows_transcript_and_title() {
        let payload = pending_payload("позвонить маме завтра", &extraction("позвонить маме"));
        let text = preview_text(&payload);
        assert!(text.contains("позвонить маме завтра"), "{text}");
        assert!(text.contains("Срок: не указан"), "{text}");
    }

    #[test]
    fn keyboard_carries_three_confirm_buttons() {
        let id = Uuid::parse_str("6f1a1c9e-3b1e-4a5a-9c7d-2b0f4e6a8c11").expect("uuid");
        let keyboard = confirm_keyboard(id);
        let encoded = serde_json::to_value(&keyboard).expect("клавиатура сериализуется");
        let callbacks = encoded
            .to_string()
            .split("callback_data\":\"")
            .skip(1)
            .map(|part| part.split('"').next().unwrap_or_default().to_owned())
            .collect::<Vec<_>>();
        assert_eq!(
            callbacks,
            vec![
                CallbackAction::ConfirmCreate { pending_id: id }.encode(),
                CallbackAction::ConfirmEdit { pending_id: id }.encode(),
                CallbackAction::ConfirmCancel { pending_id: id }.encode(),
            ]
        );
        for data in callbacks {
            assert!(
                data.len() <= crate::bot::handlers::MAX_CALLBACK_DATA,
                "«{data}» длиннее предела Telegram"
            );
        }
    }

    #[test]
    fn confirm_data_is_parsed_back_to_the_same_action() {
        let id = Uuid::new_v4();
        for action in [
            CallbackAction::ConfirmCreate { pending_id: id },
            CallbackAction::ConfirmEdit { pending_id: id },
            CallbackAction::ConfirmCancel { pending_id: id },
        ] {
            assert_eq!(
                crate::bot::handlers::callbacks::parse(&action.encode()),
                Some(action)
            );
        }
    }

    #[test]
    fn transient_and_permanent_stt_errors_map_to_job_errors() {
        // Проверяем саму классификацию: пустой транскрипт — постоянный отказ,
        // таймаут провайдера — временный (без сети и без БД).
        assert!(!SttError::Permanent("пусто".to_owned()).is_transient());
        assert!(SttError::Transient("таймаут".to_owned()).is_transient());
    }
}
