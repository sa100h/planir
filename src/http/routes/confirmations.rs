//! P4-T5 · маршруты подтверждения голосовой задачи для Mini App.
//!
//! - `GET  /api/v1/voice/jobs/{job_id}` — состояние разбора: `pending`
//!   (очередь), `running`, `done`, `failed` плюс живое подтверждение
//!   (`pendingId` и поля), если оно ещё не истекло;
//! - `POST /api/v1/confirmations/{id}/confirm` — подтвердить: создать задачу и
//!   (при активном календаре) поставить `calendar.sync`. Повторный вызов —
//!   та же задача, `created: false`, второго `INSERT` нет;
//! - `POST /api/v1/confirmations/{id}/fields` — правка: `{text}` — новая
//!   формулировка, поля пересчитываются; не больше
//!   [`crate::voice::confirm::MAX_EDIT_ATTEMPTS`] раз, дальше 409.
//!
//! Правила подтверждения живут в [`crate::voice::confirm`] и общие с кнопками
//! бота (P4-T5, шаг 3): Mini App и Telegram не могут разойтись в поведении.
//! Владелец подтверждения проверяется по `user_id` из `AuthUser` и строке в
//! `pending_confirms` — идентификатор из пути права не даёт. Чужое и
//! несуществующее неразличимы (404): перебором идентификаторов нельзя узнать
//! о существовании чужих подтверждений.
//!
//! Логи: идентификаторы и коды, без транскриптов и текста фраз.

use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::routing::{get, post};
use serde::{Deserialize, Serialize};
use sqlx::Row as _;
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::AppError;
use crate::http::reject::JsonBody;
use crate::state::AppState;
use crate::users::repo as users_repo;
use crate::voice::confirm::{self, ConfirmOutcome, EditOutcome};

/// Группа маршрутов подтверждения.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/voice/jobs/{job_id}", get(job_state))
        .route("/api/v1/confirmations/{id}/confirm", post(confirm_task))
        .route("/api/v1/confirmations/{id}/fields", post(update_fields))
}

/// Состояние разбора голосового для `GET /api/v1/voice/jobs/{job_id}`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobStateResponse {
    /// Идентификатор сообщения/загрузки, по которому спросили.
    pub job_id: String,
    /// `pending` | `running` | `done` | `failed`; `unknown` — задачи ещё нет.
    pub status: String,
    /// Последняя ошибка задачи, если была.
    pub error: Option<String>,
    /// Живое подтверждение, если срок не истёк.
    pub pending_id: Option<Uuid>,
    /// Поля задачи из подтверждения (`title`, `dueAt`, `priority`, `tags`, …).
    pub fields: Option<serde_json::Value>,
}

/// Итог подтверждения для `POST /api/v1/confirmations/{id}/confirm`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmResponse {
    /// Идентификатор задачи — той же при повторном вызове.
    pub task_id: Uuid,
    /// Создана ли задача именно этим запросом.
    pub created: bool,
    /// Поставлена ли синхронизация календаря.
    pub calendar_sync: bool,
}

/// Тело `POST /api/v1/confirmations/{id}/fields`.
#[derive(Debug, Deserialize)]
pub struct FieldsUpdate {
    /// Новая формулировка задачи (её разберёт извлекатель полей).
    pub text: String,
}

/// Итог правки для `POST /api/v1/confirmations/{id}/fields`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldsResponse {
    /// Номер потраченной попытки (1 — первая правка).
    pub attempt: i32,
    /// Сколько попыток всего разрешено.
    pub limit: i32,
    /// Заголовок после пересчёта.
    pub title: String,
    /// Обновлённые поля подтверждения.
    pub fields: serde_json::Value,
}

/// `GET /api/v1/voice/jobs/{job_id}` — состояние разбора.
///
/// # Ошибки
/// - `AppError::Unauthorized` — нет валидного `initData` (401);
/// - `AppError::Forbidden` — согласие не дано (403);
/// - `AppError::NotFound` — загрузки с таким `job_id` у пользователя нет (404);
/// - `AppError::Database` — сбой БД.
async fn job_state(
    State(state): State<AppState>,
    user: AuthUser,
    Path(job_id): Path<String>,
) -> Result<Json<JobStateResponse>, AppError> {
    let profile = users_repo::ensure_user(state.pool(), user.id).await?;
    require_consent(&profile)?;

    // Загрузку ищем двумя ключами: `file_unique_id` (путь бота) и `id` — именно
    // идентификатор строки возвращает `POST /api/v1/voice`, и другого значения
    // Mini App не знает. Без второй ветки опрос состояния всегда отвечал 404 на
    // собственный идентификатор загрузки (найдено живой проверкой карты P7-T3).
    let upload = sqlx::query(
        "SELECT id, file_unique_id FROM voice_uploads \
         WHERE user_id = $2 AND (file_unique_id = $1 OR id::text = $1) \
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(&job_id)
    .bind(profile.id)
    .fetch_optional(state.pool())
    .await?;
    let Some(upload) = upload else {
        tracing::debug!(tg_user_id = user.id, "confirmations: загрузка не найдена");
        return Err(AppError::NotFound);
    };
    let upload_id: Uuid = upload.try_get("id")?;
    // Ключ задачи `voice.process` — `file_unique_id` из `voice_uploads`
    // (`uidemp` очереди), а не то, чем спросили состояние.
    let upload_key: String = upload.try_get("file_unique_id")?;

    let job = sqlx::query(
        "SELECT status, last_error FROM jobs \
         WHERE kind = 'voice.process' AND payload->>'job_id' = $1 \
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(&upload_key)
    .fetch_optional(state.pool())
    .await?;
    let (status, error) = match job {
        Some(row) => (
            row.try_get::<String, _>("status")?,
            row.try_get::<Option<String>, _>("last_error")?,
        ),
        None => ("unknown".to_owned(), None),
    };

    let pending = sqlx::query(
        "SELECT id, payload FROM pending_confirms \
         WHERE user_id = $1 AND payload->>'upload_id' = $2 AND expires_at > now() \
         ORDER BY expires_at DESC LIMIT 1",
    )
    .bind(profile.id)
    .bind(upload_id.to_string())
    .fetch_optional(state.pool())
    .await?;

    let (pending_id, fields) = match pending {
        Some(row) => (
            Some(row.try_get::<Uuid, _>("id")?),
            Some(row.try_get::<serde_json::Value, _>("payload")?),
        ),
        None => (None, None),
    };

    Ok(Json(JobStateResponse {
        job_id,
        status,
        error,
        pending_id,
        fields,
    }))
}

/// `POST /api/v1/confirmations/{id}/confirm` — подтвердить создание задачи.
///
/// # Ошибки
/// - `AppError::Unauthorized` / `AppError::Forbidden` — 401/403;
/// - `AppError::NotFound` — подтверждения нет, оно чужое или уже недоступно (404);
/// - `AppError::Conflict` — срок истёк (409);
/// - `AppError::Validation` — поля не проходят доменные правила (422);
/// - `AppError::Database` — сбой БД.
async fn confirm_task(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<Json<ConfirmResponse>, AppError> {
    let profile = users_repo::ensure_user(state.pool(), user.id).await?;
    require_consent(&profile)?;

    match confirm::confirm_pending(state.pool(), profile.id, id).await? {
        ConfirmOutcome::Created {
            task_id,
            calendar_sync,
        } => {
            tracing::info!(%task_id, calendar_sync, "confirmations: задача подтверждена из Mini App");
            Ok(Json(ConfirmResponse {
                task_id,
                created: true,
                calendar_sync,
            }))
        }
        ConfirmOutcome::AlreadyConfirmed { task_id } => Ok(Json(ConfirmResponse {
            task_id,
            created: false,
            calendar_sync: false,
        })),
        // Истёкшее подтверждение уже удалено слоем confirm — сообщаем об этом
        // отдельно от «нет такого»: клиенту полезно знать, что действие
        // осмысленно, но опоздало.
        ConfirmOutcome::Expired => Err(AppError::Conflict(
            "подтверждение истекло — пришлите голосовое заново".to_owned(),
        )),
        ConfirmOutcome::NotFound => Err(AppError::NotFound),
    }
}

/// `POST /api/v1/confirmations/{id}/fields` — пересобрать поля по новой фразе.
///
/// # Ошибки
/// - `AppError::Unauthorized` / `AppError::Forbidden` — 401/403;
/// - `AppError::Malformed` — пустой `text` (400);
/// - `AppError::NotFound` — подтверждения нет/чужое/уже подтверждено (404);
/// - `AppError::Conflict` — лимит повторных извлечений исчерпан (409);
/// - `AppError::Database` — сбой БД.
async fn update_fields(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
    JsonBody(body): JsonBody<FieldsUpdate>,
) -> Result<Json<FieldsResponse>, AppError> {
    let profile = users_repo::ensure_user(state.pool(), user.id).await?;
    require_consent(&profile)?;

    let phrase = body.text.trim();
    if phrase.is_empty() {
        return Err(AppError::Malformed("text не может быть пустым".to_owned()));
    }

    match confirm::apply_edit(state.pool(), state.config(), profile.id, id, phrase).await? {
        EditOutcome::Updated { attempt, title } => {
            let fields = match confirm::load_pending(state.pool(), id).await? {
                Some(pending) => pending.payload,
                None => serde_json::Value::Null,
            };
            tracing::info!(%id, attempt, "confirmations: поля подтверждения пересобраны");
            Ok(Json(FieldsResponse {
                attempt,
                limit: confirm::MAX_EDIT_ATTEMPTS,
                title,
                fields,
            }))
        }
        EditOutcome::AttemptsExhausted => Err(AppError::Conflict(format!(
            "лимит повторных извлечений исчерпан ({}) — правьте вручную",
            confirm::MAX_EDIT_ATTEMPTS
        ))),
        EditOutcome::NotFound => Err(AppError::NotFound),
    }
}

/// 403, если согласия на обработку ПДн нет (как в `/api/v1/me`).
fn require_consent(profile: &crate::users::UserProfile) -> Result<(), AppError> {
    if profile.has_consent() {
        return Ok(());
    }
    Err(AppError::Forbidden(
        "согласие на обработку ПДн не дано".to_owned(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_state_serializes_as_camel_case() {
        let value = serde_json::to_value(JobStateResponse {
            job_id: "file-1".to_owned(),
            status: "done".to_owned(),
            error: None,
            pending_id: None,
            fields: None,
        })
        .expect("сериализация состояния");
        assert!(value.get("jobId").is_some(), "{value}");
        assert!(value.get("pendingId").is_some(), "{value}");
        assert_eq!(value["status"], "done");
    }

    #[test]
    fn confirm_response_marks_repeat_as_not_created() {
        let value = serde_json::to_value(ConfirmResponse {
            task_id: Uuid::from_u128(7),
            created: false,
            calendar_sync: false,
        })
        .expect("сериализация подтверждения");
        assert_eq!(value["created"], false);
        assert_eq!(value["calendarSync"], false);
        assert!(value.get("taskId").is_some(), "{value}");
    }

    #[test]
    fn fields_response_keeps_limit_visible() {
        let value = serde_json::to_value(FieldsResponse {
            attempt: 1,
            limit: confirm::MAX_EDIT_ATTEMPTS,
            title: "позвонить маме".to_owned(),
            fields: serde_json::json!({ "title": "позвонить маме" }),
        })
        .expect("сериализация правки");
        assert_eq!(value["attempt"], 1);
        assert_eq!(value["limit"], confirm::MAX_EDIT_ATTEMPTS);
    }

    #[test]
    fn consent_is_required_like_in_me_endpoint() {
        use crate::users::UserProfile;
        let profile = UserProfile {
            id: Uuid::nil(),
            tg_user_id: 42,
            first_name: None,
            consent_at: None,
            cross_border_consent_at: None,
            reminder_offset_min: 60,
            notify_enabled: true,
            tz_offset_minutes: 180,
        };
        let err = require_consent(&profile).expect_err("без согласия — отказ");
        assert_eq!(err.status(), axum::http::StatusCode::FORBIDDEN);
    }
}
