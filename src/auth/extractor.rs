//! axum-extractor проверенного пользователя (P1-T1 + 0.6.0-1).
//!
//! Два пути аутентификации:
//! - `Authorization: Bearer <token>` (0.6.0-1) — PWA-вход; токен хранится в
//!   БД только как хэш sha256; проверяется, что устройство не отозвано и не
//!   истекло (180 дней), затем `last_seen_at` обновляется (throttle 5 минут);
//! - `x-telegram-init-data` (P1-T1) — существующий Mini App-режим (не ломаем).
//!
//! Заголовки с секретами не логируются: в лог уходит только причина отказа.
//! Любая проблема — `401 Unauthorized` без деталей клиенту.

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use sqlx::Row as _;

use crate::auth::initdata::{self, TelegramUser, VerifiedInitData};
use crate::error::AppError;
use crate::pwa::sha256_token;
use crate::state::AppState;

/// Заголовок с `initData` от Mini App.
pub const INIT_DATA_HEADER: &str = "x-telegram-init-data";

/// Источник аутентификации — различает Mini App и PWA (важно для аудита/метрик).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthSource {
    /// `Authorization: Bearer <token>` — PWA (0.6.0-1).
    Bearer,
    /// `x-telegram-init-data` — Mini App (P1-T1).
    InitData,
}

/// Авторизованный пользователь Mini App / PWA.
#[derive(Debug, Clone)]
pub struct AuthUser {
    /// Telegram user id.
    pub id: i64,
    /// Разобранный пользователь.
    pub user: TelegramUser,
    /// Проверенные данные подписи initData (`None` для PWA-входа).
    pub init_data: Option<VerifiedInitData>,
    /// Источник аутентификации.
    pub source: AuthSource,
    /// Идентификатор PWA-устройства — только для Bearer-входа.
    pub device_id: Option<uuid::Uuid>,
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        if parts
            .headers
            .contains_key(axum::http::header::AUTHORIZATION)
        {
            return bearer_auth(parts, state).await;
        }

        initdata_auth(parts, state).await
    }
}

/// Путь PWA (0.6.0-1): `Authorization: Bearer <token>`.
async fn bearer_auth(parts: &mut Parts, state: &AppState) -> Result<AuthUser, AppError> {
    let Some(raw) = parts
        .headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
    else {
        return Err(AppError::Unauthorized);
    };
    let Some(token) = raw.strip_prefix("Bearer ") else {
        return Err(AppError::Unauthorized);
    };
    let token = token.trim();
    if token.is_empty() || token.len() > 256 {
        return Err(AppError::Unauthorized);
    }

    let token_hash = sha256_token(token);
    let row = sqlx::query(
        "SELECT pd.id, pd.user_id, pd.last_seen_at, u.tg_user_id, u.first_name \
         FROM pwa_devices pd JOIN users u ON u.id = pd.user_id \
         WHERE pd.token_hash = $1 AND pd.revoked_at IS NULL \
               AND pd.last_seen_at >= now() - interval '180 days'",
    )
    .bind(&token_hash)
    .fetch_optional(state.pool())
    .await?;

    let Some(row) = row else {
        tracing::warn!(reason = "invalid_bearer_token", "Bearer-вход отклонён");
        return Err(AppError::Unauthorized);
    };

    let device_id: uuid::Uuid = row.get("id");
    let tg_user_id: i64 = row.get("tg_user_id");
    let first_name: Option<String> = row.get("first_name");
    let last_seen_at: Option<chrono::DateTime<chrono::Utc>> = row.get("last_seen_at");

    throttle_last_seen(state, device_id, last_seen_at).await;

    let user = TelegramUser {
        id: tg_user_id,
        first_name: first_name.unwrap_or_default(),
        last_name: None,
        username: None,
        language_code: None,
        is_premium: None,
    };

    Ok(AuthUser {
        id: tg_user_id,
        user,
        init_data: None,
        source: AuthSource::Bearer,
        device_id: Some(device_id),
    })
}

/// Решение: нужно ли обновить `last_seen_at` сейчас.
///
/// Обновляем редко (throttle 5 минут) — без отдельной tмpоrырариcовки.
/// Без `last_seen_at` — обновляем (новое устройство).
fn needs_last_seen_update(
    last_seen_at: Option<chrono::DateTime<chrono::Utc>>,
    now: chrono::DateTime<chrono::Utc>,
) -> bool {
    const THROTTLE_SECS: i64 = 5 * 60;
    last_seen_at
        .map(|ts| now - ts > chrono::Duration::seconds(THROTTLE_SECS))
        .unwrap_or(true)
}

/// Путь Mini App (P1-T1): `x-telegram-init-data`.
async fn initdata_auth(parts: &mut Parts, state: &AppState) -> Result<AuthUser, AppError> {
    let Some(token) = state.config().telegram_bot_token.as_ref() else {
        tracing::error!("initData: TELEGRAM_BOT_TOKEN не задан, проверка подписи невозможна");
        return Err(AppError::Internal);
    };

    let Some(raw) = parts
        .headers
        .get(INIT_DATA_HEADER)
        .and_then(|value| value.to_str().ok())
    else {
        return Err(AppError::Unauthorized);
    };

    let verified = initdata::verify(raw, token.expose()).map_err(|err| {
        // Сам initData в лог не попадает — только причина.
        tracing::warn!(reason = %err, "initData отклонён");
        AppError::Unauthorized
    })?;

    Ok(AuthUser {
        id: verified.user.id,
        user: verified.user.clone(),
        init_data: Some(verified),
        source: AuthSource::InitData,
        device_id: None,
    })
}

/// `last_seen_at` обновляется не чаще раза в 5 минут (ТЗ §3.2).
///
/// Сбой throttle не падает запросом, а просто не обновляет метку — не критично
/// для авторизации.
async fn throttle_last_seen(
    state: &AppState,
    device_id: uuid::Uuid,
    last_seen_at: Option<chrono::DateTime<chrono::Utc>>,
) {
    if !needs_last_seen_update(last_seen_at, chrono::Utc::now()) {
        return;
    }
    let result = sqlx::query("UPDATE pwa_devices SET last_seen_at = now() WHERE id = $1")
        .bind(device_id)
        .execute(state.pool())
        .await;
    if let Err(err) = result {
        tracing::warn!(reason = %err, "не удалось обновить last_seen_at");
    }
}

#[cfg(test)]
mod tests {
    use super::needs_last_seen_update;

    #[test]
    fn throttle_updates_only_after_five_minutes() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-17T12:00:00Z")
            .unwrap()
            .to_utc();
        let fresh = chrono::DateTime::parse_from_rfc3339("2026-12-17T11:59:00Z")
            .unwrap()
            .to_utc();
        let stale = chrono::DateTime::parse_from_rfc3339("2026-12-17T11:50:00Z")
            .unwrap()
            .to_utc();

        // Свежие записи (< 5 минут) — не обновляем.
        assert!(!needs_last_seen_update(Some(fresh), now));
        // Старые (> 5 минут) — обновляем.
        assert!(needs_last_seen_update(Some(stale), now));
        // Нет last_seen_at (новое устройство) — обновляем.
        assert!(needs_last_seen_update(None, now));
    }
}
