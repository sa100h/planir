//! Маршруты Mini App API (P1+).
//!
//! Каждая тема — отдельный модуль со своим `router()`: модуль отдаёт группу
//! маршрутов, а `src/http/mod.rs::router()` собирает их вместе с каркасными
//! `/healthz`/`/readyz` и middleware.

pub mod auth_pwa;
pub mod calendars;
pub mod categories;
pub mod confirmations;
pub mod feedback;
pub mod me;
pub mod priorities;
pub mod privacy;
pub mod tasks;
pub mod voice;
pub mod webhook;

use crate::auth::AuthUser;
use crate::error::AppError;
use crate::state::AppState;
use crate::users::repo::UserProfile;

/// Профиль пользователя с проверкой согласия на обработку ПДн (§3 ТЗ).
///
/// Общий помощник групп маршрутов задач (P2-T2) и календаря (P5-T6): согласие
/// проверяется в одном месте, иначе одна из групп рано или поздно начала бы
/// отдавать данные без него.
///
/// # Ошибки
/// [`AppError::Forbidden`] — согласия нет (403), как в `routes::me`.
pub(crate) async fn consented_profile(
    state: &AppState,
    user: &AuthUser,
) -> Result<UserProfile, AppError> {
    let profile = crate::users::repo::ensure_user(state.pool(), user.id).await?;
    if profile.has_consent() {
        return Ok(profile);
    }
    Err(AppError::Forbidden(
        "согласие на обработку ПДн не дано".to_owned(),
    ))
}
