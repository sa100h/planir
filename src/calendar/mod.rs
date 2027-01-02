//! «Планир» — модуль синхронизации календаря.
//!
//! P0-T1: каркас. P5-T1: iCalendar-слой ([`ics`]) — событие из задачи и разбор
//! чужого календаря. P5-T2: интерфейс провайдера ([`provider`]) и конверт
//! секретов ([`crate::crypto::envelope`]). Транспорт (CalDAV) — P5-T3,
//! синхронизация — P5-T5, подключения из Mini App ([`store`], [`purge`]) —
//! P5-T6.

use crate::crypto::envelope::{EnvelopeKey, Keyring};

pub mod busy;
pub mod caldav;
pub mod ics;
pub mod provider;
pub mod purge;
pub mod store;
pub mod sync;

/// Ключи конверта секретов календаря из окружения (`CALENDAR_ENCRYPTION_KEY`
/// — base64 32 байта, `CALENDAR_KEY_ID` — имя ключа для ротации).
///
/// `None` — ключа нет: работают только открытые `config` (dev-стенд и
/// испытания). Зашифрованное подключение в этом режиме получит явный отказ
/// `config` вместо попытки «расшифровать наугад», а создание подключения из
/// Mini App (P5-T6) — 503 вместо записи пароля открытым текстом.
///
/// Значения ключей в логи не попадают: печатается имя ключа и только при
/// успешной сборке.
pub fn keyring_from_env() -> Option<Keyring> {
    let encoded = std::env::var("CALENDAR_ENCRYPTION_KEY")
        .ok()
        .filter(|value| !value.trim().is_empty())?;
    let key_id = std::env::var("CALENDAR_KEY_ID").unwrap_or_else(|_| "calendar-default".to_owned());

    match EnvelopeKey::from_base64(key_id.clone(), &encoded) {
        Ok(key) => {
            tracing::info!(key_id, "календарь: ключ конверта прочитан");
            Some(Keyring::new(key))
        }
        Err(err) => {
            // Причина отказа — без значения ключа.
            tracing::warn!(key_id, error = %err, "календарь: CALENDAR_ENCRYPTION_KEY не разобран");
            None
        }
    }
}
