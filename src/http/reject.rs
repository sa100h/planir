//! P2-T2c · единая обёртка отказов разбора тела запроса.
//!
//! axum разбирает тело сам и на некорректный JSON или отсутствующее поле отдаёт
//! **своим** текстом (`JsonRejection`: 400/415/422 с «Failed to deserialize…»),
//! мимо общей обёртки `{"error":{"code","message"}}`, которую разбирают Mini App
//! (`web/src/api.js`) и бот. Экстрактор [`JsonBody`] — замена `axum::Json` в
//! маршрутах: отказ axum переводится в [`AppError`], поэтому у всех маршрутов с
//! телом один контракт ошибки:
//!
//! | Что пришло | Статус | `error.code` |
//! |---|---|---|
//! | невалидный JSON | 400 | `malformed_body` |
//! | несоответствие схеме (нет `title`/`status`, тип поля) | 422 | `bad_request` |
//! | чужой `Content-Type` (не `application/json`) | 415 | `unsupported_media_type` |
//! | тело не прочитано до конца (chunked, без известной длины) | 400 | `malformed_body` |
//!
//! Тот же контракт — у [`MultipartBody`] (загрузка голоса, `POST /api/v1/voice`):
//! отказ экстрактора `Multipart` (чужой `Content-Type` или нет `boundary`) даёт
//! 415 `unsupported_media_type` — раньше он уходил клиенту текстом axum
//! «Invalid `boundary` …» со статусом 400.
//!
//! **Известное ограничение:** тело, у которого `Content-Length` больше лимита
//! (128 КБ), отбивает `RequestBodyLimitLayer` (`src/http/mod.rs`) своим текстовым
//! 413 **до** экстрактора — до `map_rejection` дело не доходит, структурного
//! `error.code` такой ответ не получает. В обёртку попадает только тело без
//! известной длины (chunked), там работает ветка `BytesRejection` → 400
//! `malformed_body`.
//!
//! Успешные ответы и доменные коды не меняются: обёртка стоит только на входе.

use axum::extract::multipart::{Multipart, MultipartRejection};
use axum::extract::rejection::JsonRejection;
use axum::extract::{FromRequest, Request};

use crate::error::AppError;

/// JSON-тело запроса под общим контрактом ошибок.
///
/// Использование то же, что у `axum::Json`, но отказ разбора приходит
/// [`AppError`], а не текстом axum:
/// `Json(body): JsonBody<CreateTaskRequest>`.
#[derive(Debug, Clone, Copy, Default)]
pub struct JsonBody<T>(pub T);

impl<S, T> FromRequest<S> for JsonBody<T>
where
    axum::Json<T>: FromRequest<S, Rejection = JsonRejection>,
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match axum::Json::<T>::from_request(req, state).await {
            Ok(axum::Json(value)) => Ok(Self(value)),
            Err(rejection) => Err(map_rejection(rejection)),
        }
    }
}

/// Multipart-тело запроса под тем же контрактом ошибок.
///
/// Замена `axum::extract::Multipart` в обработчиках загрузки:
/// `MultipartBody(multipart): MultipartBody`.
#[derive(Debug)]
pub struct MultipartBody(pub Multipart);

impl<S> FromRequest<S> for MultipartBody
where
    S: Send + Sync,
{
    type Rejection = AppError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Multipart::from_request(req, state).await {
            Ok(multipart) => Ok(Self(multipart)),
            Err(rejection) => Err(map_multipart_rejection(rejection)),
        }
    }
}

/// Отказ экстрактора `Multipart` → доменная ошибка.
///
/// axum 0.8 не различает «чужой `Content-Type`» и «`multipart/form-data` без
/// `boundary`»: оба случая — один вариант `InvalidBoundary` (у него был текст
/// «Invalid `boundary` for `multipart/form-data` request» и статус 400). Оба
/// означают одно: формат тела не тот, который ждёт маршрут, поэтому 415.
fn map_multipart_rejection(rejection: MultipartRejection) -> AppError {
    match rejection {
        MultipartRejection::InvalidBoundary(rejection) => {
            AppError::UnsupportedMediaType(rejection.body_text())
        }
        // Вариантов в axum 0.8 больше нет, но тип помечен `non_exhaustive`.
        other => AppError::Malformed(other.body_text()),
    }
}

/// Отказ axum → доменная ошибка.
///
/// Текст отказа уходит только в лог: `Malformed` и `BadRequest` отдают клиенту
/// фиксированное сообщение, внутренние детали (путь в JSON, ожидаемый тип) наружу
/// не попадают — как и у остальных доменных ошибок.
fn map_rejection(rejection: JsonRejection) -> AppError {
    match rejection {
        // Схема не сошлась: нет обязательного поля, поле не того типа.
        JsonRejection::JsonDataError(err) => AppError::BadRequest(err.body_text()),
        JsonRejection::MissingJsonContentType(err) => {
            AppError::UnsupportedMediaType(err.body_text())
        }
        // JSON не разбирается целиком.
        JsonRejection::JsonSyntaxError(err) => AppError::Malformed(err.body_text()),
        // Тело не дочитано: обрыв, превышен лимит.
        JsonRejection::BytesRejection(err) => AppError::Malformed(err.body_text()),
        // Новые варианты `JsonRejection` (тип помечен `non_exhaustive`).
        other => AppError::Malformed(other.body_text()),
    }
}
