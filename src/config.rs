//! Конфигурация сервиса (P0-T5): CLI-флаги (clap) + переменные окружения.
//!
//! Секреты обёрнуты в [`Secret`]: `Debug`/`Display` печатают `[REDACTED]`,
//! значение доступно только через явный `expose()`. Так строка подключения и
//! токен бота не могут случайно попасть в лог, в панику или в HTTP-ответ.
//!
//! Файл `.env` подхватывается ТОЛЬКО вне продакшена (`PLANNIR_ENV` != `prod`).

use std::fmt;
use std::net::SocketAddr;
use std::str::FromStr;

use clap::{Parser, ValueEnum};
use secrecy::{ExposeSecret as _, SecretString};

/// Значение секрета: никогда не печатается в открытом виде.
#[derive(Clone)]
pub struct Secret(SecretString);

impl Secret {
    /// Обернуть значение.
    pub fn new(value: impl Into<String>) -> Self {
        Self(SecretString::from(value.into()))
    }

    /// Достать значение для подключения/заголовка (не для логов).
    pub fn expose(&self) -> &str {
        self.0.expose_secret()
    }
}

impl FromStr for Secret {
    type Err = std::convert::Infallible;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Ok(Self::new(value))
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

/// Формат логов.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum LogFormat {
    /// Структурированные JSON-строки (прод).
    Json,
    /// Человекочитаемый вывод (dev).
    Pretty,
}

/// Конфигурация приложения.
#[derive(Debug, Clone, Parser)]
#[command(
    name = "plannir",
    version,
    about = "«Планир» — планировщик задач в Telegram"
)]
pub struct Config {
    /// Адрес и порт HTTP-сервера.
    #[arg(long, env = "BIND_ADDR", default_value = "0.0.0.0:8080")]
    pub bind_addr: SocketAddr,

    /// Строка подключения к PostgreSQL.
    #[arg(long, env = "DATABASE_URL", hide_env_values = true)]
    pub database_url: Secret,

    /// Строка подключения к Redis.
    #[arg(
        long,
        env = "REDIS_URL",
        default_value = "redis://127.0.0.1:6379",
        hide_env_values = true
    )]
    pub redis_url: Secret,

    /// Токен бота Telegram (нужен боту/webhook-у; HTTP-каркасу не обязателен).
    #[arg(long, env = "TELEGRAM_BOT_TOKEN", hide_env_values = true)]
    pub telegram_bot_token: Option<Secret>,

    /// Формат логов: `json` (прод) или `pretty` (dev).
    #[arg(long, env = "LOG_FORMAT", default_value = "json")]
    pub log_format: LogFormat,
}

impl Config {
    /// Загрузить конфигурацию: `.env` (только вне прода) + CLI/переменные окружения.
    pub fn load() -> Self {
        if !is_production() {
            let _ = dotenv::dotenv();
        }
        Self::parse()
    }
}

/// Прод-режим включается явной переменной `PLANNIR_ENV`.
fn is_production() -> bool {
    matches!(
        std::env::var("PLANNIR_ENV").as_deref(),
        Ok("prod") | Ok("production")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config_from(args: &[&str]) -> Config {
        Config::parse_from(args)
    }

    #[test]
    fn secret_is_not_leaked_in_debug_or_display() {
        let secret = Secret::new("postgres://user:hunter2@db:5432/plannir");
        assert_eq!(format!("{secret:?}"), "[REDACTED]");
        assert_eq!(format!("{secret}"), "[REDACTED]");
        assert_eq!(secret.expose(), "postgres://user:hunter2@db:5432/plannir");
    }

    #[test]
    fn debug_of_config_does_not_contain_secret() {
        let config = config_from(&[
            "plannir",
            "--database-url",
            "postgres://user:hunter2@db:5432/plannir",
        ]);
        let rendered = format!("{config:?}");
        assert!(
            !rendered.contains("hunter2"),
            "секрет утёк в Debug: {rendered}"
        );
        assert!(rendered.contains("[REDACTED]"));
    }

    #[test]
    fn explicit_args_win_over_defaults() {
        let config = config_from(&[
            "plannir",
            "--database-url",
            "postgres://localhost/db",
            "--bind-addr",
            "127.0.0.1:9000",
            "--redis-url",
            "redis://example.invalid:6379",
            "--log-format",
            "pretty",
        ]);
        assert_eq!(config.bind_addr.port(), 9000);
        assert_eq!(config.redis_url.expose(), "redis://example.invalid:6379");
        assert_eq!(config.log_format, LogFormat::Pretty);
        assert!(config.telegram_bot_token.is_none());
    }

    /// Литералы по умолчанию видны только в чистом окружении: в CI задан
    /// `REDIS_URL`, и clap берёт его вместо `default_value` — это ожидаемое
    /// поведение (среда приоритетнее литерала), поэтому здесь пропускаем.
    #[test]
    fn defaults_apply_in_clean_environment() {
        let shadowed = ["BIND_ADDR", "REDIS_URL", "LOG_FORMAT"]
            .iter()
            .any(|name| std::env::var_os(name).is_some());
        if shadowed {
            eprintln!("[пропуск] в окружении заданы BIND_ADDR/REDIS_URL/LOG_FORMAT");
            return;
        }

        let config = config_from(&["plannir", "--database-url", "postgres://localhost/db"]);
        assert!(config.bind_addr.ip().is_unspecified());
        assert_eq!(config.bind_addr.port(), 8080);
        assert_eq!(config.redis_url.expose(), "redis://127.0.0.1:6379");
        assert_eq!(config.log_format, LogFormat::Json);
    }
}
