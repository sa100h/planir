//! Обработка `/api/v1/me` (P1-T2 · users-me-api).
//!
//! Конечные точки:
//! - `GET /api/v1/me` — профиль и настройки (AC «GET /me — маршрут»).
//! - `PUT /api/v1/me` — обновление профиля/настроек (AC «PUT /me — маршрут`).
//! - `DELETE /api/v1/me` — удаление аккаунта (AC «Удаление аккаунта»).
//!
//! Токен верифицируется через `AuthUser` из `src/auth/extractor.rs`, поэтому
//! конечные точки работоспособны только с `Authorization: Bearer`.
//!
//! Все три точки живут под общим `/api/v1/me` (см. `API_VERSION` в `users`),
//! различаются методом. `AuthUser` уже проверяет `initData`, так что
//! отсутствие токена/просроченная подпись дают `401` (см. AC «GET /me»).

use axum::{
    extract::State,
    extract::Path,
    http::StatusCode,
    response::IntoResponse,
};
use plannir::auth::AuthUser;
use plannir::state::AppState;
use plannir::users::ProfileService;
use plannir::users::SqlxUsersRepo;
use plannir::users::UpdateProfile;
use serde_json::{json, Value};

/// Простой JSON-response: тело и статус.
#[derive(Debug, Clone)]
struct MeResponse {
    status: StatusCode,
    body: Value,
}

impl IntoResponse for MeResponse {
    fn into_response(self) -> axum::response::Response {
        use axum::Json;
        let body = Json(self.body);
        (self.status, body).into_response()
    }
}

/// Собрать тело ответа `/me` из записи (общее для GET и PUT).
fn me_body(record: &plannir::users::UserRecord) -> Value {
    json!({
        "id": record.id.to_string(),
        "tg_user_id": record.tg_user_id,
        "first_name": record.first_name,
        "language": record.language,
        "consent_at": record.consent_at.map(|t| t.to_rfc3339()),
        "notify_enabled": record.notify_enabled,
        "reminder_offset_min": record.reminder_offset_min,
        "created_at": record.created_at.to_rfc3339(),
        "updated_at": record.updated_at.to_rfc3339(),
    })
}

/// GET /api/v1/me — профиль и настройки пользователя.
///
/// Возвращает `200` с профилем, `401`, если токен отсутствует/недействителен,
/// `403`, если пользователь ещё не согласовал обработку данных
/// (AC «403 без согласия»). При первом заходе запись создаётся (bootstrap).
pub async fn get_me(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
) -> Result<MeResponse, plannir::error::AppError> {
    let profile_service = ProfileService::new(SqlxUsersRepo::new(state.pool().clone()));
    let user = profile_service.me_for_user(&auth).await?;
    Ok(MeResponse {
        status: StatusCode::OK,
        body: me_body(&user),
    })
}

/// PUT /api/v1/me — обновление профиля/настроек.
///
/// Тело запроса (`PUT /me`) должно содержать только изменяемые поля:
/// `first_name`, `language`, `reminder_offset_min`, `notify_enabled`.
///
/// Возвращает `200` с обновлённым профилем, `401`, `403`, `422` (ошибки
/// валидации, напр. выход смещения за пределы `0..=10080`).
pub async fn put_me(
    State(state): State<AppState>,
    AuthUser(auth): AuthUser,
    Json(body): Json<UpdateProfile>,
) -> Result<MeResponse, plannir::error::AppError> {
    let profile_service = ProfileService::new(SqlxUsersRepo::new(state.pool().clone()));

    // Синхронизируем стойку: при PUT должно быть согласие.
    let current = profile_service.find_or_boot(auth.id).await?;
    if current.consent_at.is_none() {
        return Err(plannir::error::AppError::Forbidden(
            "Нужно согласие на обработке данных".to_string(),
        ));
    }

    // Валидация смещения напоминания (AC «Дефолтые напоминания»).
    let reminder_offset_min = plannir::users::validate_offset(
        body.reminder_offset_min.map(|m| m as i32),
    )?;

    let updated = profile_service.update_profile(
        &auth.id,
        body.first_name,
        body.language,
        Some(reminder_offset_min),
        body.notify_enabled,
        current.consent_at,
    ).await?;

    Ok(MeResponse {
        status: StatusCode::OK,
        body: me_body(&updated),
    })
}

/// DELETE /api/v1/me — удаление аккаунта (AC «Удаление аккаунта»).
///
/// Возвращает `204 No Content`, если пользователь найден и удалён, `404`,
/// если пользователь не найден, и `401` при отсутствии валидного токена.
pub async fn delete_me(
    State(state): State<AppState>,
    Path(id): Path<uuid::Uuid>,
) -> Result<impl IntoResponse, impl IntoResponse> {
    let profile_service = ProfileService::new(SqlxUsersRepo::new(state.pool().clone()));
    let deleted = profile_service.delete(&id).await?;
    if !deleted {
        return Err(plannir::error::AppError::NotFound);
    }
    Ok(StatusCode::NO_CONTENT)
}
