//! axum-extractor проверенного пользователя (P1-T1).
//!
//! `initData` приходит заголовком [`INIT_DATA_HEADER`]. Заголовок содержит
//! секрет, поэтому он не логируется: в лог уходит только причина отказа.
//! Любая проблема с подписью — `401 Unauthorized` без деталей клиенту.

use axum::extract::FromRequestParts;
use axum::http::request::Parts;

use crate::auth::initdata::{self, TelegramUser, VerifiedInitData};
use crate::error::AppError;
use crate::state::AppState;

/// Заголовок с `initData` от Mini App.
pub const INIT_DATA_HEADER: &str = "x-telegram-init-data";

/// Авторизованный пользователь Mini App.
#[derive(Debug, Clone)]
pub struct AuthUser {
    /// Telegram user id.
    pub id: i64,
    /// Разобранный пользователь.
    pub user: TelegramUser,
    /// Проверенные данные подписи (в т.ч. `auth_date`).
    pub init_data: VerifiedInitData,
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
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

        Ok(Self {
            id: verified.user.id,
            user: verified.user.clone(),
            init_data: verified,
        })
    }
}
