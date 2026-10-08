//! «Планир» — модуль видимости.
//!
//! P0-T5: инициализация подписчика `tracing` (JSON в stdout для прода,
//! человекочитаемо для dev). Метрики и маскирование — P8-T2.

use tracing_subscriber::EnvFilter;

use crate::config::LogFormat;

/// Ошибка инициализации логирования.
///
/// `tracing_subscriber::util::TryInitError` не реализует `std::error::Error`,
/// поэтому сохраняем его текстовое представление (детали — в `Display`).
#[derive(Debug, thiserror::Error)]
#[error("не удалось инициализировать логирование: {0}")]
pub struct TelemetryError(String);

/// Инициализировать глобальный подписчик `tracing`.
///
/// Фильтр берётся из `RUST_LOG`, иначе `info` (шум `sqlx` понижен до `warn`).
/// Повторный вызов вернёт ошибку — подписчик ставится один раз на процесс.
///
/// # Ошибки
/// [`TelemetryError`], если подписчик уже установлен.
pub fn init(format: LogFormat) -> Result<(), TelemetryError> {
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,sqlx=warn"));

    let result = match format {
        LogFormat::Json => tracing_subscriber::fmt()
            .json()
            .with_env_filter(filter)
            .try_init(),
        LogFormat::Pretty => tracing_subscriber::fmt().with_env_filter(filter).try_init(),
    };

    result.map_err(|err| TelemetryError(err.to_string()))
}
