//! Доступ к данным модуля `users` (P1-T2).
//!
//! Только SQL и отображение строк в [`UserProfile`]. Макросы `sqlx::query!` не
//! используются намеренно: сборка и `cargo test` не должны требовать
//! `DATABASE_URL` в момент компиляции — тот же приём, что в `tests/db_schema.rs`.
//!
//! SQL — статические литералы, значения — только bind-параметры: конкатенации
//! запросов строкой нет (инвариант `AGENTS.md`).

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row as _};
use uuid::Uuid;

use crate::error::AppError;

/// Дефолт `reminder_offset_min` — как в схеме (`DEFAULT 60`).
pub const DEFAULT_REMINDER_OFFSET_MIN: i32 = 60;

/// Нижняя граница `reminderOffsetMin`: 0 минут — «напомнить в срок».
pub const MIN_REMINDER_OFFSET_MIN: i32 = 0;

/// Верхняя граница `reminderOffsetMin`: 10080 минут = 7 дней.
pub const MAX_REMINDER_OFFSET_MIN: i32 = 10_080;

/// Профиль пользователя — тело ответов `GET/PUT /api/v1/me` и `whoami`.
///
/// Поля отдаются в camelCase (`tgUserId`, `firstName`, `consentAt`,
/// `reminderOffsetMin`, `notifyEnabled`) — Mini App читает их как есть.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UserProfile {
    /// UUID записи в `users`.
    pub id: Uuid,
    /// Telegram user id — связь с `AuthUser` из P1-T1.
    pub tg_user_id: i64,
    /// Имя из Telegram. PII: заполняется только вместе с согласием.
    pub first_name: Option<String>,
    /// Момент согласия на обработку ПДн; `None` — согласия нет (403 на `/me`).
    pub consent_at: Option<DateTime<Utc>>,
    /// Момент согласия на передачу данных за границу (P8-T1): календарный
    /// провайдер пользователя может быть вне РФ, и закон требует фиксировать
    /// такое согласие отдельно от основного.
    pub cross_border_consent_at: Option<DateTime<Utc>>,
    /// Смещение дефолтного напоминания в минутах (0..=10080).
    pub reminder_offset_min: i32,
    /// Включены ли уведомления.
    pub notify_enabled: bool,
}

impl UserProfile {
    /// Собрать профиль из строки выборки (колонки — как в `SELECT`).
    fn from_row(row: &PgRow) -> Result<Self, AppError> {
        Ok(Self {
            id: row.try_get("id")?,
            tg_user_id: row.try_get("tg_user_id")?,
            first_name: row.try_get("first_name")?,
            consent_at: row.try_get("consent_at")?,
            cross_border_consent_at: row.try_get("cross_border_consent_at")?,
            reminder_offset_min: row.try_get("reminder_offset_min")?,
            notify_enabled: row.try_get("notify_enabled")?,
        })
    }

    /// Дано ли согласие на обработку ПДн.
    pub fn has_consent(&self) -> bool {
        self.consent_at.is_some()
    }
}

/// Идемпотентный bootstrap: вернуть запись пользователя, создав её при первом заходе.
///
/// `INSERT … ON CONFLICT (tg_user_id) DO NOTHING` — повторные вызовы не создают
/// дублей (гарантия `UNIQUE (tg_user_id)`), а согласие и PII остаются пустыми:
/// `first_name` заполняется только вместе с согласием (см. модуль `users`).
///
/// # Ошибки
/// `AppError::Database` — сбой запроса; `AppError::Internal` — строка исчезла
/// между вставкой и чтением (недостижимо, но без `unwrap`).
pub async fn ensure_user(pool: &PgPool, tg_user_id: i64) -> Result<UserProfile, AppError> {
    sqlx::query("INSERT INTO users (tg_user_id) VALUES ($1) ON CONFLICT (tg_user_id) DO NOTHING")
        .bind(tg_user_id)
        .execute(pool)
        .await?;

    get_user(pool, tg_user_id).await?.ok_or(AppError::Internal)
}

/// Найти пользователя по `tg_user_id`.
///
/// # Ошибки
/// `AppError::Database` — сбой запроса.
pub async fn get_user(pool: &PgPool, tg_user_id: i64) -> Result<Option<UserProfile>, AppError> {
    let row = sqlx::query(
        "SELECT id, tg_user_id, first_name, consent_at, cross_border_consent_at, reminder_offset_min, notify_enabled \
         FROM users WHERE tg_user_id = $1",
    )
    .bind(tg_user_id)
    .fetch_optional(pool)
    .await?;

    row.as_ref().map(UserProfile::from_row).transpose()
}

/// Выдать согласие на обработку данных (кнопка «Согласен» в боте, P3-T2).
///
/// Повторный вызов не сдвигает дату: согласие выдаётся один раз
/// (`COALESCE(consent_at, now())`), а `/start` после него показывает ту же дату —
/// иначе «согласие от сегодня» переписывало бы историю при каждом нажатии.
///
/// Вместе с основным согласием ставится отметка о передаче данных за границу
/// (`cross_border_consent_at`, P8-T1): текст запроса согласия и страница политики
/// (`/privacy-policy`) прямо говорят, что события задач уходят на сервер
/// календаря, который может быть вне РФ. Закон требует **отдельной фиксации**
/// такого согласия — она отдельная по хранению и проверкам, а не по действию
/// пользователя: спрашивать дважды об одном и том же значит плодить кнопки.
///
/// # Ошибки
/// `AppError::Database` — сбой запроса; `AppError::NotFound` — записи нет
/// (вызывающий обязан сначала выполнить [`ensure_user`]).
pub async fn grant_consent(pool: &PgPool, tg_user_id: i64) -> Result<UserProfile, AppError> {
    let row = sqlx::query(
        "UPDATE users SET consent_at = COALESCE(consent_at, now()), \
         cross_border_consent_at = COALESCE(cross_border_consent_at, now()), \
         updated_at = now() \
         WHERE tg_user_id = $1 \
         RETURNING id, tg_user_id, first_name, consent_at, cross_border_consent_at, reminder_offset_min, notify_enabled",
    )
    .bind(tg_user_id)
    .fetch_optional(pool)
    .await?;

    match row {
        Some(row) => UserProfile::from_row(&row),
        None => Err(AppError::NotFound),
    }
}

/// Частично обновить настройки: `None` — поле не трогаем (`COALESCE`).
///
/// # Ошибки
/// `AppError::Database` — сбой запроса; `AppError::NotFound` — записи нет
/// (вызывающий обязан сначала выполнить [`ensure_user`]).
pub async fn update_settings(
    pool: &PgPool,
    tg_user_id: i64,
    reminder_offset_min: Option<i32>,
    notify_enabled: Option<bool>,
) -> Result<UserProfile, AppError> {
    let row = sqlx::query(
        "UPDATE users SET reminder_offset_min = COALESCE($2, reminder_offset_min), \
         notify_enabled = COALESCE($3, notify_enabled), updated_at = now() \
         WHERE tg_user_id = $1 \
         RETURNING id, tg_user_id, first_name, consent_at, cross_border_consent_at, reminder_offset_min, notify_enabled",
    )
    .bind(tg_user_id)
    .bind(reminder_offset_min)
    .bind(notify_enabled)
    .fetch_optional(pool)
    .await?;

    match row {
        Some(row) => UserProfile::from_row(&row),
        None => Err(AppError::NotFound),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile() -> UserProfile {
        UserProfile {
            id: Uuid::nil(),
            tg_user_id: 42,
            first_name: None,
            consent_at: None,
            cross_border_consent_at: None,
            reminder_offset_min: DEFAULT_REMINDER_OFFSET_MIN,
            notify_enabled: true,
        }
    }

    #[test]
    fn profile_is_serialized_in_camel_case() {
        let json = serde_json::to_value(profile()).expect("профиль сериализуется без ошибок");
        for key in [
            "id",
            "tgUserId",
            "firstName",
            "consentAt",
            "crossBorderConsentAt",
            "reminderOffsetMin",
            "notifyEnabled",
        ] {
            assert!(json.get(key).is_some(), "в JSON нет поля {key}: {json}");
        }
        assert_eq!(json["tgUserId"], 42);
        assert_eq!(json["reminderOffsetMin"], DEFAULT_REMINDER_OFFSET_MIN);
        assert_eq!(json["notifyEnabled"], true);
    }

    #[test]
    fn consent_presence_is_reported() {
        let mut user = profile();
        assert!(!user.has_consent(), "без consent_at согласия нет");
        user.consent_at = Some(Utc::now());
        assert!(user.has_consent());
    }

    #[test]
    fn offset_bounds_cover_seven_days() {
        let (min, max, default) = (
            MIN_REMINDER_OFFSET_MIN,
            MAX_REMINDER_OFFSET_MIN,
            DEFAULT_REMINDER_OFFSET_MIN,
        );
        assert_eq!(min, 0);
        assert_eq!(max, 7 * 24 * 60, "верхняя граница — 7 дней в минутах");
        assert!(
            default >= min && default <= max,
            "дефолт {default} вне диапазона {min}..={max}"
        );
    }
}
