//! Обработчик задачи `voice.process`: голос → подтверждение с кнопками.
//!
//! Вынесено из `mod.rs`: здесь job-пайплайн (STT, извлечение полей, загрузка,
//! запись pending), в `mod.rs` остались типы и константы, в `repo.rs` — SQL.

use std::sync::Arc;

use serde_json::{Value, json};
use sqlx::Row;
use sqlx::postgres::PgPool;
use uuid::Uuid;

use crate::bot::send::{SendQueue, SendRequest};
use crate::config::Config;
use crate::error::AppError;
use crate::jobs::worker::{JobError, JobFuture, JobHandler};
use crate::storage::{ObjectStore, StorageError};
use crate::voice::stt::{SttProvider, transcribe_with_retry};

use super::ui::{confirm_keyboard, preview_text};
use super::{
    CHAT_TYPE_MINIAPP, CHAT_TYPE_PRIVATE, PENDING_TTL_MINUTES, UploadRow, extract_fields,
    find_pending_for_upload, pending_payload, preview_dedup_key, save_pending,
    user_tz_offset_minutes,
};

/// `chat_type` подтверждения по источнику загрузки `voice_uploads.source`.
///
/// `'miniapp'` → подтверждение живёт только в Mini App (превью в Telegram не
/// слалось никогда); `'bot'` (и любое неизвестное значение — старые строки) →
/// как раньше: превью в личный чат с ботом.
fn chat_type_for_source(source: &str) -> &'static str {
    if source.eq_ignore_ascii_case("miniapp") {
        CHAT_TYPE_MINIAPP
    } else {
        CHAT_TYPE_PRIVATE
    }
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
    let mut pending_payload = pending_payload(&transcript.text, &extraction, tz_offset_minutes);
    // Связь подтверждения с загрузкой и задачей разбора: по ней Mini App
    // находит живое подтверждение по `GET /api/v1/voice/jobs/{job_id}` (шаг 4).
    pending_payload["upload_id"] = json!(upload.id.to_string());
    pending_payload["job_id"] = json!(job_id);
    let pending = save_pending(
        pool,
        upload.user_id,
        upload.tg_user_id,
        chat_type_for_source(&upload.source),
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

    // Превью подтверждения в Telegram отправляется только для загрузок из чата
    // с ботом. Голосовые из Mini App (план) не дублируются в чат — баг #915e6e9c:
    // задача сохранялась только в плане, а сообщение в Telegram уходило.
    if upload.source == "miniapp" {
        tracing::info!(
            pending_id = %pending.id,
            "загрузка из Mini App — превью подтверждения в Telegram не отправляется"
        );
        return Ok(());
    }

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
                "SELECT id, user_id, tg_user_id, object_key, mime_type, source \
                 FROM voice_uploads WHERE id = $1",
            )
            .bind(id)
            .fetch_optional(pool)
            .await
        }
        (None, Some(key)) => {
            sqlx::query(
                "SELECT id, user_id, tg_user_id, object_key, mime_type, source \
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
        source: row
            .try_get::<String, _>("source")
            .unwrap_or_else(|_| "bot".to_owned()),
    }))
}
