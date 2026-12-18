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
    // Прокси, которым доверяем заголовки. Записи — CIDR или одиночные адреса,
    // список задаётся одной переменной через запятую
    // (`TRUSTED_PROXY_CIDRS=10.0.0.0/8,127.0.0.1`) или повтором флага; порядок
    // записей значения не имеет — список проверяется целиком.
    // Доверие решает ровно один вопрос: входит ли сокет-пир запроса в одну из этих
    // подсетей. Если да — адрес клиента берём из заголовков прокси
    // (`X-Forwarded-For`: крайний правый валидный хоп, при его отсутствии
    // `X-Real-IP`); если нет — из `remote_addr` socket-соединения, заголовки
    // игнорируем.
    // Пусто — доверия заголовкам нет вовсе.
    #[arg(
        long,
        env = "TRUSTED_PROXY_CIDRS",
        default_value = "",
        value_delimiter = ','
    )]
    pub trusted_proxy_cidrs: Vec<String>,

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

    /// Имя бота Telegram без `@` — для deep link `https://t.me/<bot_username>?start=pwa_<request_id>`
    /// в ответе `POST /auth/pwa/start` (0.6.0-1). Не задано — deep link не собирается,
    /// клиент должен показать код/ссылку сами (см. docs/ops/pwa-tz.md §3.2).
    #[arg(long, env = "TELEGRAM_BOT_USERNAME")]
    pub telegram_bot_username: Option<String>,

    /// Формат логов: `json` (прод) или `pretty` (dev).
    #[arg(long, env = "LOG_FORMAT", default_value = "json")]
    pub log_format: LogFormat,

    /// Скрытый сегмент пути приёма апдейтов: 12 строчных hex-символов
    /// (`/webhook/<hex12>`, ТЗ §7). Задаётся вместе с секретом.
    #[arg(long, env = "WEBHOOK_PATH_TOKEN", hide_env_values = true)]
    pub webhook_path_token: Option<String>,

    /// Секрет webhook-а: Telegram присылает его в заголовке
    /// `X-Telegram-Bot-Api-Secret-Token` (ТЗ §7: 256 символов `A-Z0-9_-`).
    #[arg(long, env = "WEBHOOK_SECRET_TOKEN", hide_env_values = true)]
    pub webhook_secret_token: Option<Secret>,

    /// Публичный адрес сервиса (HTTPS, без пути) — для `setWebhook` при старте.
    #[arg(long, env = "WEBHOOK_PUBLIC_URL")]
    pub webhook_public_url: Option<String>,

    /// Публичный адрес Mini App (HTTPS, без пути) — ссылки в сообщениях бота:
    /// сама Mini App и политика обработки данных на том же хосте.
    #[arg(long, env = "MINI_APP_URL")]
    pub mini_app_url: Option<String>,

    /// Каталог со статикой Mini App (сборка Vite: `dist/index.html` +
    /// `dist/assets/…`). Отдаётся сервером как fallback: GET / → index.html,
    /// известный путь с расширением → файл, неизвестный путь с расширением → 404.
    /// Отсутствие каталога не блокирует старт — сервер стартует и отдаёт 404
    /// на всё (ту же статику отдаёт Caddy в проде, deploy/Caddyfile).
    #[arg(long, env = "STATIC_DIR", default_value = "web/dist")]
    pub static_dir: String,

    /// Каталог файлового логирования (запись в файл с ротацией, чтобы логи
    /// пережили рестарт/перездание контейнера, task t_f16d19ae). Пусто — только
    /// stdout (дефолт: файлогирование выключено — безопасно, логи в stdout).
    /// Каталог вне репозитории: в compose монтуируется томом под `LOG_DIR`
    /// (`deploy/compose.yaml`); в dev задаётся переменной/флагом.
    #[arg(long, env = "LOG_DIR", default_value = "")]
    pub log_dir: String,

    /// Telegram-чат оператора для служебных алертов (P6-T1b: переполнение
    /// очереди напоминаний). Не задан — алерт остаётся только в логе: молчаливое
    /// «отправлять некуда» лучше, чем падение.
    #[arg(long, env = "ADMIN_TG_ID")]
    pub admin_tg_id: Option<i64>,

    /// Список Telegram-идентификаторов операторов (P8-T2): доступ к
    /// `/api/v1/admin/*`. Задаётся через запятую (`ADMIN_TELEGRAM_IDS=1,2,3`,
    /// флаг `--admin-telegram-ids` — имя то же, что у переменной); одиночный
    /// `ADMIN_TG_ID` добавляется к этому списку.
    #[arg(
        long = "admin-telegram-ids",
        env = "ADMIN_TELEGRAM_IDS",
        value_delimiter = ','
    )]
    pub admin_tg_ids: Vec<i64>,

    /// ID Telegram-чата владельца для уведомления о новой заявке (0.5.0-1, §8
    /// ТЗ). По умолчанию — первый id из `ADMIN_TELEGRAM_IDS`. Явное значение
    /// приоритетнее.
    #[arg(long, env = "FEEDBACK_NOTIFY_CHAT_ID")]
    pub feedback_notify_chat_id: Option<i64>,

    /// Соль ключевого хэша для маскирования ПДн в логах (P8-T2). Не задана —
    /// идентификаторы усекаются (слабее), старт пишет предупреждение; в проде
    /// соль обязательна (`deploy/hardening.md`).
    #[arg(long, env = "PII_SALT", hide_env_values = true)]
    pub pii_salt: Option<Secret>,

    /// Зарегистрировать webhook в Telegram при старте (`setWebhook`) и работать.
    #[arg(long, env = "REGISTER_WEBHOOK", action = clap::ArgAction::SetTrue)]
    pub register_webhook: bool,

    /// Применить миграции к базе и **завершиться** (HTTP-сервер не стартует).
    /// Отдельный шаг деплоя до запуска приложения (ТЗ § P9-T1: «миграции
    /// отдельным шагом до старта новой версии»). Флаг намеренно не привязан к
    /// переменной окружения: это разовая команда, а не постоянное поведение.
    #[arg(long, action = clap::ArgAction::SetTrue)]
    pub migrate: bool,

    /// Адрес S3-совместимого хранилища (MinIO dev: `http://minio:9000`, P4-T2).
    /// Без него (или без `S3_BUCKET`) приём аудио выключен.
    #[arg(long, env = "S3_ENDPOINT_URL")]
    pub s3_endpoint_url: Option<String>,

    /// Регион S3 — значение уже закреплено в `deploy/compose.yaml` (`us-east-1`).
    #[arg(long, env = "S3_REGION", default_value = "us-east-1")]
    pub s3_region: String,

    /// Имя **приватного** бакета для аудио (`deploy/compose.yaml`: `plannir-audio`).
    #[arg(long, env = "S3_BUCKET")]
    pub s3_bucket: Option<String>,

    /// STT-провайдер: `local` (whisper-сервер, дефолт) или `openai` (внешний API).
    #[arg(long, env = "STT_PROVIDER", default_value = "local")]
    pub stt_provider: crate::voice::stt::SttProviderKind,

    /// Ключ STT-провайдера (обязателен для `openai`; `local` обычно без ключа).
    /// Никогда не печатается: `Secret` в `Debug`/`Display` даёт `[REDACTED]`.
    #[arg(long, env = "STT_API_KEY", hide_env_values = true)]
    pub stt_api_key: Option<Secret>,

    /// Базовый адрес STT-провайдера (`/audio/transcriptions` добавляется в код).
    #[arg(long, env = "STT_BASE_URL", default_value = "http://127.0.0.1:8081/v1")]
    pub stt_base_url: String,

    /// Имя модели (применяется к вышестоящему провайдеру как есть).
    #[arg(long, env = "STT_MODEL", default_value = "whisper-1")]
    pub stt_model: String,

    /// Язык распознавания.
    #[arg(long, env = "STT_LANGUAGE", default_value = "ru")]
    pub stt_language: String,

    /// Таймаут обращения к провайдеру, секунд.
    #[arg(long, env = "STT_TIMEOUT_SECS", default_value_t = 60u64)]
    pub stt_timeout_secs: u64,

    /// Извлечение полей задачи: `none` (деградация до `title = текст`, дефолт)
    /// или `llm` (внешняя модель по JSON-схеме).
    #[arg(long, env = "EXTRACT_PROVIDER", default_value = "none")]
    pub extract_provider: crate::voice::extract::ExtractProviderKind,

    /// Ключ LLM-провайдера (обязателен для `llm`). Никогда не печатается.
    #[arg(long, env = "EXTRACT_API_KEY", hide_env_values = true)]
    pub extract_api_key: Option<Secret>,

    /// Базовый адрес LLM (`/chat/completions` добавляется в код).
    #[arg(
        long,
        env = "EXTRACT_BASE_URL",
        default_value = "http://127.0.0.1:8082/v1"
    )]
    pub extract_base_url: String,

    /// Имя модели для извлечения (передаётся провайдеру как есть).
    #[arg(long, env = "EXTRACT_MODEL", default_value = "qwen2.5-7b-instruct")]
    pub extract_model: String,

    /// Таймаут обращения к модели, секунд.
    #[arg(long, env = "EXTRACT_TIMEOUT_SECS", default_value_t = 30u64)]
    pub extract_timeout_secs: u64,
}

impl Config {
    /// Загрузить конфигурацию: `.env` (только вне прода) + CLI/переменные окружения.
    pub fn load() -> Self {
        if !is_production() {
            let _ = dotenv::dotenv();
        }
        Self::parse()
    }

    /// ID чата владельца для уведомления о новой заявке (0.5.0-1, §8).
    ///
    /// Явное `FEEDBACK_NOTIFY_CHAT_ID` приоритетнее; иначе — первый id из
    /// списка операторов (`ADMIN_TELEGRAM_IDS` + одиночный `ADMIN_TG_ID`, дедуп).
    pub fn feedback_notify_chat_id(&self) -> Option<i64> {
        if let Some(id) = self.feedback_notify_chat_id {
            return Some(id);
        }
        let mut ids = self.admin_tg_ids.clone();
        if let Some(id) = self.admin_tg_id
            && !ids.contains(&id)
        {
            ids.push(id);
        }
        ids.first().copied()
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
    use std::sync::{Mutex, MutexGuard, OnceLock};

    fn config_from(args: &[&str]) -> Config {
        Config::parse_from(args)
    }

    /// Тесты читают и временно пишут переменные окружения (clap читает поля
    /// конфига из env), а `cargo test` гоняет их параллельно в одном процессе.
    /// Мьютекс сериализует тесты, обращающиеся к окружению, чтобы запись не
    /// затекла в параллельных читателей. Держать его надо, пока жив
    /// `EnvGuard` — см. примечание к `EnvGuard`.
    fn locked_env() -> MutexGuard<'static, ()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(Mutex::default)
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    /// Изолирует переменную окружения на время теста (RAII): переопределяет
    /// значение и при выходе из scope — в том числе при панике — восстанавливает
    /// исходное (или удаляет переменную, если её не было). Guard сам не берёт
    /// мьютекс — тест обязан удерживать `locked_env()`, пока жив guard, иначе
    /// запись затечёт в параллельных читателей. Поэтому `EnvGuard` создаётся
    /// после `let _lock = locked_env();` и живёт до его конца.
    struct EnvGuard {
        name: &'static str,
        prev: Option<String>,
    }

    impl EnvGuard {
        /// Переопределить `name` значением `value`. Вызывать с удержанным
        /// `locked_env()`, иначе запись затечёт в параллельных читателей.
        fn set(name: &'static str, value: &str) -> Self {
            let prev = std::env::var_os(name).map(|v| v.to_string_lossy().into_owned());
            // SAFETY: тест удерживает `locked_env()` — окружение изолировано.
            unsafe { std::env::set_var(name, value) };
            Self { name, prev }
        }

        /// Удалить `name` (восстановить отсутствие переменной). Вызывать с
        /// удержанным `locked_env()`.
        fn unset(name: &'static str) -> Self {
            let prev = std::env::var_os(name).map(|v| v.to_string_lossy().into_owned());
            // SAFETY: тест удерживает `locked_env()` — окружение изолировано.
            unsafe { std::env::remove_var(name) };
            Self { name, prev }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            match self.prev.take() {
                Some(v) => {
                    // SAFETY: тест удерживает `locked_env()` до конца scope.
                    unsafe { std::env::set_var(self.name, v) }
                }
                None => {
                    // SAFETY: см. выше.
                    unsafe { std::env::remove_var(self.name) }
                }
            }
        }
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

    /// Явно переданные аргументы перекрывают и дефолты, и переменные окружения.
    /// Утверждение `telegram_bot_token.is_none()` осмысленно только в чистом
    /// окружении: `config_from` читает `TELEGRAM_BOT_TOKEN` из env (clap
    /// `env =`), а слот агента, запущенный с поднятым Telegram-шлюзом, эту
    /// переменную экспортирует — и проверка «не задан → None» падала. Поэтому
    /// переменную изолируем на время теста (восстановление — при выходе из
    /// scope, в том числе при панике).
    #[test]
    fn explicit_args_win_over_defaults() {
        let _lock = locked_env();
        let _token_env = EnvGuard::unset("TELEGRAM_BOT_TOKEN");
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

    /// Литералы по умолчанию проверяем в изолированном окружении: `bind_addr`,
    /// `redis_url` и `log_format` читаются из env (clap `env =`), и если слот
    /// агента или CI задали эти переменные, литерал `default_value` перекрывается.
    /// Раньше тест «пропускался» при их заданности — а значит в CI он ничего не
    /// проверял (гейт считает `[пропуск]` и падает). Теперь переменные изолируем
    /// (удаляем на время теста, восстанавливаем при выходе из scope) и дефолты
    /// проверяются всегда.
    #[test]
    fn defaults_apply_in_clean_environment() {
        let _lock = locked_env();
        let _env = [
            EnvGuard::unset("BIND_ADDR"),
            EnvGuard::unset("REDIS_URL"),
            EnvGuard::unset("LOG_FORMAT"),
        ];

        let config = config_from(&["plannir", "--database-url", "postgres://localhost/db"]);
        assert!(config.bind_addr.ip().is_unspecified());
        assert_eq!(config.bind_addr.port(), 8080);
        assert_eq!(config.redis_url.expose(), "redis://127.0.0.1:6379");
        assert_eq!(config.log_format, LogFormat::Json);
    }

    #[test]
    fn trusted_proxy_cidrs_split_by_comma_and_repeat_flag() {
        let _lock = locked_env();
        let _env = EnvGuard::unset("TRUSTED_PROXY_CIDRS");

        // Развёртывание задаёт список одной переменной — он обязан разобраться
        // в несколько записей (иначе ни одна подсеть не доверенная и фича молчит).
        let _env_comma = EnvGuard::set("TRUSTED_PROXY_CIDRS", "10.0.0.0/8,127.0.0.1/32");
        let from_env = config_from(&["plannir", "--database-url", "postgres://localhost/db"]);
        assert_eq!(from_env.trusted_proxy_cidrs, ["10.0.0.0/8", "127.0.0.1/32"]);

        // Тот же список повтором флага.
        let from_args = config_from(&[
            "plannir",
            "--database-url",
            "postgres://localhost/db",
            "--trusted-proxy-cidrs",
            "10.0.0.0/8",
            "--trusted-proxy-cidrs",
            "127.0.0.1/32",
        ]);
        assert_eq!(
            from_args.trusted_proxy_cidrs,
            ["10.0.0.0/8", "127.0.0.1/32"]
        );

        // Ни переменной, ни флага — доверенных прокси нет.
        drop(_env_comma);
        let none = config_from(&["plannir", "--database-url", "postgres://localhost/db"]);
        assert!(none.trusted_proxy_cidrs.iter().all(String::is_empty));
    }

    /// Приёмка карты: переменная `BIND_ADDR` читается и разбирается как
    /// `SocketAddr` (точный адрес с хостом и портом). До неё `deploy/compose.yaml`
    /// и `Dockerfile` задавали `PORT`, а код читал `BIND_ADDR` — совпадение
    /// держалось только на одинаковом дефолте 8080, и запуск с `PORT=8123`
    /// молча поднимался на 8080 (см. «Находки» в docs/tasks/P7-T1.md). После
    /// правки единая переменная — `BIND_ADDR`; значение с адресом гарантированно
    /// попадает в конфиг.
    #[test]
    fn static_dir_defaults_to_web_dist_and_reads_override() {
        let _lock = locked_env();
        let _env = EnvGuard::unset("STATIC_DIR");

        // Дефолт читается из литерала `default_value`.
        let bare = config_from(&["plannir", "--database-url", "postgres://localhost/db"]);
        assert_eq!(bare.static_dir, "web/dist");

        // Переменная окружения перекрывает дефолт.
        let override_env = config_from(&[
            "plannir",
            "--database-url",
            "postgres://localhost/db",
            "--static-dir",
            "some/other/dir",
        ]);
        assert_eq!(override_env.static_dir, "some/other/dir");
    }

    /// Каталог логов `LOG_DIR` по умолчанию пуст — файлогирование выключено
    /// (только stdout), а задаётся переменной или флагом. Дефолт осмысленно
    /// проверяем в изолированном окружении: `LOG_DIR` читается из env (clap
    /// `env =`) и затеняет литерал `default_value = ""`.
    #[test]
    fn log_dir_is_empty_by_default_and_reads_override() {
        let _lock = locked_env();
        let _env = EnvGuard::unset("LOG_DIR");

        // По умолчанию — пустая строка: файлогирование выключено.
        let bare = config_from(&["plannir", "--database-url", "postgres://localhost/db"]);
        assert_eq!(bare.log_dir, "");

        // Переменная окружения и флаг переопределяют дефолт.
        let override_env = config_from(&[
            "plannir",
            "--database-url",
            "postgres://localhost/db",
            "--log-dir",
            "/var/log/planner",
        ]);
        assert_eq!(override_env.log_dir, "/var/log/planner");
    }

    #[test]
    fn bind_addr_is_read_from_env() {
        let _lock = locked_env();
        // Значения демонстративно с адресом и нестандартным портом, чтобы
        // проверить разбор, а не дефолт. Восстановление — в `EnvGuard` при
        // выходе из scope (в том числе при панике), мьютекс держит `_lock`.
        let _bind_env = EnvGuard::set("BIND_ADDR", "0.0.0.0:8123");
        let config = config_from(&["plannir", "--database-url", "postgres://localhost/db"]);
        assert_eq!(
            config.bind_addr,
            SocketAddr::from_str("0.0.0.0:8123").unwrap()
        );
    }

    #[test]
    fn webhook_settings_are_read_from_args() {
        let config = config_from(&[
            "plannir",
            "--database-url",
            "postgres://localhost/db",
            "--webhook-path-token",
            "0123456789ab",
            "--webhook-secret-token",
            "fixture-webhook-secret",
            "--webhook-public-url",
            "https://planner.example.com",
            "--register-webhook",
        ]);
        assert_eq!(config.webhook_path_token.as_deref(), Some("0123456789ab"));
        assert_eq!(
            config.webhook_secret_token.as_ref().map(Secret::expose),
            Some("fixture-webhook-secret")
        );
        assert_eq!(
            config.webhook_public_url.as_deref(),
            Some("https://planner.example.com")
        );
        assert!(config.register_webhook, "флаг включён явно");
        assert!(
            !format!("{config:?}").contains("fixture-webhook-secret"),
            "секрет webhook-а не печатается в Debug"
        );
    }

    #[test]
    fn s3_settings_are_read_from_args_and_default_region() {
        let _lock = locked_env();
        // `bare`-проверки (`is_none`) и дефолт региона осмысленны только в
        // изолированном окружении: `S3_ENDPOINT_URL`/`S3_BUCKET`/`S3_REGION`
        // читаются из env (clap `env =`) и затеняют литералы.
        let _env = [
            EnvGuard::unset("S3_ENDPOINT_URL"),
            EnvGuard::unset("S3_BUCKET"),
            EnvGuard::unset("S3_REGION"),
        ];
        let config = config_from(&[
            "plannir",
            "--database-url",
            "postgres://localhost/db",
            "--s3-endpoint-url",
            "http://minio:9000",
            "--s3-bucket",
            "plannir-audio",
        ]);
        assert_eq!(config.s3_endpoint_url.as_deref(), Some("http://minio:9000"));
        assert_eq!(config.s3_bucket.as_deref(), Some("plannir-audio"));
        assert_eq!(config.s3_region, "us-east-1", "регион по умолчанию");

        let bare = config_from(&["plannir", "--database-url", "postgres://localhost/db"]);
        assert!(bare.s3_endpoint_url.is_none());
        assert!(bare.s3_bucket.is_none());
    }

    /// Умолчания webhook-а (все `Option`-поля `None`, `register_webhook=false`)
    /// осмысленны только в изолированном окружении: переменные читаются из env
    /// (clap `env =`) и затеняют `None`/`false`. Раньше тест «пропускался» при
    /// их заданности, а теперь изолируем переменные и проверяем всегда.
    #[test]
    fn webhook_defaults_to_disabled() {
        let _lock = locked_env();
        let _env = [
            EnvGuard::unset("WEBHOOK_PATH_TOKEN"),
            EnvGuard::unset("WEBHOOK_SECRET_TOKEN"),
            EnvGuard::unset("WEBHOOK_PUBLIC_URL"),
            EnvGuard::unset("REGISTER_WEBHOOK"),
        ];

        let config = config_from(&["plannir", "--database-url", "postgres://localhost/db"]);
        assert!(config.webhook_path_token.is_none());
        assert!(config.webhook_secret_token.is_none());
        assert!(config.webhook_public_url.is_none());
        assert!(
            !config.register_webhook,
            "по умолчанию webhook не регистрируется"
        );
    }
}
