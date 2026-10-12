//! «Планир» — модуль видимости.
//!
//! P0-T5: инициализация подписчика `tracing` (JSON в stdout для прода,
//! человекочитаемо для dev). P8-T2: маскирование персональных данных — формат
//! событий [`mask::MaskedFormat`] скрывает значения полей с «чувствительными»
//! именами (`tg_user_id`, `chat_id`, `email`, `transcript`, `text`, `title`).

pub mod mask;

use std::sync::Arc;

use tracing_subscriber::EnvFilter;

use crate::config::{Config, LogFormat};
use mask::{MaskedFormat, Masker};

/// Ошибка инициализации логирования.
///
/// `tracing_subscriber::util::TryInitError` не реализует `std::error::Error`,
/// поэтому сохраняем его текстовое представление (детали — в `Display`).
#[derive(Debug, thiserror::Error)]
#[error("не удалось инициализировать логирование: {0}")]
pub struct TelemetryError(String);

/// Инициализировать глобальный подписчик `tracing` с маскированием ПДн.
///
/// Фильтр берётся из `RUST_LOG`, иначе `info` (шум `sqlx` понижен до `warn`).
/// Повторный вызов вернёт ошибку — подписчик ставится один раз на процесс.
///
/// # Ошибки
/// [`TelemetryError`], если подписчик уже установлен.
pub fn init(config: &Config) -> Result<(), TelemetryError> {
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,sqlx=warn"));

    let masker = Arc::new(Masker::from_config(config));
    if !masker.has_salt() {
        // Не отказ: без соли маска слабее (усечение вместо ключевого хэша), и об
        // этом надо узнать из лога, а не из документации.
        tracing::warn!(
            "PII_SALT не задан: идентификаторы в логах усекаются, а не хэшируются \
             (в проде соль обязательна — deploy/hardening.md)"
        );
    }

    let format = MaskedFormat::new(masker, config.log_format == LogFormat::Json);
    tracing_subscriber::fmt()
        .event_format(format)
        .with_env_filter(filter)
        .try_init()
        .map_err(|err| TelemetryError(err.to_string()))
}
