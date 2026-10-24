//! «Планир» — модуль логирования.
//!
//! P0-T5: инициализация подписчика `tracing` (JSON в stdout для прода,
//! человекочитаемо для dev). P8-T2: маскирование персональных данных — формат
//! событий [`mask::MaskedFormat`] скрывает значения полей с «чувствительными»
//! именами (`tg_user_id`, `chat_id`, `email`, `transcript`, `text`, `title`).
//! Запись в файл с ротацией (`tracing-appender`) — чтобы логи пережили
//! рестарт/перезапуск контейнера: каталог из `LOG_DIR` (compose монтирует том),
//! ротация суточная, ограничение числа файлов.

pub mod mask;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use tracing_appender::rolling::RollingFileAppender;
use tracing_appender::rolling::Rotation;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// Сколько суточных файлов ротация удерживает на диске, старые удаляются.
const LOG_FILES_ROTATE: usize = 14;

use crate::config::{Config, LogFormat};
use mask::{MaskedFormat, Masker};

/// Ошибка инициализации логирования.
///
/// `tracing_subscriber::util::TryInitError` не реализует `std::error::Error`,
/// поэтому сохраняем его текстовое представление (в `Display`).
#[derive(Debug, thiserror::Error)]
#[error("не удалось инициализировать логирование: {0}")]
pub struct TelemetryError(String);

/// Инициализировать глобальный подписчик `tracing` с маскированием ПДн.
///
/// Фильтр берётся из `RUST_LOG`, иначе `info` (шум `sqlx` понижен до `warn`).
/// Два слоя: stdout (JSON для прода, человекочитаемо для dev) и файл
/// (`LOG_DIR`, суточная ротация) — **один и тот же** [`MaskedFormat`], поэтому
/// маскирование ПДн живёт в `event_format` и не обходится записью в файл: в
/// файле так же хэш/усение идентификаторов, а не сырые числа.
///
/// Повторный вызов вернёт ошибку — подписчик ставится один раз на процесс.
///
/// # Ошибки
/// [`TelemetryError`], если подписчик уже установлен. Если каталог логов
/// (`LOG_DIR`) не задан или файл нельзя открыть — не отказ: логи идут только в
/// stdout, о чём пишется предупреждение (каталог — внешние данные, обработка
/// без `expect`).
pub fn init(config: &Config) -> Result<(), TelemetryError> {
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,sqlx=warn"));

    let masker = Arc::new(Masker::from_config(config));
    if !masker.has_salt() {
        // Не отказ: без соли маска слабее (усечение вместо ключевого хэша), и об
        // этом надо узнать из лога, а не из документации.
        tracing::warn!(
            "PII_SALT не задан: идентификаторы в логах усекаются, а не хэшируются \
             (в проду соль обязательна — deploy/hardening.md)"
        );
    }

    let json = config.log_format == LogFormat::Json;

    // Слой stdout: тот же MaskedFormat, что и у файлового слоя — маскирование
    // не зависит от приёмника (writer).
    let stdout_layer = tracing_subscriber::fmt::layer()
        .event_format(MaskedFormat::new(masker.clone(), json))
        .with_writer(io::stdout);

    // Слой файла: тот же MaskedFormat (маскирование в event_format → не обходится),
    // ротация суточная (`Rotation::DAILY`) с ограничением числа файлов. Путь из
    // LOG_DIR — внешние данные: `builder().build()` возвращает `Result`, поэтому
    // плохой/несуществующий LOG_DIR не паничит процесс — остаются в stdout, о чём
    // предупреждение (без `expect`).
    let file_layer = match log_dir(config) {
        Some(dir) => RollingFileAppender::builder()
            .rotation(Rotation::DAILY)
            .filename_prefix("planner.log")
            .max_log_files(LOG_FILES_ROTATE)
            .build(&dir)
            .ok()
            .map(|appender| {
                tracing_subscriber::fmt::layer()
                    .event_format(MaskedFormat::new(masker, json))
                    .with_writer(appender)
            })
            .or_else(|| {
                tracing::warn!(
                    log_dir = %dir.to_string_lossy(),
                    "не удалось открыть файл логов — логи только в stdout"
                );
                None
            }),
        None => None,
    };

    // Один subscriber: фильтр + stdout (JSON для прода, человекочитаемо для
    // dev) + файл (та же MaskedFormat, суточная ротация). Повторный вызов
    // вернёт ошибку — подписчик ставится один раз на процесс.
    tracing_subscriber::registry()
        .with(filter)
        .with(stdout_layer)
        .with(file_layer)
        .try_init()
        .map_err(|err| TelemetryError(err.to_string()))
}

/// Каталог логов из `LOG_DIR` (clap-флаг / env). Пусто — только stdout.
/// Сам по себе каталог не создаёт запись в репозитории — его монтирует том
/// в `deploy/compose.yaml` (path вне контейнера).
fn log_dir(config: &Config) -> Option<PathBuf> {
    let path = config.log_dir.as_str().trim();
    if path.is_empty() {
        None
    } else {
        Some(PathBuf::from(path.to_owned()))
    }
}
