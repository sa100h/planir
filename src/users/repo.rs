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

/// Нижняя граница `tzOffsetMinutes`: −1080 минут (−18:00).
pub const MIN_TZ_OFFSET_MINUTES: i32 = -1_080;

/// Верхняя граница `tzOffsetMinutes`: +1080 минут (+18:00).
pub const MAX_TZ_OFFSET_MINUTES: i32 = 1_080;

/// Профиль пользователя — тело ответов `GET/PUT /api/v1/me` и `whoami`.
///
/// Поля отдаются в camelCase (`tgUserId`, `firstName`, `consentAt`,
/// `reminderOffsetMin`, `notifyEnabled`, `tzOffsetMinutes`) — Mini App читает их
/// как есть.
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
    /// Смещение местного времени пользователя от UTC, минуты (−1080..=1080).
    /// P4-T4b: по нему парсер сроков считает местное время фразы.
    pub tz_offset_minutes: i32,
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
            tz_offset_minutes: row.try_get("tz_offset_minutes")?,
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
        "SELECT id, tg_user_id, first_name, consent_at, cross_border_consent_at, reminder_offset_min, notify_enabled, tz_offset_minutes \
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
         RETURNING id, tg_user_id, first_name, consent_at, cross_border_consent_at, reminder_offset_min, notify_enabled, tz_offset_minutes",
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
/// Обёртка над [`update_settings_with_tz`] без сдвига таймзоны: подпись сохранена
/// для существующих вызовов (бот настроек, P4-T5), которым `tzOffsetMinutes` не
/// нужен. Новый код (`PUT /api/v1/me`) зовёт [`update_settings_with_tz`].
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
    update_settings_with_tz(pool, tg_user_id, reminder_offset_min, notify_enabled, None).await
}

/// Частично обновить настройки, включая сдвиг таймзоны (`PUT /api/v1/me`).
///
/// `None` — поле не трогаем (`COALESCE($n, <колонка>)`): пустое тело `PUT` —
/// валидный no-op, а `tz_offset_minutes` не сбрасывается, когда клиент меняет
/// только напоминание. Значения — только bind-параметры, сборки SQL строкой нет.
///
/// # Ошибки
/// `AppError::Database` — сбой запроса; `AppError::NotFound` — записи нет
/// (вызывающий обязан сначала выполнить [`ensure_user`]).
pub async fn update_settings_with_tz(
    pool: &PgPool,
    tg_user_id: i64,
    reminder_offset_min: Option<i32>,
    notify_enabled: Option<bool>,
    tz_offset_minutes: Option<i32>,
) -> Result<UserProfile, AppError> {
    let row = sqlx::query(
        "UPDATE users SET reminder_offset_min = COALESCE($2, reminder_offset_min), \
         notify_enabled = COALESCE($3, notify_enabled), \
         tz_offset_minutes = COALESCE($4, tz_offset_minutes), updated_at = now() \
         WHERE tg_user_id = $1 \
         RETURNING id, tg_user_id, first_name, consent_at, cross_border_consent_at, reminder_offset_min, notify_enabled, tz_offset_minutes",
    )
    .bind(tg_user_id)
    .bind(reminder_offset_min)
    .bind(notify_enabled)
    .bind(tz_offset_minutes)
    .fetch_optional(pool)
    .await?;

    match row {
        Some(row) => UserProfile::from_row(&row),
        None => Err(AppError::NotFound),
    }
}

/// Сдвиг таймзоны из настроек пользователя по UUID записи.
///
/// `None` — строки нет либо значение не задано (NULL): вызывающий берёт дефолт
/// (`DEFAULT_TZ_OFFSET_MINUTES`, +180) у парсера сроков. Колонка объявлена
/// `NOT NULL DEFAULT 180`, поэтому штатно значение есть всегда, а пустой ответ
/// остаётся безопасным фоллбеком — правило «нет настройки → +180» живёт рядом
/// с парсером, а не дублируется в SQL.
///
/// # Ошибки
/// `AppError::Database` — сбой запроса.
pub async fn get_tz_offset_minutes(pool: &PgPool, user_id: Uuid) -> Result<Option<i32>, AppError> {
    let value: Option<i32> =
        sqlx::query_scalar("SELECT tz_offset_minutes FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
    Ok(value)
}

/// Включены ли уведомления пользователя по UUID записи.
///
/// `None` — строки нет; вызывающий берёт дефолт (`true`) — уведомления по
/// умолчанию включены (см. `DEFAULT NOTIFY_ENABLED` в схеме).
///
/// # Ошибки
/// `AppError::Database` — сбой запроса.
pub async fn get_notify_enabled(pool: &PgPool, user_id: Uuid) -> Result<Option<bool>, AppError> {
    let value: Option<bool> = sqlx::query_scalar("SELECT notify_enabled FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_optional(pool)
        .await?;
    Ok(value)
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
            tz_offset_minutes: crate::voice::extract::dates::DEFAULT_TZ_OFFSET_MINUTES,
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
            "tzOffsetMinutes",
        ] {
            assert!(json.get(key).is_some(), "в JSON нет поля {key}: {json}");
        }
        assert_eq!(json["tgUserId"], 42);
        assert_eq!(json["reminderOffsetMin"], DEFAULT_REMINDER_OFFSET_MIN);
        assert_eq!(json["notifyEnabled"], true);
        assert_eq!(
            json["tzOffsetMinutes"],
            crate::voice::extract::dates::DEFAULT_TZ_OFFSET_MINUTES
        );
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

    #[test]
    fn tz_offset_bounds_cover_world_range() {
        assert_eq!(MIN_TZ_OFFSET_MINUTES, -18 * 60, "нижняя граница — −18:00");
        assert_eq!(MAX_TZ_OFFSET_MINUTES, 18 * 60, "верхняя граница — +18:00");
    }
}
