//! Приём голосовых и аудио-сообщений (P4-T2).
//!
//! Путь приёма:
//! 1. **Проверки до скачивания.** Размер (≤ 50 МБ), длительность (≤ 15 мин) и
//!    MIME из белого списка проверяются по метаданным апдейта — до `getFile` и
//!    до любой записи в БД/хранилище. Отказ не создаёт ни объекта, ни строки,
//!    ни задачи в очереди.
//! 2. **Ключ объекта** строится как `audio/{user_id}/{uuid}.{ext}`, где `ext`
//!    выводится **из MIME**, а имя файла из апдейта (`file_name`) в путь не
//!    попадает вовсе — path traversal через него невозможен.
//! 3. **Приватность.** Объект кладётся через [`ObjectStore`] без публичного
//!    ACL; наружу отдаётся только идентификатор строки, не ссылка.
//! 4. **Идемпотентность.** `file_unique_id` — ключ: повторный приём того же
//!    файла не создаёт ни второго объекта, ни второй задачи `voice.process`.
//!
//! Bot API (`getFile` + скачивание) реализован здесь через `reqwest`: в
//! `src/bot/api.rs` метода `getFile` нет, и карта его не добавляет.

use std::future::Future;
use std::pin::Pin;

use chrono::Utc;
use serde::Deserialize;
use serde_json::json;
use sqlx::PgPool;
use teloxide::types::{Audio, Voice};
use uuid::Uuid;

use crate::bot::api::DEFAULT_API_BASE;
use crate::config::Secret;
use crate::error::AppError;
use crate::jobs::queue;
use crate::storage::{ObjectStore, StorageError};

/// Тип фоновой задачи на разбор принятого аудио (обработчик — P4-T3).
pub const VOICE_JOB_KIND: &str = "voice.process";

/// Предел размера аудио: 50 МБ (ТЗ).
pub const MAX_AUDIO_BYTES: u64 = 50 * 1024 * 1024;

/// Предел длительности: 15 минут (ТЗ).
pub const MAX_DURATION_SECS: u32 = 15 * 60;

/// Белый список MIME-типов аудио (ТЗ P4-T2).
pub const ALLOWED_MIME_TYPES: &[&str] = &[
    "audio/ogg",
    "audio/mpeg",
    "audio/mp4",
    "audio/x-m4a",
    "audio/wav",
    "audio/webm",
];

/// Допустимый формат аудио: MIME из белого списка и расширение объекта.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioFormat {
    /// `audio/ogg` (голосовые Telegram) → `.ogg`.
    Ogg,
    /// `audio/mpeg` → `.mp3`.
    Mp3,
    /// `audio/mp4` → `.m4a`.
    Mp4,
    /// `audio/x-m4a` → `.m4a`.
    M4a,
    /// `audio/wav` → `.wav`.
    Wav,
    /// `audio/webm` → `.webm`.
    Webm,
}

impl AudioFormat {
    /// Формат по MIME-типу; `None` — тип не из белого списка.
    ///
    /// Параметры вроде `; codecs=opus` отбрасываются, регистр не важен.
    pub fn from_mime(raw: &str) -> Option<Self> {
        let essence = raw
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        match essence.as_str() {
            "audio/ogg" => Some(Self::Ogg),
            "audio/mpeg" => Some(Self::Mp3),
            "audio/mp4" => Some(Self::Mp4),
            "audio/x-m4a" => Some(Self::M4a),
            "audio/wav" => Some(Self::Wav),
            "audio/webm" => Some(Self::Webm),
            _ => None,
        }
    }

    /// Расширение объекта (в него и попадает формат — не имя файла из апдейта).
    pub fn extension(self) -> &'static str {
        match self {
            Self::Ogg => "ogg",
            Self::Mp3 => "mp3",
            Self::Mp4 | Self::M4a => "m4a",
            Self::Wav => "wav",
            Self::Webm => "webm",
        }
    }

    /// Content-Type для записи объекта (канонический MIME формата).
    pub fn content_type(self) -> &'static str {
        match self {
            Self::Ogg => "audio/ogg",
            Self::Mp3 => "audio/mpeg",
            Self::Mp4 | Self::M4a => "audio/mp4",
            Self::Wav => "audio/wav",
            Self::Webm => "audio/webm",
        }
    }
}

/// Метаданные аудио: из апдейта Telegram ([`AudioMeta::from_voice`] /
/// [`AudioMeta::from_audio`]) или из multipart Mini App.
///
/// `file_name` хранится для диагностики, но **в путь объекта не попадает**
/// (см. [`object_key`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioMeta {
    /// `file_id` для `getFile` (у multipart-приёма пустой — байты уже пришли).
    pub file_id: String,
    /// Ключ идемпотентности (`file_unique_id` из апдейта).
    pub file_unique_id: String,
    /// Размер в байтах (как сообщил отправитель/клиент).
    pub size_bytes: u64,
    /// Длительность в секундах.
    pub duration_secs: u32,
    /// MIME-тип (может отсутствовать — тогда отказ).
    pub mime_type: Option<String>,
    /// Имя файла из апдейта — **никогда** не участвует в ключе объекта.
    pub file_name: Option<String>,
}

impl AudioMeta {
    /// Метаданные голосового сообщения.
    pub fn from_voice(voice: &Voice) -> Self {
        Self {
            file_id: voice.file.id.0.clone(),
            file_unique_id: voice.file.unique_id.0.clone(),
            size_bytes: u64::from(voice.file.size),
            duration_secs: voice.duration.seconds(),
            mime_type: voice.mime_type.as_ref().map(ToString::to_string),
            file_name: None,
        }
    }

    /// Метаданные аудио-файла (у него есть `file_name`).
    pub fn from_audio(audio: &Audio) -> Self {
        Self {
            file_id: audio.file.id.0.clone(),
            file_unique_id: audio.file.unique_id.0.clone(),
            size_bytes: u64::from(audio.file.size),
            duration_secs: audio.duration.seconds(),
            mime_type: audio.mime_type.as_ref().map(ToString::to_string),
            file_name: audio.file_name.clone(),
        }
    }
}

/// Причина отказа приёма.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rejection {
    /// Файл больше [`MAX_AUDIO_BYTES`].
    TooLarge {
        /// Фактический размер.
        size_bytes: u64,
    },
    /// Длительность больше [`MAX_DURATION_SECS`].
    TooLong {
        /// Фактическая длительность в секундах.
        duration_secs: u32,
    },
    /// MIME-тип отсутствует или не из белого списка.
    UnsupportedType {
        /// Полученный MIME (если был).
        mime_type: Option<String>,
    },
}

impl Rejection {
    /// Машиночитаемый код причины (уходит клиенту как `error.code`).
    pub fn code(&self) -> &'static str {
        match self {
            Self::TooLarge { .. } => "audio_too_large",
            Self::TooLong { .. } => "audio_too_long",
            Self::UnsupportedType { .. } => "audio_type_unsupported",
        }
    }

    /// HTTP-статус причины.
    pub fn status(&self) -> axum::http::StatusCode {
        match self {
            Self::TooLarge { .. } => axum::http::StatusCode::PAYLOAD_TOO_LARGE,
            Self::TooLong { .. } => axum::http::StatusCode::UNPROCESSABLE_ENTITY,
            Self::UnsupportedType { .. } => axum::http::StatusCode::UNSUPPORTED_MEDIA_TYPE,
        }
    }

    /// Причина для лога (клиенту не отдаётся).
    pub fn reason(&self) -> String {
        match self {
            Self::TooLarge { size_bytes } => {
                format!("аудио {size_bytes} байт больше предела {MAX_AUDIO_BYTES}")
            }
            Self::TooLong { duration_secs } => {
                format!("аудио {duration_secs} с длиннее предела {MAX_DURATION_SECS} с")
            }
            Self::UnsupportedType { mime_type } => match mime_type {
                Some(mime) => format!("MIME-тип {mime} не в белом списке"),
                None => "у аудио нет MIME-типа".to_owned(),
            },
        }
    }
}

impl std::fmt::Display for Rejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.reason())
    }
}

impl std::error::Error for Rejection {}

/// Проверить метаданные до скачивания: размер → длительность → тип.
///
/// Чистая функция: ни БД, ни сети, ни хранилища — отказ гарантированно не
/// оставляет следов.
///
/// # Ошибки
/// [`Rejection`] — превышен размер/длительность или тип не из белого списка.
pub fn check_limits(meta: &AudioMeta) -> Result<AudioFormat, Rejection> {
    if meta.size_bytes > MAX_AUDIO_BYTES {
        return Err(Rejection::TooLarge {
            size_bytes: meta.size_bytes,
        });
    }
    if meta.duration_secs > MAX_DURATION_SECS {
        return Err(Rejection::TooLong {
            duration_secs: meta.duration_secs,
        });
    }
    let format = meta
        .mime_type
        .as_deref()
        .and_then(AudioFormat::from_mime)
        .ok_or_else(|| Rejection::UnsupportedType {
            mime_type: meta.mime_type.clone(),
        })?;
    Ok(format)
}

/// Ключ объекта: `audio/{user_id}/{uuid}.{ext}`.
///
/// Расширение берётся из MIME метаданных; `file_name` не используется, поэтому
/// значения вида `../../etc/passwd` на путь не влияют.
///
/// # Ошибки
/// [`Rejection::UnsupportedType`] — MIME не из белого списка.
pub fn object_key(user_id: Uuid, upload_id: Uuid, meta: &AudioMeta) -> Result<String, Rejection> {
    let format = meta
        .mime_type
        .as_deref()
        .and_then(AudioFormat::from_mime)
        .ok_or_else(|| Rejection::UnsupportedType {
            mime_type: meta.mime_type.clone(),
        })?;
    Ok(format!(
        "audio/{user_id}/{upload_id}.{}",
        format.extension()
    ))
}

/// Источник голосовой загрузки (0.7.18 · карта t_0b96246f): определяет,
/// нужно ли слать превью подтверждения в Telegram.
///
/// * [`VoiceSource::Bot`] — голосовое из чата с ботом: превью обязательно.
/// * [`VoiceSource::MiniApp`] — загрузка из Mini App (план): превью в
///   Telegram не отправляется, подтверждение живёт только в Mini App.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceSource {
    /// Приём из чата с ботом (или старый клиент без явного источника).
    Bot,
    /// Приём из Mini App через `POST /api/v1/voice`.
    MiniApp,
}

impl VoiceSource {
    /// Строка для колонки `voice_uploads.source` (совпадает с CHECK-ом схемы).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bot => "bot",
            Self::MiniApp => "miniapp",
        }
    }

    /// Разбор значения из multipart-поля/БД; неизвестное — `Bot` (консервативно:
    /// поведение «бот + превью», дубликат в чат не теряем).
    pub fn from_raw(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "miniapp" => Self::MiniApp,
            _ => Self::Bot,
        }
    }
}

/// Итог приёма.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accepted {
    /// Идентификатор строки `voice_uploads` (единственное, что уходит клиенту).
    pub id: Uuid,
    /// Приватный ключ объекта в хранилище (наружу не отдаётся).
    pub object_key: String,
    /// `true` — этот `file_unique_id` уже принимался, повтор ничего не создал.
    pub duplicate: bool,
}

/// Отказ приёма аудио.
#[derive(Debug, thiserror::Error)]
pub enum IntakeError {
    /// Метаданные не прошли проверки — следов не осталось.
    #[error("{0}")]
    Rejected(Rejection),
    /// `file_unique_id` уже принят другим пользователем.
    #[error("этот файл уже принят")]
    Conflict,
    /// Хранилище, Telegram или БД недоступны (детали — в логе).
    #[error("внутренняя ошибка приёма аудио")]
    Internal,
}

impl From<Rejection> for IntakeError {
    fn from(rejection: Rejection) -> Self {
        Self::Rejected(rejection)
    }
}

impl From<StorageError> for IntakeError {
    fn from(err: StorageError) -> Self {
        match err {
            StorageError::NotFound => {
                tracing::error!("voice: объект не найден сразу после записи");
                Self::Internal
            }
            other => {
                tracing::error!(error = %other, "voice: хранилище отказало");
                Self::Internal
            }
        }
    }
}

impl From<sqlx::Error> for IntakeError {
    fn from(err: sqlx::Error) -> Self {
        tracing::error!(error = %err, "voice: ошибка БД при приёме аудио");
        Self::Internal
    }
}

impl From<IntakeError> for AppError {
    fn from(err: IntakeError) -> Self {
        match err {
            IntakeError::Rejected(rejection) => AppError::AudioRejected {
                code: rejection.code(),
                status: rejection.status(),
                reason: rejection.reason(),
            },
            IntakeError::Conflict => AppError::Conflict("этот файл уже принят".to_owned()),
            IntakeError::Internal => AppError::Internal,
        }
    }
}

impl IntakeError {
    /// Короткое сообщение пользователю бота (для ответа в чат).
    pub fn user_message(&self) -> &'static str {
        match self {
            Self::Rejected(Rejection::TooLarge { .. }) => "Аудио больше 50 МБ — не приму.",
            Self::Rejected(Rejection::TooLong { .. }) => "Аудио длиннее 15 минут — не приму.",
            Self::Rejected(Rejection::UnsupportedType { .. }) => {
                "Такой формат аудио не поддерживаю."
            }
            Self::Conflict => "Это аудио уже принято.",
            Self::Internal => "Не смог принять аудио, попробуйте позже.",
        }
    }
}

/// Загруженный у Telegram файл: путь для скачивания и размер.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFile {
    /// Путь файла для метода `/file/bot<token>/<file_path>`.
    pub path: String,
}

/// Будущее операции у Telegram (трейт объект-безопасен для `Arc<dyn BotFiles>`).
pub type FileFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, IntakeError>> + Send + 'a>>;

/// Доступ к файлам Bot API: `getFile` и скачивание.
///
/// Отдельный трейт — чтобы испытания подставляли заглушку и проверяли, что
/// отказ по лимитам **не** скачивает файл.
pub trait BotFiles: Send + Sync {
    /// `getFile`: вернуть путь скачивания по `file_id`.
    fn get_file(&self, file_id: String) -> FileFuture<'_, RemoteFile>;
    /// Скачать байты файла по пути из `getFile`.
    fn download(&self, file_path: String) -> FileFuture<'_, Vec<u8>>;
}

/// Клиент Bot API для файлов: `getFile` + скачивание, `reqwest`, токен из конфига.
///
/// Логируются только классификация ошибки и код ответа — URL с токеном в лог не
/// попадает (§12 ТЗ).
pub struct BotFileClient {
    http: reqwest::Client,
    base: String,
    token: Secret,
}

impl BotFileClient {
    /// Клиент к проду Bot API.
    pub fn new(token: Secret) -> Self {
        Self::with_base(token, DEFAULT_API_BASE)
    }

    /// Клиент к произвольному адресу (испытания — mock-сервер).
    pub fn with_base(token: Secret, base: impl Into<String>) -> Self {
        Self {
            http: reqwest::Client::new(),
            base: base.into().trim_end_matches('/').to_owned(),
            token,
        }
    }
}

/// Ответ Bot API: `{"ok": true, "result": …}` либо `{"ok": false, …}`.
#[derive(Debug, Deserialize)]
struct ApiEnvelope<T> {
    ok: bool,
    result: Option<T>,
    description: Option<String>,
}

/// Результат `getFile`.
#[derive(Debug, Deserialize)]
struct FileResult {
    file_path: Option<String>,
}

impl BotFiles for BotFileClient {
    fn get_file(&self, file_id: String) -> FileFuture<'_, RemoteFile> {
        Box::pin(async move {
            let url = format!("{}/bot{}/getFile", self.base, self.token.expose());
            let response = self
                .http
                .get(url)
                .query(&[("file_id", file_id.as_str())])
                .send()
                .await
                .map_err(|err| {
                    tracing::error!(kind = transport_kind(&err), "voice: getFile не выполнен");
                    IntakeError::Internal
                })?;

            let status = response.status();
            if !status.is_success() {
                tracing::error!(status = status.as_u16(), "voice: getFile вернул ошибку");
                return Err(IntakeError::Internal);
            }

            let envelope: ApiEnvelope<FileResult> = response.json().await.map_err(|_| {
                tracing::error!("voice: ответ getFile не разбирается");
                IntakeError::Internal
            })?;
            if !envelope.ok {
                tracing::error!(
                    description = envelope.description.as_deref().unwrap_or("без описания"),
                    "voice: getFile вернул ok=false"
                );
                return Err(IntakeError::Internal);
            }

            let path = envelope
                .result
                .and_then(|file| file.file_path)
                .ok_or_else(|| {
                    tracing::error!("voice: в ответе getFile нет file_path");
                    IntakeError::Internal
                })?;
            // Защита от неожиданного пути: скачиваем только относительный путь
            // без обхода каталогов.
            if path.contains("..") || path.starts_with('/') {
                tracing::error!("voice: getFile вернул небезопасный file_path");
                return Err(IntakeError::Internal);
            }
            Ok(RemoteFile { path })
        })
    }

    fn download(&self, file_path: String) -> FileFuture<'_, Vec<u8>> {
        Box::pin(async move {
            let url = format!(
                "{}/file/bot{}/{}",
                self.base,
                self.token.expose(),
                file_path.trim_start_matches('/')
            );
            let response = self.http.get(url).send().await.map_err(|err| {
                tracing::error!(
                    kind = transport_kind(&err),
                    "voice: скачивание файла не выполнено"
                );
                IntakeError::Internal
            })?;

            let status = response.status();
            if !status.is_success() {
                tracing::error!(status = status.as_u16(), "voice: скачивание вернуло ошибку");
                return Err(IntakeError::Internal);
            }
            let bytes = response.bytes().await.map_err(|_| {
                tracing::error!("voice: тело файла не прочитано");
                IntakeError::Internal
            })?;
            Ok(bytes.to_vec())
        })
    }
}

/// Классификация ошибки транспорта без URL (в нём лежит токен бота).
fn transport_kind(err: &reqwest::Error) -> &'static str {
    if err.is_timeout() {
        "таймаут"
    } else if err.is_connect() {
        "нет соединения"
    } else if err.is_decode() {
        "ответ не разбирается"
    } else if err.is_redirect() {
        "перенаправление"
    } else {
        "ошибка транспорта"
    }
}

/// Принять аудио из апдейта Telegram: `getFile` → скачивание → хранилище → БД → очередь.
///
/// Проверки идут первыми: отказ по лимитам не скачивает файл и не пишет ничего.
/// Повторный `file_unique_id` возвращает прежнюю строку без второго объекта и job.
///
/// # Ошибки
/// [`IntakeError::Rejected`] — лимит/тип; [`IntakeError::Internal`] — сбой
/// хранилища, Telegram или БД.
pub async fn accept_bot(
    pool: &PgPool,
    store: &dyn ObjectStore,
    files: &dyn BotFiles,
    user_id: Uuid,
    tg_user_id: i64,
    meta: &AudioMeta,
) -> Result<Accepted, IntakeError> {
    let format = check_limits(meta)?;

    if let Some(existing) = existing_id(pool, user_id, &meta.file_unique_id).await? {
        return Ok(Accepted {
            id: existing,
            object_key: String::new(),
            duplicate: true,
        });
    }

    let file = files.get_file(meta.file_id.clone()).await?;
    let bytes = files.download(file.path).await?;
    if bytes.len() as u64 > MAX_AUDIO_BYTES {
        return Err(Rejection::TooLarge {
            size_bytes: bytes.len() as u64,
        }
        .into());
    }

    persist(
        pool,
        store,
        &UploadInput {
            id: Uuid::new_v4(),
            user_id,
            tg_user_id,
            meta,
            format,
            source: VoiceSource::Bot,
        },
        bytes,
    )
    .await
}

/// Принять аудио, у которого байты уже есть (multipart Mini App).
///
/// # Ошибки
/// [`IntakeError::Rejected`] — лимит/тип; [`IntakeError::Internal`] — сбой
/// хранилища или БД.
pub async fn accept_bytes(
    pool: &PgPool,
    store: &dyn ObjectStore,
    user_id: Uuid,
    tg_user_id: i64,
    meta: &AudioMeta,
    source: VoiceSource,
    bytes: Vec<u8>,
) -> Result<Accepted, IntakeError> {
    let format = check_limits(meta)?;
    if bytes.len() as u64 > MAX_AUDIO_BYTES {
        return Err(Rejection::TooLarge {
            size_bytes: bytes.len() as u64,
        }
        .into());
    }

    if let Some(existing) = existing_id(pool, user_id, &meta.file_unique_id).await? {
        return Ok(Accepted {
            id: existing,
            object_key: String::new(),
            duplicate: true,
        });
    }

    persist(
        pool,
        store,
        &UploadInput {
            id: Uuid::new_v4(),
            user_id,
            tg_user_id,
            meta,
            format,
            source,
        },
        bytes,
    )
    .await
}

/// Данные принятого аудио, общие для [`persist`] и [`insert_upload`].
///
/// Собирает аргументы, чтобы не раздувать список параметров (clippy
/// `too_many_arguments`) — один объект передаётся целиком.
struct UploadInput<'a> {
    id: Uuid,
    user_id: Uuid,
    tg_user_id: i64,
    meta: &'a AudioMeta,
    format: AudioFormat,
    source: VoiceSource,
}

/// Записать объект, строку и задачу (после проверок и проверки повтора).
async fn persist(
    pool: &PgPool,
    store: &dyn ObjectStore,
    input: &UploadInput<'_>,
    bytes: Vec<u8>,
) -> Result<Accepted, IntakeError> {
    let id = input.id;
    let key = object_key(input.user_id, id, input.meta)?;

    store
        .put(key.clone(), bytes, input.format.content_type().to_owned())
        .await?;

    let inserted = insert_upload(pool, input, &key).await?;
    if inserted.is_none() {
        // Гонка: строку с этим file_unique_id создал параллельный приём.
        return match owner_of(pool, &input.meta.file_unique_id).await? {
            Some(owner) if owner == input.user_id => {
                match existing_id(pool, input.user_id, &input.meta.file_unique_id).await? {
                    Some(existing) => Ok(Accepted {
                        id: existing,
                        object_key: String::new(),
                        duplicate: true,
                    }),
                    None => Err(IntakeError::Internal),
                }
            }
            Some(_) => Err(IntakeError::Conflict),
            None => Err(IntakeError::Internal),
        };
    }

    let payload = json!({
        "job_id": input.meta.file_unique_id,
        "upload_id": id.to_string(),
        "object_key": key,
        "mime_type": input.format.content_type(),
        "size_bytes": input.meta.size_bytes,
        "duration_secs": input.meta.duration_secs,
    });
    if let Err(err) = queue::enqueue(pool, VOICE_JOB_KIND, &payload, Utc::now()).await {
        tracing::error!(error = %err, "voice: задача voice.process не поставлена");
        return Err(IntakeError::Internal);
    }

    Ok(Accepted {
        id,
        object_key: key,
        duplicate: false,
    })
}

/// Идентификатор прежнего приёма этого файла этим пользователем.
async fn existing_id(
    pool: &PgPool,
    user_id: Uuid,
    file_unique_id: &str,
) -> Result<Option<Uuid>, IntakeError> {
    let id = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM voice_uploads WHERE file_unique_id = $1 AND user_id = $2",
    )
    .bind(file_unique_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
    .map_err(|err| {
        tracing::error!(error = %err, "voice: чтение voice_uploads не удалось");
        IntakeError::Internal
    })?;
    Ok(id)
}

/// Владелец строки по `file_unique_id` (для разбора гонки).
async fn owner_of(pool: &PgPool, file_unique_id: &str) -> Result<Option<Uuid>, IntakeError> {
    let owner = sqlx::query_scalar::<_, Uuid>(
        "SELECT user_id FROM voice_uploads WHERE file_unique_id = $1",
    )
    .bind(file_unique_id)
    .fetch_optional(pool)
    .await
    .map_err(|err| {
        tracing::error!(error = %err, "voice: чтение владельца voice_uploads не удалось");
        IntakeError::Internal
    })?;
    Ok(owner)
}

/// Вставить строку `voice_uploads`; `None` — конфликт по `file_unique_id`.
async fn insert_upload(
    pool: &PgPool,
    input: &UploadInput<'_>,
    object_key: &str,
) -> Result<Option<Uuid>, IntakeError> {
    let inserted = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO voice_uploads \
           (id, user_id, tg_user_id, object_key, mime_type, size_bytes, duration_secs, file_unique_id, source) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) \
         ON CONFLICT (file_unique_id) DO NOTHING \
         RETURNING id",
    )
    .bind(input.id)
    .bind(input.user_id)
    .bind(input.tg_user_id)
    .bind(object_key)
    .bind(input.format.content_type())
    .bind(input.meta.size_bytes as i64)
    .bind(i32::try_from(input.meta.duration_secs).unwrap_or(i32::MAX))
    .bind(&input.meta.file_unique_id)
    .bind(input.source.as_str())
    .fetch_optional(pool)
    .await
    .map_err(|err| {
        tracing::error!(error = %err, "voice: запись voice_uploads не удалась");
        IntakeError::Internal
    })?;
    Ok(inserted)
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── VoiceSource (карта t_0b96246f, 0.7.18) ─────────────────────────

    #[test]
    fn voice_source_as_str_maps_variants() {
        assert_eq!(VoiceSource::Bot.as_str(), "bot");
        assert_eq!(VoiceSource::MiniApp.as_str(), "miniapp");
    }

    #[test]
    fn voice_source_from_raw_parses_known_values() {
        assert_eq!(VoiceSource::from_raw("bot"), VoiceSource::Bot);
        assert_eq!(VoiceSource::from_raw("miniapp"), VoiceSource::MiniApp);
    }

    #[test]
    fn voice_source_from_raw_falls_back_to_bot_for_unknown() {
        // Неизвестное значение → Bot (превью отправляется) — консервативное
        // поведение: лучше лишний раз прислать уведомление, чем потерять его.
        assert_eq!(VoiceSource::from_raw("unknown"), VoiceSource::Bot);
        assert_eq!(VoiceSource::from_raw(""), VoiceSource::Bot);
        // Регистр и пробелы нормализуются: «MiniApp» и « miniapp » — это MiniApp.
        assert_eq!(VoiceSource::from_raw("MiniApp"), VoiceSource::MiniApp);
        assert_eq!(VoiceSource::from_raw(" miniapp "), VoiceSource::MiniApp);
    }

    fn meta(mime: Option<&str>) -> AudioMeta {
        AudioMeta {
            file_id: "file-id".to_owned(),
            file_unique_id: "unique-id".to_owned(),
            size_bytes: 1024,
            duration_secs: 10,
            mime_type: mime.map(str::to_owned),
            file_name: None,
        }
    }

    #[test]
    fn format_maps_mime_to_extension() {
        assert_eq!(AudioFormat::from_mime("audio/ogg"), Some(AudioFormat::Ogg));
        assert_eq!(
            AudioFormat::from_mime("audio/ogg; codecs=opus"),
            Some(AudioFormat::Ogg),
            "параметры MIME отбрасываются"
        );
        assert_eq!(
            AudioFormat::from_mime("AUDIO/MPEG"),
            Some(AudioFormat::Mp3),
            "регистр не важен"
        );
        assert_eq!(AudioFormat::from_mime("audio/flac"), None);
        assert_eq!(AudioFormat::from_mime("video/mp4"), None);
        for mime in ALLOWED_MIME_TYPES {
            assert!(
                AudioFormat::from_mime(mime).is_some(),
                "белый список {mime} должен разбираться"
            );
        }
    }

    #[test]
    fn limits_reject_before_any_work() {
        let mut big = meta(Some("audio/ogg"));
        big.size_bytes = MAX_AUDIO_BYTES + 1;
        assert_eq!(
            check_limits(&big),
            Err(Rejection::TooLarge {
                size_bytes: MAX_AUDIO_BYTES + 1
            })
        );

        let mut long = meta(Some("audio/ogg"));
        long.duration_secs = MAX_DURATION_SECS + 1;
        assert_eq!(
            check_limits(&long),
            Err(Rejection::TooLong {
                duration_secs: MAX_DURATION_SECS + 1
            })
        );

        assert_eq!(
            check_limits(&meta(Some("text/plain"))),
            Err(Rejection::UnsupportedType {
                mime_type: Some("text/plain".to_owned())
            })
        );
        assert_eq!(
            check_limits(&meta(None)),
            Err(Rejection::UnsupportedType { mime_type: None })
        );

        // Ровно на границе — допустимо.
        let mut edge = meta(Some("audio/wav"));
        edge.size_bytes = MAX_AUDIO_BYTES;
        edge.duration_secs = MAX_DURATION_SECS;
        assert_eq!(check_limits(&edge), Ok(AudioFormat::Wav));
    }

    #[test]
    fn object_key_ignores_file_name_and_uses_mime() {
        let user_id = Uuid::nil();
        let upload_id = Uuid::from_u128(7);

        let mut traversal = meta(Some("audio/ogg"));
        traversal.file_name = Some("../../etc/passwd".to_owned());
        let mut windows = meta(Some("audio/ogg"));
        windows.file_name = Some("..\\..\\x.ogg".to_owned());

        let plain = object_key(user_id, upload_id, &meta(Some("audio/ogg"))).expect("ключ");
        let from_traversal = object_key(user_id, upload_id, &traversal).expect("ключ");
        let from_windows = object_key(user_id, upload_id, &windows).expect("ключ");

        assert_eq!(plain, from_traversal, "file_name не участвует в ключе");
        assert_eq!(plain, from_windows);
        assert_eq!(plain, format!("audio/{user_id}/{upload_id}.ogg"));
        assert!(!plain.contains(".."), "в ключе нет обхода каталогов");
        assert!(!plain.contains("passwd"));
        assert!(!plain.contains("etc"));
    }

    #[test]
    fn error_mapping_is_honest() {
        let err: AppError = IntakeError::Rejected(Rejection::TooLarge { size_bytes: 1 }).into();
        assert_eq!(err.status(), axum::http::StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(err.code(), "audio_too_large");

        let err: AppError =
            IntakeError::Rejected(Rejection::UnsupportedType { mime_type: None }).into();
        assert_eq!(err.status(), axum::http::StatusCode::UNSUPPORTED_MEDIA_TYPE);
        assert_eq!(err.code(), "audio_type_unsupported");

        let err: AppError = IntakeError::Rejected(Rejection::TooLong {
            duration_secs: MAX_DURATION_SECS + 1,
        })
        .into();
        assert_eq!(err.status(), axum::http::StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(err.code(), "audio_too_long");
    }
}
