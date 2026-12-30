//! P4-T2 · `POST /api/v1/voice` — приём аудио из Mini App (multipart).
//!
//! Контракт:
//! - поле `file` — байты аудио (обязательно);
//! - `duration` — длительность в секундах (для лимита ≤ 15 мин);
//! - `mimeType` — MIME; если не задан, берётся `Content-Type` части `file`;
//! - `fileUniqueId` — ключ идемпотентности; если не задан, выводится из
//!   содержимого (sha256), чтобы повторная загрузка тех же байтов не создавала
//!   второй объект;
//! - `fileName` — принимается, но **в путь объекта не попадает**;
//! - `source` — источник загрузки; `'miniapp'` (Mini App) или `'bot'` (по
//!   умолчанию). `'miniapp'` — подтверждение живёт только в Mini App, превью
//!   подтверждения в Telegram **не** отправляется (0.7.18, карта t_0b96246f).
//!
//! Порядок: авторизация ([`AuthUser`], 401 до чтения тела) → разбор multipart →
//! проверки лимитов (4xx **до** обращения к БД) → приватное хранилище → строка
//! `voice_uploads` → задача `voice.process`. Ответ — только идентификатор.
//!
//! Размер тела ограничен [`crate::http::VOICE_BODY_LIMIT_BYTES`] на уровне
//! роутера (`src/http/mod.rs`), отдельно от общего лимита каркаса.

use axum::extract::State;
use axum::extract::multipart::Multipart;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use serde::Serialize;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::AppError;
use crate::http::reject::MultipartBody;
use crate::state::AppState;
use crate::users::repo as users_repo;
use crate::voice::intake::{self, AudioMeta, VoiceSource};

/// Группа маршрутов приёма аудио.
pub fn router() -> Router<AppState> {
    Router::new().route("/api/v1/voice", post(upload))
}

/// Ответ `POST /api/v1/voice`: **только** идентификатор принятого аудио.
///
/// Ни ключа объекта, ни публичной ссылки: объект приватный, ссылок на него нет.
#[derive(Debug, Serialize)]
pub struct UploadResponse {
    /// Идентификатор строки `voice_uploads`.
    pub id: Uuid,
}

/// `POST /api/v1/voice` — принять аудио.
///
/// # Ошибки
/// - `AppError::Unauthorized` — нет валидного `initData` (401);
/// - `AppError::NotReady` — объектное хранилище не сконфигурировано (503);
/// - `AppError::AudioRejected` — размер/длительность/тип (413/415/422) без
///   записи в БД и хранилище;
/// - `AppError::Malformed` — multipart не читается (400);
/// - `AppError::Database` / `AppError::Internal` — сбой БД/хранилища.
async fn upload(
    State(state): State<AppState>,
    user: AuthUser,
    MultipartBody(multipart): MultipartBody,
) -> Result<(StatusCode, Json<UploadResponse>), AppError> {
    let Some(store) = state.storage().cloned() else {
        tracing::error!("voice: объектное хранилище не сконфигурировано");
        return Err(AppError::NotReady("объектное хранилище не настроено"));
    };

    let (meta, source, bytes) = read_multipart(multipart).await?;

    // Проверки до БД и хранилища: отказ не оставляет следов.
    if let Err(rejection) = intake::check_limits(&meta) {
        return Err(AppError::AudioRejected {
            code: rejection.code(),
            status: rejection.status(),
            reason: rejection.reason(),
        });
    }

    let profile = users_repo::ensure_user(state.pool(), user.id).await?;
    let accepted = intake::accept_bytes(
        state.pool(),
        store.as_ref(),
        profile.id,
        user.id,
        &meta,
        source,
        bytes,
    )
    .await?;

    Ok((
        StatusCode::CREATED,
        Json(UploadResponse { id: accepted.id }),
    ))
}

/// Разобрать multipart в метаданные, источник и байты.
///
/// Имя файла из запроса сохраняется в метаданные, но в ключ объекта не идёт.
/// Поле `source` (`'miniapp'` / `'bot'`, по умолчанию `'bot'`) определяет,
/// нужно ли слать превью подтверждения в Telegram (карта t_0b96246f).
async fn read_multipart(
    mut multipart: Multipart,
) -> Result<(AudioMeta, VoiceSource, Vec<u8>), AppError> {
    let mut bytes: Option<Vec<u8>> = None;
    let mut part_mime: Option<String> = None;
    let mut field_mime: Option<String> = None;
    let mut duration_secs: u32 = 0;
    let mut file_unique_id: Option<String> = None;
    let mut file_name: Option<String> = None;
    let mut source = VoiceSource::Bot;

    while let Some(field) = multipart.next_field().await.map_err(|err| {
        tracing::warn!(error = %err, "voice: multipart не читается");
        AppError::Malformed("multipart не читается".to_owned())
    })? {
        let name = field.name().unwrap_or_default().to_owned();
        match name.as_str() {
            "file" => {
                part_mime = field.content_type().map(str::to_owned);
                file_name = field.file_name().map(str::to_owned);
                let body = field.bytes().await.map_err(|err| {
                    tracing::warn!(error = %err, "voice: файл не прочитан из multipart");
                    AppError::Malformed("файл не прочитан".to_owned())
                })?;
                bytes = Some(body.to_vec());
            }
            "duration" => {
                duration_secs = field
                    .text()
                    .await
                    .ok()
                    .and_then(|raw| raw.trim().parse::<u32>().ok())
                    .unwrap_or_default();
            }
            "mimeType" | "mime_type" => {
                field_mime = field.text().await.ok().filter(|mime| !mime.is_empty());
            }
            "fileUniqueId" | "file_unique_id" => {
                file_unique_id = field.text().await.ok().filter(|id| !id.is_empty());
            }
            "fileName" | "file_name" => {
                file_name = field.text().await.ok().filter(|name| !name.is_empty());
            }
            "source" => {
                source = field
                    .text()
                    .await
                    .ok()
                    .as_deref()
                    .map(VoiceSource::from_raw)
                    .unwrap_or(VoiceSource::Bot);
            }
            _ => {
                // Прочие поля отбрасываем целиком.
                let _ = field.bytes().await;
            }
        }
    }

    let Some(bytes) = bytes else {
        return Err(AppError::Malformed("в запросе нет поля file".to_owned()));
    };

    let mime_type = field_mime.or(part_mime);
    let file_unique_id = file_unique_id.unwrap_or_else(|| content_unique_id(&bytes));

    Ok((
        AudioMeta {
            file_id: String::new(),
            file_unique_id,
            size_bytes: bytes.len() as u64,
            duration_secs,
            mime_type,
            file_name,
        },
        source,
        bytes,
    ))
}

/// Ключ идемпотентности по содержимому: та же запись → тот же ключ.
fn content_unique_id(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("sha256:{:x}", hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn response_carries_only_the_identifier() {
        let value = serde_json::to_value(UploadResponse {
            id: Uuid::from_u128(1),
        })
        .expect("сериализация ответа");
        let object = value.as_object().expect("ответ — объект");
        assert_eq!(object.len(), 1, "в ответе ровно одно поле: {value}");
        assert!(object.contains_key("id"), "поле id есть: {value}");
        assert!(
            !value.to_string().contains("http"),
            "в ответе нет ссылок на объект: {value}"
        );
    }

    #[test]
    fn content_hash_is_stable_and_distinct() {
        assert_eq!(content_unique_id(b"audio"), content_unique_id(b"audio"));
        assert_ne!(content_unique_id(b"audio"), content_unique_id(b"audiO"));
        assert!(content_unique_id(b"audio").starts_with("sha256:"));
    }

    #[test]
    fn size_limit_constant_matches_requirement() {
        assert_eq!(intake::MAX_AUDIO_BYTES, 50 * 1024 * 1024);
    }
}
