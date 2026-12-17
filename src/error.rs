//! Единый тип ошибки HTTP-слоя (P0-T5).
//!
//! Наружу отдаётся JSON `{"error": {"code": "...", "message": "..."}}` —
//! без внутренних деталей и трейсбеков. Подробности (текст ошибки БД, драйвера)
//! уходят только в лог через `tracing`.

use std::collections::BTreeMap;
use std::time::Duration;

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::json;

/// Ошибка обработки запроса.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// Запрос не прошёл валидацию.
    #[error("некорректный запрос: {0}")]
    BadRequest(String),
    /// Поля сущности не прошли валидацию: 422 + карта «поле → причина» (P2-T2).
    #[error("поля запроса отклонены валидацией")]
    Validation {
        /// Поля с причинами отказа — уходят клиенту в `error.fields`.
        fields: BTreeMap<String, String>,
    },
    /// Конфликт состояния: например, запрещённый переход статуса задачи (P2-T2).
    #[error("конфликт состояния: {0}")]
    Conflict(String),
    /// Объект не найден.
    #[error("не найдено")]
    NotFound,
    /// Нет валидной аутентификации.
    #[error("не авторизован")]
    Unauthorized,
    /// Превышена квота запросов (P1-T3).
    #[error("слишком много запросов")]
    TooManyRequests {
        /// Когда освободится ближайший слот окна.
        retry_after: Duration,
    },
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
    /// Доступ запрещён: пользователь не давал согласие (403). Тело —
    /// ссылка на политику конфиденциальности (см. §3, AC «403 без согласия»).
    #[error("доступ запрещён")]
    Forbidden(String),
    /// 403 **без** ссылки на политику: запрос отклонён по другой причине
    /// (webhook с неверным `secret_token`, P3-T1). Отдельный вариант нужен,
    /// чтобы `consentUrl` не появлялся там, где согласие ни при чём.
    #[error("запрос отклонён: {0}")]
    Rejected(String),
    /// Доступ только для оператора (P8-T2). Отдельный вариант, а не `Rejected`,
    /// чтобы у клиента был машинный код `admin_only`, а не общее «forbidden»:
    /// по нему Mini App и испытания отличают «не тот пользователь» от «нет
    /// согласия» и от «webhook с чужим секретом».
    #[error("доступ только для администратора")]
    AdminOnly,
    /// Тело запроса не читается или не разбирается (400). Отличается от
    /// `Validation` (422, поля формы) и от `BadRequest`: это про сам запрос,
    /// а не про его содержимое (webhook, P3-T1).
    #[error("некорректное тело запроса: {0}")]
    Malformed(String),
    /// Тело запроса в неподдерживаемом формате (P2-T2c): у маршрутов с
    /// JSON-телом пришёл чужой `Content-Type` → 415. Отдельный вариант, а не
    /// `Malformed`, чтобы клиент видел машинный код `unsupported_media_type`,
    /// а не «тело не разбирается»: причина у отказов разная.
    #[error("неподдерживаемый формат тела запроса: {0}")]
    UnsupportedMediaType(String),
    /// Аудио не принято приёмником (P4-T2): превышен размер/длительность или
    /// недопустимый тип. Код и статус задаёт приёмник, чтобы клиент получил
    /// машинную причину (`audio_too_large`, `audio_too_long`,
    /// `audio_type_unsupported`), а не общее «bad_request».
    #[error("аудио не принято: {code}")]
    AudioRejected {
        /// Машинный код причины — уходит клиенту как `error.code`.
        code: &'static str,
        /// HTTP-статус причины (413/415/422).
        status: StatusCode,
        /// Описание для лога; клиенту не отдаётся.
        reason: String,
    },
}

impl AppError {
    /// HTTP-код ответа.
    pub fn status(&self) -> StatusCode {
        match self {
            Self::BadRequest(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Validation { .. } => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Conflict(_) => StatusCode::CONFLICT,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::TooManyRequests { .. } => StatusCode::TOO_MANY_REQUESTS,
            Self::NotReady(_) => StatusCode::SERVICE_UNAVAILABLE,
            Self::Database(_) | Self::Cache(_) | Self::Internal => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
            Self::Forbidden(_) => StatusCode::FORBIDDEN,
            Self::Rejected(_) => StatusCode::FORBIDDEN,
            Self::AdminOnly => StatusCode::FORBIDDEN,
            Self::Malformed(_) => StatusCode::BAD_REQUEST,
            Self::UnsupportedMediaType(_) => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Self::AudioRejected { status, .. } => *status,
        }
    }

    /// Машиночитаемый код для клиента.
    pub fn code(&self) -> &'static str {
        match self {
            Self::BadRequest(_) => "bad_request",
            Self::Validation { .. } => "validation_failed",
            Self::Conflict(_) => "conflict",
            Self::NotFound => "not_found",
            Self::Unauthorized => "unauthorized",
            Self::TooManyRequests { .. } => "too_many_requests",
            Self::NotReady(_) => "not_ready",
            Self::Database(_) => "database_error",
            Self::Cache(_) => "cache_error",
            Self::Internal => "internal_error",
            Self::Forbidden(_) => "forbidden",
            Self::Rejected(_) => "forbidden",
            Self::AdminOnly => "admin_only",
            Self::Malformed(_) => "malformed_body",
            Self::UnsupportedMediaType(_) => "unsupported_media_type",
            Self::AudioRejected { code, .. } => code,
        }
    }

    /// Публичное сообщение: без внутренних деталей и секретов.
    fn public_message(&self) -> &'static str {
        match self {
            Self::BadRequest(_) => "запрос отклонён валидацией",
            Self::Validation { .. } => "поля запроса отклонены валидацией",
            Self::Conflict(_) => "конфликт состояния",
            Self::NotFound => "объект не найден",
            Self::Unauthorized => "требуется аутентификация",
            Self::TooManyRequests { .. } => "превышен лимит запросов",
            Self::NotReady(_) => "сервис временно не готов",
            Self::Forbidden(_) => "требуется согласие на обработку данных",
            Self::Rejected(_) => "доступ запрещён",
            Self::AdminOnly => "доступ только для оператора",
            Self::Malformed(_) => "некорректное тело запроса",
            Self::UnsupportedMediaType(_) => "тело запроса должно быть в формате JSON",
            Self::AudioRejected { .. } => "аудио не принято: превышен лимит или недопустимый тип",
            Self::Database(_) | Self::Cache(_) | Self::Internal => "внутренняя ошибка сервиса",
        }
    }

    /// Детали — только в лог.
    fn log(&self) {
        match self {
            Self::Database(err) => tracing::error!(error = %err, "ошибка базы данных"),
            Self::Cache(err) => tracing::error!(error = %err, "ошибка кеша"),
            Self::Validation { fields } => {
                // Имена полей — можно, значения и причины (текст пользователя) — нет.
                tracing::warn!(
                    fields = fields.len(),
                    field_names = ?fields.keys().collect::<Vec<_>>(),
                    "запрос отклонён валидацией полей"
                );
            }
            Self::Conflict(reason) => tracing::warn!(reason, "конфликт состояния"),
            Self::Rejected(reason) => tracing::warn!(reason, "запрос отклонён"),
            Self::Malformed(reason) => tracing::warn!(reason, "тело запроса не принято"),
            Self::UnsupportedMediaType(reason) => {
                tracing::warn!(reason, "тело запроса: неподдерживаемый Content-Type")
            }
            Self::TooManyRequests { retry_after } => tracing::warn!(
                retry_after_secs = retry_after_secs(*retry_after),
                "превышен лимит запросов"
            ),
            Self::NotReady(reason) => tracing::warn!(reason, "сервис не готов"),
            Self::AudioRejected { code, reason, .. } => {
                tracing::warn!(code, reason = %reason, "аудио не принято приёмником")
            }
            Self::Internal => tracing::error!("внутренняя ошибка без деталей"),
            other => tracing::warn!(error = %other, "запрос отклонён"),
        }
    }

    /// Ссылка на политику конфиденциальности в 403-ответе.
    ///
    /// Публичные 403 содержат ссылку на политику (AC «403 без согласия»,
    /// шаг 3 карточки). Для всех остальных вариантов — `None`.
    pub fn consent_url(&self) -> Option<&'static str> {
        match self {
            Self::Forbidden(_) => Some("/privacy-policy"),
            _ => None,
        }
    }

    /// `Retry-After` для ответа с превышенной квотой.
    fn retry_after_header(&self) -> Option<HeaderValue> {
        let Self::TooManyRequests { retry_after } = self else {
            return None;
        };
        HeaderValue::from_str(&retry_after_secs(*retry_after).to_string()).ok()
    }
}

/// `Retry-After` в секундах: округление вверх, минимум одна секунда.
fn retry_after_secs(retry_after: Duration) -> u64 {
    retry_after.as_millis().div_ceil(1000).max(1) as u64
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        self.log();
        let mut object = json!({
            "error": {
                "code": self.code(),
                "message": self.public_message(),
            }
        });
        if let Self::Validation { fields } = &self {
            object["error"]["fields"] = json!(fields);
        }
        if let Self::BadRequest(reason) = &self {
            // ТЗ §2.3: 400/422 — текст ошибки из details (422 — File-поля
            // скриншота, причины валидации тела).
            object["error"]["details"] = json!(reason);
        }
        if let Some(url) = self.consent_url() {
            object["error"]["consentUrl"] = json!(url);
        }
        let body = Json(object);
        let mut response = (self.status(), body).into_response();
        if let Some(value) = self.retry_after_header() {
            response.headers_mut().insert(header::RETRY_AFTER, value);
        }
        response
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

    #[test]
    fn validation_carries_field_details_and_422() {
        let err = AppError::Validation {
            fields: BTreeMap::from([("title".to_owned(), "короткий".to_owned())]),
        };
        assert_eq!(err.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(err.code(), "validation_failed");
        // Причина поля не попадает ни в Display, ни в публичное сообщение:
        // наружу она уходит только структурой `error.fields`.
        assert!(!format!("{err}").contains("короткий"));
        assert!(!err.public_message().contains("короткий"));
    }

    #[test]
    fn conflict_maps_to_409_without_details() {
        let err = AppError::Conflict("недопустимый переход статуса: doing → backlog".to_owned());
        assert_eq!(err.status(), StatusCode::CONFLICT);
        assert_eq!(err.code(), "conflict");
        assert!(
            !err.public_message().contains("doing"),
            "внутреннее состояние наружу не уходит"
        );
    }

    #[test]
    fn rejected_is_403_without_policy_link() {
        let response =
            AppError::Rejected("неверный secret_token webhook".to_owned()).into_response();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(AppError::Rejected("x".to_owned()).code(), "forbidden");
        assert!(
            AppError::Rejected("x".to_owned()).consent_url().is_none(),
            "ссылка на политику — только у 403 без согласия"
        );
        assert_eq!(
            AppError::Malformed("тело не разбирается".to_owned()).status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(AppError::Malformed("x".to_owned()).code(), "malformed_body");
    }

    #[test]
    fn too_many_requests_maps_to_429_with_retry_after() {
        let response = AppError::TooManyRequests {
            retry_after: Duration::from_millis(1_500),
        }
        .into_response();

        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(
            response
                .headers()
                .get(header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok()),
            Some("2"),
            "Retry-After округляется вверх до целых секунд"
        );
    }

    #[test]
    fn other_errors_have_no_retry_after() {
        let response = AppError::Unauthorized.into_response();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert!(response.headers().get(header::RETRY_AFTER).is_none());
    }
}
