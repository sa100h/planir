//! Единый тип ошибки HTTP-слоя (P0-T5).
//!
//! Наружу отдаётся JSON `{"error": {"code": "...", "message": "..."}}` —
//! без внутренних деталей и трейсбеков. Подробности (текст ошибки БД, драйвера)
//! уходят только в лог через `tracing`.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

/// Ошибка обработки запроса.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// Запрос не прошёл валидацию.
    #[error("некорректный запрос: {0}")]
    BadRequest(String),
    /// Объект не найден.
    #[error("не найдено")]
    NotFound,
    /// Нет валидной аутентификации.
    #[error("не авторизован")]
    Unauthorized,
    /// Зависимость недоступна — сервис не готов.
    #[error("сервис не готов: {0}")]
    NotReady(&'static str),
    /// Ошибка базы данных.
    #[error("ошибка базы данных")]
    Database(#[from] sqlx::Error),
    /// Ошибка Redis.
    #[error("ошибка кеша")]
    Cache(#[from] redis::RedisError),
    /// Внутренняя ошибка без публичных деталей.
    #[error("внутренняя ошибка")]
    Internal,
}

impl AppError {
    /// HTTP-код ответа.
    pub fn status(&self) -> StatusCode {
        match self {
            Self::BadRequest(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::NotReady(_) => StatusCode::SERVICE_UNAVAILABLE,
            Self::Database(_) | Self::Cache(_) | Self::Internal => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        }
    }

    /// Машиночитаемый код для клиента.
    pub fn code(&self) -> &'static str {
        match self {
            Self::BadRequest(_) => "bad_request",
            Self::NotFound => "not_found",
            Self::Unauthorized => "unauthorized",
            Self::NotReady(_) => "not_ready",
            Self::Database(_) => "database_error",
            Self::Cache(_) => "cache_error",
            Self::Internal => "internal_error",
        }
    }

    /// Публичное сообщение: без внутренних деталей и секретов.
    fn public_message(&self) -> &'static str {
        match self {
            Self::BadRequest(_) => "запрос отклонён валидацией",
            Self::NotFound => "объект не найден",
            Self::Unauthorized => "требуется аутентификация",
            Self::NotReady(_) => "сервис временно не готов",
            Self::Database(_) | Self::Cache(_) | Self::Internal => "внутренняя ошибка сервиса",
        }
    }

    /// Детали — только в лог.
    fn log(&self) {
        match self {
            Self::Database(err) => tracing::error!(error = %err, "ошибка базы данных"),
            Self::Cache(err) => tracing::error!(error = %err, "ошибка кеша"),
            Self::NotReady(reason) => tracing::warn!(reason, "сервис не готов"),
            Self::Internal => tracing::error!("внутренняя ошибка без деталей"),
            other => tracing::warn!(error = %other, "запрос отклонён"),
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        self.log();
        let body = Json(json!({
            "error": {
                "code": self.code(),
                "message": self.public_message(),
            }
        }));
        (self.status(), body).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn internal_errors_do_not_expose_details() {
        let err = AppError::Database(sqlx::Error::RowNotFound);
        assert_eq!(err.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(err.code(), "database_error");
        assert_eq!(err.public_message(), "внутренняя ошибка сервиса");
        assert!(!err.public_message().contains("RowNotFound"));
    }

    #[test]
    fn not_ready_maps_to_503() {
        let err = AppError::NotReady("redis: таймаут");
        assert_eq!(err.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(err.code(), "not_ready");
    }

    #[test]
    fn bad_request_maps_to_422() {
        let err = AppError::BadRequest("date".to_owned());
        assert_eq!(err.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(err.code(), "bad_request");
    }
}
