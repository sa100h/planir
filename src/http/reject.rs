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
//! | тело не прочитано (обрыв связи, лимит размера) | 400 | `malformed_body` |
//!
//! Успешные ответы и доменные коды не меняются: обёртка стоит только на входе.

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
