//! P8-T2 · административный доступ и аудит действий оператора.
//!
//! Оператор сервиса видит агрегаты по всей системе (сколько пользователей,
//! сколько задач, глубина очереди) — это не его личные данные, и обычная
//! проверка согласия тут ни при чём. Поэтому доступ решает **allowlist** из
//! конфигурации (`ADMIN_TELEGRAM_IDS`, он же одиночный `ADMIN_TG_ID`), а не
//! признак «пользователь зарегистрирован».
//!
//! Каждый запрос к админ-маршрутам оставляет строку в `audit_log` — и удачный,
//! и отклонённый: «кто-то стучался в админку и получил 403» — это событие
//! безопасности, ради которого таблица и существует (152-ФЗ, ст. 18.1).
//!
//! `user_id` в аудите — Telegram-идентификатор, то есть персональные данные в
//! чистом виде. В лог он не попадает (маскируется форматом), а в ответ
//! админ-эндпоинта уходит уже замаскированным: для наблюдения этого достаточно,
//! полные значения при разборе инцидента берутся из БД.

pub mod routes;

use std::net::IpAddr;

use sqlx::PgPool;

use crate::config::Config;
use crate::error::AppError;

/// Действие в аудите: чтение сводки.
pub const ACTION_STATS: &str = "admin.stats";
/// Действие в аудите: чтение журнала.
pub const ACTION_AUDIT: &str = "admin.audit";
/// Действие в аудите: отказ в доступе (запись пишется до ответа 403).
pub const ACTION_DENIED: &str = "admin.denied";
/// Действие в аудите: смена статуса заявки обратной связи (0.5.0-1).
pub const ACTION_FEEDBACK_UPDATE: &str = "admin.feedback.update";

/// Раздел аудита для админ-действий.
pub const ENTITY: &str = "admin";

/// Сколько строк журнала отдавать админ-эндпоинту.
pub const AUDIT_PAGE: i64 = 20;

/// Список Telegram-идентификаторов операторов.
#[derive(Debug, Clone, Default)]
pub struct Allowlist {
    ids: Vec<i64>,
}

impl Allowlist {
    /// Собрать allowlist из конфигурации.
    ///
    /// Два источника — список `ADMIN_TELEGRAM_IDS` (несколько операторов) и
    /// одиночный `ADMIN_TG_ID` (чат алертов P6-T1b). Дубликаты схлопываются:
    /// один человек не должен попадать в список дважды.
    pub fn from_config(config: &Config) -> Self {
        let mut ids = config.admin_tg_ids.clone();
        if let Some(id) = config.admin_tg_id
            && !ids.contains(&id)
        {
            ids.push(id);
        }
        Self { ids }
    }

    /// Пуст ли список (админ-маршруты никого не пустят).
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Сколько операторов в списке.
    pub fn len(&self) -> usize {
        self.ids.len()
    }

    /// Является ли пользователь оператором.
    pub fn contains(&self, tg_user_id: i64) -> bool {
        self.ids.contains(&tg_user_id)
    }
}

/// Событие аудита для записи.
#[derive(Debug, Clone)]
pub struct AuditEntry<'a> {
    /// Telegram-идентификатор действующего лица.
    pub tg_user_id: i64,
    /// Машиночитаемое действие ([`ACTION_STATS`] и другие).
    pub action: &'a str,
    /// Раздел ([`ENTITY`]).
    pub entity: &'a str,
    /// Адрес источника, если он известен и разобран.
    pub source_ip: Option<IpAddr>,
}

impl AuditEntry<'_> {
    /// Событие админ-действия.
    pub fn admin(tg_user_id: i64, action: &'static str, source_ip: Option<IpAddr>) -> Self {
        Self {
            tg_user_id,
            action,
            entity: ENTITY,
            source_ip,
        }
    }
}

/// Записать событие в `audit_log`.
///
/// # Ошибки
/// [`AppError::Database`] — журнал недоступен. Вызывающая сторона решает, что
/// важнее: ответить 403 без записи или не пустить вообще. Отклонённый доступ
/// пишется **до** отказа и его сбой ответ не подменяет (см. `routes`).
pub async fn record(pool: &PgPool, entry: &AuditEntry<'_>) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO audit_log (user_id, action, entity, source_ip) VALUES ($1, $2, $3, $4::inet)",
    )
    .bind(entry.tg_user_id)
    .bind(entry.action)
    .bind(entry.entity)
    .bind(entry.source_ip.map(|ip| ip.to_string()))
    .execute(pool)
    .await?;
    Ok(())
}

/// Записать событие, не подменяя им основной ответ.
///
/// Аудит — важное, но не единственное действие запроса: если запись в журнал не
/// удалась, событие уходит в лог (усечённым), а ответ остаётся тем, что решил
/// код. Молчаливая потеря записи была бы хуже.
pub async fn record_logged(pool: &PgPool, entry: &AuditEntry<'_>) {
    if let Err(err) = record(pool, entry).await {
        tracing::error!(
            action = entry.action,
            error = %err,
            "аудит: запись не удалась"
        );
    }
}
