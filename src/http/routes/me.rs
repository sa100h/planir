//! P1-T2 · маршруты профиля пользователя.
//!
//! - `GET  /api/v1/me` — профиль + настройки; без согласия → 403 со ссылкой на
//!   политику, иначе 200 `{id, tgUserId, firstName, consentAt,
//!   reminderOffsetMin, notifyEnabled, tzOffsetMinutes}`.
//! - `PUT  /api/v1/me` — частичное обновление `{reminderOffsetMin?,
//!   notifyEnabled?, tzOffsetMinutes?}`; без согласия → 403;
//!   `reminderOffsetMin` вне 0..=10080 или `tzOffsetMinutes` вне −1080..=1080 →
//!   422; ответ — обновлённый профиль.
//! - `POST /api/v1/auth/whoami` — идентификация: `ensure_user` → 200 с тем же
//!   телом (согласие не проверяется — бот `/start`, P3-T2, сам решит, показывать
//!   ли политику).
//!
//! Все три маршрута закрыты extractor'ом [`AuthUser`] (P1-T1): без валидного
//! `x-telegram-init-data` — 401, до обращения к БД. Сам `initData` не логируется.
//!
//! Лимит запросов здесь намеренно не подключён: группа бизнес-маршрутов со
//! scope появится в P2-T2/P3-T2 (в теле карты — out of scope).

use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;

use crate::auth::AuthUser;
use crate::error::AppError;
use crate::http::reject::JsonBody;
use crate::state::AppState;
use crate::users::repo::{
    self, MAX_REMINDER_OFFSET_MIN, MAX_TZ_OFFSET_MINUTES, MIN_REMINDER_OFFSET_MIN,
    MIN_TZ_OFFSET_MINUTES, UserProfile,
};

/// Группа маршрутов профиля.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/me", get(get_me).put(put_me))
        .route("/api/v1/auth/whoami", post(whoami))
}

/// Тело `PUT /api/v1/me`.
///
/// Все поля необязательны: отсутствующее поле не меняется (частичное
/// обновление). Пустое тело — валидный запрос и no-op: ответ — текущий профиль.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsUpdate {
    /// Смещение дефолтного напоминания в минутах (0..=10080).
    pub reminder_offset_min: Option<i32>,
    /// Включены ли уведомления.
    pub notify_enabled: Option<bool>,
    /// Сдвиг таймзоны пользователя, минуты (−1080..=1080).
    pub tz_offset_minutes: Option<i32>,
}

/// `GET /api/v1/me` — профиль и настройки.
///
/// # Ошибки
/// `AppError::Forbidden` — согласие не дано (403); `AppError::Database` — сбой БД.
async fn get_me(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<UserProfile>, AppError> {
    let profile = repo::ensure_user(state.pool(), user.id).await?;
    require_consent(&profile)?;
    Ok(Json(profile))
}

/// `PUT /api/v1/me` — частичное обновление настроек.
///
/// Согласие проверяется до валидации: без согласия — 403, даже если значения
/// вне диапазона (записи без согласия не меняются).
///
/// # Ошибки
/// `AppError::Forbidden` — согласие не дано (403); `AppError::BadRequest` —
/// `reminderOffsetMin` вне 0..=10080 или `tzOffsetMinutes` вне −1080..=1080
/// (422); `AppError::Database` — сбой БД.
async fn put_me(
    State(state): State<AppState>,
    user: AuthUser,
    JsonBody(settings): JsonBody<SettingsUpdate>,
) -> Result<Json<UserProfile>, AppError> {
    let profile = repo::ensure_user(state.pool(), user.id).await?;
    require_consent(&profile)?;

    if let Some(offset) = settings.reminder_offset_min {
        validate_offset(offset)?;
    }
    if let Some(tz) = settings.tz_offset_minutes {
        validate_tz_offset(tz)?;
    }

    let updated = repo::update_settings_with_tz(
        state.pool(),
        user.id,
        settings.reminder_offset_min,
        settings.notify_enabled,
        settings.tz_offset_minutes,
    )
    .await?;
    Ok(Json(updated))
}

/// `POST /api/v1/auth/whoami` — идентификация без проверки согласия.
///
/// # Ошибки
/// `AppError::Database` — сбой БД.
async fn whoami(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<UserProfile>, AppError> {
    let profile = repo::ensure_user(state.pool(), user.id).await?;
    Ok(Json(profile))
}

/// 403, если согласия на обработку ПДн нет.
///
/// Тело ответа — общая обёртка `AppError` + поле `consentUrl` со ссылкой на
/// политику (`src/error.rs`), чтобы Mini App мог показать её сразу.
fn require_consent(profile: &UserProfile) -> Result<(), AppError> {
    if profile.has_consent() {
        return Ok(());
    }
    Err(AppError::Forbidden(
        "согласие на обработку ПДн не дано".to_owned(),
    ))
}

/// 422, если смещение напоминания вне 0..=10080 минут.
fn validate_offset(offset: i32) -> Result<(), AppError> {
    if (MIN_REMINDER_OFFSET_MIN..=MAX_REMINDER_OFFSET_MIN).contains(&offset) {
        return Ok(());
    }
    Err(AppError::BadRequest(format!(
        "reminderOffsetMin: ожидается целое в {MIN_REMINDER_OFFSET_MIN}..={MAX_REMINDER_OFFSET_MIN}, получено {offset}"
    )))
}

/// 422, если сдвиг таймзоны вне −1080..=1080 минут (±18:00).
///
/// Тот же диапазон, что у CHECK-а колонки `users.tz_offset_minutes`: значение,
/// которое Postgres отверг бы, не доходит до запроса и получает понятный код.
fn validate_tz_offset(tz: i32) -> Result<(), AppError> {
    if (MIN_TZ_OFFSET_MINUTES..=MAX_TZ_OFFSET_MINUTES).contains(&tz) {
        return Ok(());
    }
    Err(AppError::BadRequest(format!(
        "tzOffsetMinutes: ожидается целое в {MIN_TZ_OFFSET_MINUTES}..={MAX_TZ_OFFSET_MINUTES}, получено {tz}"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use uuid::Uuid;

    fn profile(consent: bool) -> UserProfile {
        UserProfile {
            id: Uuid::nil(),
            tg_user_id: 42,
            first_name: None,
            consent_at: consent.then(Utc::now),
            cross_border_consent_at: consent.then(Utc::now),
            reminder_offset_min: 60,
            notify_enabled: true,
            tz_offset_minutes: 180,
        }
    }

    #[test]
    fn consent_is_required_without_consent_at() {
        let err = require_consent(&profile(false)).expect_err("без согласия — отказ");
        assert_eq!(err.status(), axum::http::StatusCode::FORBIDDEN);
        assert_eq!(err.code(), "forbidden");
        assert_eq!(err.consent_url(), Some("/privacy-policy"));
        assert!(require_consent(&profile(true)).is_ok());
    }

    #[test]
    fn offset_validation_bounds() {
        for ok in [0, 1, 60, 10_079, 10_080] {
            assert!(validate_offset(ok).is_ok(), "{ok} должен быть допустим");
        }
        for bad in [-1, 10_081, i32::MAX, i32::MIN] {
            let err = validate_offset(bad).expect_err("вне диапазона — отказ");
            assert_eq!(err.status(), axum::http::StatusCode::UNPROCESSABLE_ENTITY);
            assert_eq!(err.code(), "bad_request");
        }
    }

    #[test]
    fn tz_offset_validation_bounds() {
        for ok in [-1080, -600, 0, 180, 600, 1080] {
            assert!(validate_tz_offset(ok).is_ok(), "{ok} должен быть допустим");
        }
        for bad in [-1081, 1081, i32::MAX, i32::MIN] {
            let err = validate_tz_offset(bad).expect_err("вне диапазона — отказ");
            assert_eq!(err.status(), axum::http::StatusCode::UNPROCESSABLE_ENTITY);
            assert_eq!(err.code(), "bad_request");
        }
    }

    #[test]
    fn partial_body_deserializes_camel_case() {
        let both: SettingsUpdate =
            serde_json::from_str(r#"{"reminderOffsetMin":120,"notifyEnabled":false}"#)
                .expect("оба поля разбираются");
        assert_eq!(both.reminder_offset_min, Some(120));
        assert_eq!(both.notify_enabled, Some(false));
        assert_eq!(both.tz_offset_minutes, None);

        let only_notify: SettingsUpdate =
            serde_json::from_str(r#"{"notifyEnabled":true}"#).expect("одно поле разбирается");
        assert_eq!(only_notify.reminder_offset_min, None);
        assert_eq!(only_notify.notify_enabled, Some(true));
        assert_eq!(only_notify.tz_offset_minutes, None);

        let tz: SettingsUpdate =
            serde_json::from_str(r#"{"tzOffsetMinutes":600}"#).expect("сдвиг таймзоны разбирается");
        assert_eq!(tz.tz_offset_minutes, Some(600));
        assert_eq!(tz.reminder_offset_min, None);
        assert_eq!(tz.notify_enabled, None);

        let empty: SettingsUpdate = serde_json::from_str("{}").expect("пустое тело допустимо");
        assert_eq!(empty.reminder_offset_min, None);
        assert_eq!(empty.notify_enabled, None);
        assert_eq!(empty.tz_offset_minutes, None);
    }
}
