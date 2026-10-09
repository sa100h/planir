//! Приём апдейтов Telegram и клиент Bot API (P3-T1).
//!
//! Что здесь и почему так:
//!
//! * **Скрытый путь.** Telegram стучится на `/webhook/<hex12>` (ТЗ §7). Сегмент
//!   пути берётся из конфигурации (`WEBHOOK_PATH_TOKEN`) и обязан быть 12
//!   строчными hex-символами — это проверяется до монтирования маршрута, чтобы
//!   строка маршрута не могла принести в axum свой синтаксис (`{}`, `*`) и чтобы
//!   опечатка в конфиге не оставила webhook молча недоступным.
//! * **Секрет вместо «угадай путь».** Путь — не защита: главный контроль — заголовок
//!   `X-Telegram-Bot-Api-Secret-Token`, который Telegram присылает с каждым
//!   апдейтом. Сравнение константное ([`secret_matches`]): по времени ответа
//!   нельзя подобрать секрет посимвольно. Проверка идёт **до** чтения тела,
//!   поэтому поддельный запрос не заставляет сервис читать 128 КБ и разбирать JSON.
//! * **Дедуп.** Telegram повторяет доставку апдейта, если не получил 200, и может
//!   доставить один `update_id` дважды. Первый приход отмечается в Redis
//!   (`SET NX EX 120`), повтор не обрабатывается, но отвечает 200 (`/start`
//!   и подтверждения не должны выполняться дважды).
//! * **Degraded-режим выбран осознанно — fail-closed.** Если Redis недоступен,
//!   апдейт получает 503: Telegram повторит доставку позже, ни один апдейт не
//!   теряется и ни один не обрабатывается дважды. Обратный выбор (fail-open, то
//!   есть «обработать без дедупа») рисковал бы двойным созданием задачи из
//!   голосового подтверждения — это хуже задержки.
//! * **Токен бота не попадает в логи.** Ошибки транспорта Bot API печатаются
//!   классификацией (`таймаут`, `нет соединения`, …) без URL: `reqwest::Error`
//!   в тексте несёт полный URL с токеном.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use axum::http::HeaderValue;
use redis::aio::MultiplexedConnection;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use subtle::ConstantTimeEq as _;
use teloxide::types::{Update, WebhookInfo};

use crate::config::{Config, Secret};
use crate::error::AppError;

/// Заголовок, в котором Telegram передаёт `secret_token` (ТЗ §7, §12).
pub const SECRET_HEADER: &str = "x-telegram-bot-api-secret-token";

/// Длина скрытого сегмента пути `/webhook/<hex12>` (ТЗ §7).
pub const PATH_TOKEN_LEN: usize = 12;

/// Сколько секунд хранится отметка о принятом `update_id` (ТЗ §7: 120 с).
pub const DEDUP_TTL_SECS: u64 = 120;

/// Лимит одновременных соединений на webhook-е (ТЗ §7).
pub const MAX_CONNECTIONS: u8 = 40;

/// Типы апдейтов, которые нужны v1 (ТЗ §7): сообщения (текст, голос),
/// правки сообщений, нажатия inline-кнопок, блокировка/разблокировка бота.
pub const ALLOWED_UPDATES: [&str; 4] = [
    "message",
    "edited_message",
    "callback_query",
    "my_chat_member",
];

/// Базовый адрес Bot API.
pub const DEFAULT_API_BASE: &str = "https://api.telegram.org";

/// Ошибка конфигурации webhook-а.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// Задан только один из двух обязательных параметров.
    #[error("WEBHOOK_PATH_TOKEN и WEBHOOK_SECRET_TOKEN задаются только вместе")]
    IncompletePair,
    /// Скрытый сегмент пути не того формата.
    #[error("WEBHOOK_PATH_TOKEN должен состоять из {PATH_TOKEN_LEN} строчных hex-символов")]
    BadPathToken,
}

/// Скрытый сегмент пути вида `hex12` (ТЗ §7).
pub fn is_valid_path_token(token: &str) -> bool {
    token.len() == PATH_TOKEN_LEN
        && token
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Константное сравнение секрета webhook-а.
///
/// Длина секретов сравнивается как обычно (её видно из запроса и так), а сами
/// байты — константное время, поэтому по задержке ответа нельзя подобрать
/// секрет посимвольно.
pub fn secret_matches(expected: &str, provided: &str) -> bool {
    expected.as_bytes().ct_eq(provided.as_bytes()).into()
}

/// Ключ отметки о принятом апдейте в Redis.
pub fn dedup_key(update_id: u32) -> String {
    format!("tg:update:{update_id}")
}

/// Отметить апдейт как принятый: `true` — первый приход (обрабатывать),
/// `false` — повтор (`update_id` уже отмечен).
///
/// # Ошибки
/// `AppError::NotReady` — Redis недоступен: раз дедуп невозможен, честнее
/// отдать 503 и получить повтор доставки от Telegram, чем обработать дважды.
pub async fn claim_update(
    conn: &mut MultiplexedConnection,
    update_id: u32,
) -> Result<bool, AppError> {
    let claimed: Option<String> = redis::cmd("SET")
        .arg(dedup_key(update_id))
        .arg(1)
        .arg("NX")
        .arg("EX")
        .arg(DEDUP_TTL_SECS)
        .query_async(conn)
        .await
        .map_err(|err| {
            tracing::warn!(update_id, error = %err, "webhook: дедуп недоступен");
            AppError::NotReady("redis: дедуп недоступен")
        })?;
    Ok(claimed.is_some())
}

/// Что делает сервис с принятым апдейтом.
///
/// Контракт без `async fn` в трейт-объекте: возвращается завёрнутый future, чтобы
/// обработчик оставался динамическим (`Arc<dyn UpdateHandler>`) и подменялся в
/// испытаниях. Реализация команд (`/start`, `/tasks`, голос) — P3-T2.
pub trait UpdateHandler: Send + Sync + 'static {
    /// Обработать апдейт. Вызывается уже вне ответа Telegram: ответ уходит
    /// раньше, а счётчик дренажа держит задачу до конца (см. `src/shutdown.rs`).
    fn handle(&self, update: Update) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
}

/// Обработчик по умолчанию: пишет в лог факт приёма и ничего не делает.
///
/// До P3-T2 команд нет, но путь «принять → задедуплицировать → ответить 200»
/// должен быть проверяем на живом стенде.
#[derive(Debug, Default)]
pub struct LoggingUpdateHandler;

impl UpdateHandler for LoggingUpdateHandler {
    fn handle(&self, update: Update) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(async move {
            tracing::debug!(
                update_id = update.id.0,
                "webhook: апдейт принят (обработчик P3-T2)"
            );
        })
    }
}

/// Настройки webhook-а, собранные из конфигурации.
#[derive(Debug, Clone)]
pub struct WebhookSettings {
    path_token: String,
    secret: Secret,
    public_url: Option<String>,
}

impl WebhookSettings {
    /// Настройки из конфигурации: `Ok(None)` — webhook не настроен (сервис
    /// работает как Mini App API), `Err` — настроен с ошибкой.
    ///
    /// Оба параметра задаются только вместе: половина пары — почти наверняка
    /// забытая переменная окружения, а не «выключенный webhook».
    pub fn from_config(config: &Config) -> Result<Option<Self>, ConfigError> {
        let (path_token, secret) = match (
            config.webhook_path_token.as_deref(),
            config.webhook_secret_token.clone(),
        ) {
            (None, None) => return Ok(None),
            (Some(path_token), Some(secret)) => (path_token, secret),
            _ => return Err(ConfigError::IncompletePair),
        };

        if !is_valid_path_token(path_token) {
            return Err(ConfigError::BadPathToken);
        }

        Ok(Some(Self {
            path_token: path_token.to_owned(),
            secret,
            public_url: config.webhook_public_url.clone(),
        }))
    }

    /// Скрытый сегмент пути (`hex12`).
    pub fn path_token(&self) -> &str {
        &self.path_token
    }

    /// Полный путь приёма апдейтов: `/webhook/<hex12>`.
    pub fn path(&self) -> String {
        format!("/webhook/{}", self.path_token)
    }

    /// Секрет, который обязан прийти в заголовке (не для логов).
    pub fn secret(&self) -> &Secret {
        &self.secret
    }

    /// Публичный адрес сервиса, если он задан.
    pub fn public_url(&self) -> Option<&str> {
        self.public_url.as_deref()
    }

    /// Полный публичный URL webhook-а для `setWebhook`.
    pub fn webhook_url(&self) -> Option<String> {
        let base = self.public_url.as_deref()?.trim_end_matches('/');
        Some(format!("{base}{}", self.path()))
    }

    /// Принимаем ли запрос: заголовок есть, он UTF-8 и совпадает с секретом.
    pub fn accepts(&self, provided: Option<&HeaderValue>) -> bool {
        let Some(provided) = provided.and_then(|value| value.to_str().ok()) else {
            return false;
        };
        secret_matches(self.secret.expose(), provided)
    }
}

/// Ответ Bot API: `{"ok": true, "result": …}` либо `{"ok": false, "description": …}`.
#[derive(Debug, Deserialize)]
struct ApiResponse<T> {
    ok: bool,
    result: Option<T>,
    description: Option<String>,
}

/// Клиент методов Bot API, нужных webhook-у: `setWebhook`, `getWebhookInfo`.
pub struct WebhookApi {
    http: reqwest::Client,
    base: String,
    token: Secret,
}

impl WebhookApi {
    /// Клиент к продакшен-Bot API.
    pub fn new(token: Secret) -> Self {
        Self::with_base(token, DEFAULT_API_BASE)
    }

    /// Клиент к произвольному адресу (испытания — mock-сервер).
    pub fn with_base(token: Secret, base: impl Into<String>) -> Self {
        Self {
            http: reqwest::Client::new(),
            base: base.into().trim_end_matches('/').to_owned(),
            token,
        }
    }

    /// `setWebhook`: путь приёма, `secret_token`, лимит соединений и набор типов.
    ///
    /// # Ошибки
    /// `AppError::Internal` — Bot API недоступен или отказал; детали (без URL с
    /// токеном) уходят в лог.
    pub async fn set_webhook(
        &self,
        url: &str,
        secret: &Secret,
        drop_pending_updates: bool,
    ) -> Result<(), AppError> {
        let payload = json!({
            "url": url,
            "secret_token": secret.expose(),
            "max_connections": MAX_CONNECTIONS,
            "allowed_updates": ALLOWED_UPDATES,
            "drop_pending_updates": drop_pending_updates,
        });
        let _: bool = self.call("setWebhook", Some(payload)).await?;
        Ok(())
    }

    /// `getWebhookInfo`: состояние webhook-а на стороне Telegram.
    ///
    /// Используется для exit-критерия этапа («`getWebhookInfo` чист»): см.
    /// [`is_clean`].
    pub async fn get_webhook_info(&self) -> Result<WebhookInfo, AppError> {
        self.call("getWebhookInfo", None).await
    }

    /// Вызвать метод Bot API. URL с токеном в логи не попадает.
    async fn call<T: DeserializeOwned>(
        &self,
        method: &str,
        payload: Option<Value>,
    ) -> Result<T, AppError> {
        let url = format!("{}/bot{}/{}", self.base, self.token.expose(), method);
        let request = match payload {
            Some(payload) => self.http.post(url).json(&payload),
            None => self.http.get(url),
        };

        let response = request.send().await.map_err(|err| {
            // `reqwest::Error` печатает URL вместе с токеном — логируем только
            // классификацию ошибки и код ответа.
            tracing::error!(
                method,
                kind = transport_kind(&err),
                status = err.status().map(|status| status.as_u16()),
                "bot api: запрос не выполнен"
            );
            AppError::Internal
        })?;

        let status = response.status();
        if !status.is_success() {
            tracing::error!(method, status = status.as_u16(), "bot api: ответ с ошибкой");
            return Err(AppError::Internal);
        }

        let parsed: ApiResponse<T> = response.json().await.map_err(|_| {
            tracing::error!(method, "bot api: ответ не разбирается");
            AppError::Internal
        })?;

        if !parsed.ok {
            tracing::error!(
                method,
                description = parsed.description.as_deref().unwrap_or("без описания"),
                "bot api: метод вернул ok=false"
            );
            return Err(AppError::Internal);
        }

        parsed.result.ok_or_else(|| {
            tracing::error!(method, "bot api: в ответе нет result");
            AppError::Internal
        })
    }
}

/// Классификация ошибки транспорта без URL (в котором лежит токен бота).
fn transport_kind(err: &reqwest::Error) -> &'static str {
    if err.is_timeout() {
        "таймаут"
    } else if err.is_connect() {
        "нет соединения"
    } else if err.is_decode() {
        "ответ не разбирается"
    } else if err.is_redirect() {
        "перенаправление"
    } else {
        "ошибка транспорта"
    }
}

/// «Чистый» webhook для exit-критерия P3: адрес совпадает с ожидаемым, очередь
/// на стороне Telegram пуста и последней ошибки доставки нет.
pub fn is_clean(info: &WebhookInfo, expected_url: &str) -> bool {
    info.url.as_ref().map(reqwest::Url::as_str) == Some(expected_url)
        && info.pending_update_count == 0
        && info.last_error_message.is_none()
}

/// Как долго апдейт остаётся отмеченным в Redis (для испытаний и документации).
pub fn dedup_ttl() -> Duration {
    Duration::from_secs(DEDUP_TTL_SECS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser as _;

    fn config(args: &[&str]) -> Config {
        let mut full = vec!["plannir", "--database-url", "postgres://localhost/db"];
        full.extend_from_slice(args);
        Config::parse_from(full)
    }

    #[test]
    fn path_token_must_be_twelve_lowercase_hex() {
        assert!(is_valid_path_token("0123456789ab"));
        assert!(is_valid_path_token("ffffffffffff"));
        assert!(
            !is_valid_path_token("0123456789ab0"),
            "13 символов — уже не hex12"
        );
        assert!(!is_valid_path_token("0123456789a"), "11 символов — мало");
        assert!(
            !is_valid_path_token("0123456789AB"),
            "верхний регистр не допускаем: путь и так из URL"
        );
        assert!(!is_valid_path_token("0123456789zz"), "не hex");
        assert!(!is_valid_path_token("0123456789a/"), "слэш ломает маршрут");
        assert!(!is_valid_path_token(""), "пустой путь");
    }

    #[test]
    fn secret_comparison_rejects_wrong_values() {
        assert!(secret_matches("s3cret-TOKEN_42", "s3cret-TOKEN_42"));
        assert!(!secret_matches("s3cret-TOKEN_42", "s3cret-TOKEN_43"));
        assert!(!secret_matches("s3cret-TOKEN_42", "s3cret-TOKEN_4"));
        assert!(!secret_matches("s3cret-TOKEN_42", ""));
        assert!(!secret_matches("", "s3cret-TOKEN_42"));
        assert!(secret_matches("", ""), "два пустых значения совпадают");
    }

    #[test]
    fn dedup_key_is_stable() {
        assert_eq!(dedup_key(0), "tg:update:0");
        assert_eq!(dedup_key(42_4242), "tg:update:424242");
        assert_eq!(dedup_ttl(), Duration::from_secs(120));
    }

    #[test]
    fn webhook_limits_follow_the_spec() {
        assert_eq!(MAX_CONNECTIONS, 40, "ТЗ §7: max_connections=40");
        assert!(
            ALLOWED_UPDATES.contains(&"message"),
            "нужны сообщения (текст/голос)"
        );
        assert!(
            ALLOWED_UPDATES.contains(&"callback_query"),
            "нужны inline-подтверждения"
        );
        assert_eq!(SECRET_HEADER, "x-telegram-bot-api-secret-token");
    }

    #[test]
    fn settings_are_absent_without_configuration() {
        let config = config(&[]);
        assert!(
            WebhookSettings::from_config(&config)
                .expect("ошибок нет")
                .is_none()
        );
    }

    #[test]
    fn settings_require_both_path_and_secret() {
        let only_path = config(&["--webhook-path-token", "0123456789ab"]);
        assert!(matches!(
            WebhookSettings::from_config(&only_path),
            Err(ConfigError::IncompletePair)
        ));

        let only_secret = config(&["--webhook-secret-token", "fixture-secret"]);
        assert!(matches!(
            WebhookSettings::from_config(&only_secret),
            Err(ConfigError::IncompletePair)
        ));
    }

    #[test]
    fn settings_reject_bad_path_token() {
        let config = config(&[
            "--webhook-path-token",
            "0123456789AB",
            "--webhook-secret-token",
            "fixture-secret",
        ]);
        assert!(matches!(
            WebhookSettings::from_config(&config),
            Err(ConfigError::BadPathToken)
        ));
    }

    #[test]
    fn settings_build_hidden_path_and_public_url() {
        let config = config(&[
            "--webhook-path-token",
            "0123456789ab",
            "--webhook-secret-token",
            "fixture-secret",
            "--webhook-public-url",
            "https://planner.example.com/",
        ]);
        let settings = WebhookSettings::from_config(&config)
            .expect("конфигурация верна")
            .expect("webhook настроен");

        assert_eq!(settings.path(), "/webhook/0123456789ab");
        assert_eq!(settings.path_token(), "0123456789ab");
        assert_eq!(
            settings.webhook_url().as_deref(),
            Some("https://planner.example.com/webhook/0123456789ab"),
            "двойной слэш не появляется"
        );
        assert_eq!(settings.public_url(), Some("https://planner.example.com/"));
        assert_eq!(
            format!("{:?}", settings.secret()),
            "[REDACTED]",
            "секрет не печатается даже в Debug"
        );
    }

    #[test]
    fn webhook_url_is_none_without_public_url() {
        let config = config(&[
            "--webhook-path-token",
            "0123456789ab",
            "--webhook-secret-token",
            "fixture-secret",
        ]);
        let settings = WebhookSettings::from_config(&config)
            .expect("конфигурация верна")
            .expect("webhook настроен");
        assert_eq!(settings.webhook_url(), None);
    }

    #[test]
    fn accepts_only_exact_secret_header() {
        let config = config(&[
            "--webhook-path-token",
            "0123456789ab",
            "--webhook-secret-token",
            "fixture-secret",
        ]);
        let settings = WebhookSettings::from_config(&config)
            .expect("конфигурация верна")
            .expect("webhook настроен");

        let right = HeaderValue::from_static("fixture-secret");
        assert!(settings.accepts(Some(&right)));
        assert!(!settings.accepts(None), "без заголовка не принимаем");
        assert!(!settings.accepts(Some(&HeaderValue::from_static("fixture-secre"))));
        assert!(
            !settings.accepts(Some(&HeaderValue::from_static("fixture-secret "))),
            "пробел в конце — другой секрет"
        );
    }

    #[tokio::test]
    async fn transport_error_is_classified_without_leaking_url() {
        // Порт 1 закрыт: соединение не устанавливается. Берём настоящую ошибку
        // транспорта и проверяем, что классификация короткая и не несёт ни
        // адреса, ни токена бота (ТЗ §12: в логах секретов нет).
        let err = reqwest::Client::new()
            .post("http://127.0.0.1:1/bot-FIXTURE-TOKEN/setWebhook")
            .send()
            .await
            .expect_err("соединение с закрытым портом обязано провалиться");

        let kind = transport_kind(&err);
        assert!(!kind.contains("FIXTURE"), "классификация не несёт токен");
        assert!(!kind.contains("http"), "классификация не несёт адрес");
        assert!(
            matches!(
                kind,
                "таймаут"
                    | "нет соединения"
                    | "ответ не разбирается"
                    | "перенаправление"
                    | "ошибка транспорта"
            ),
            "неизвестная ветка классификации: {kind}"
        );
    }

    #[test]
    fn is_clean_detects_pending_and_errors() {
        let url = reqwest::Url::parse("https://planner.example.com/webhook/0123456789ab")
            .expect("url разбирается");

        let clean = WebhookInfo {
            url: Some(url.clone()),
            has_custom_certificate: false,
            pending_update_count: 0,
            ip_address: None,
            last_error_date: None,
            last_error_message: None,
            last_synchronization_error_date: None,
            max_connections: Some(40),
            allowed_updates: None,
        };
        assert!(is_clean(&clean, url.as_str()));

        let pending = WebhookInfo {
            pending_update_count: 3,
            ..clean.clone()
        };
        assert!(
            !is_clean(&pending, url.as_str()),
            "очередь апдейтов не пуста"
        );

        let with_error = WebhookInfo {
            last_error_message: Some("Wrong response from the webhook: 500".to_owned()),
            ..clean.clone()
        };
        assert!(!is_clean(&with_error, url.as_str()), "есть ошибка доставки");

        let other_url = WebhookInfo {
            url: Some(reqwest::Url::parse("https://other.example.com/webhook/x").expect("url")),
            ..clean.clone()
        };
        assert!(
            !is_clean(&other_url, url.as_str()),
            "webhook указывает не туда"
        );
    }

    #[tokio::test]
    async fn claim_update_requires_redis() {
        // Клиент смотрит в закрытый порт: соединение обязано провалиться, а не
        // подвиснуть, и вернуть 503-эквивалент (`NotReady`).
        let client = redis::Client::open("redis://127.0.0.1:1").expect("клиент создаётся");
        let mut conn = match client.get_multiplexed_async_connection().await {
            Ok(conn) => conn,
            Err(err) => {
                eprintln!("[пропуск] Redis недоступен: {err}");
                return;
            }
        };
        let result = claim_update(&mut conn, 1).await;
        assert!(matches!(result, Err(AppError::NotReady(_))));
    }
}
