//! Клиент Bot API: транспорт и методы, которыми пользуются webhook (P3-T1) и
//! команды бота (P3-T2).
//!
//! Отдельный модуль, потому что здесь живёт **транспорт** (URL с токеном, разбор
//! ответа `{ok, result, description}`, классификация сетевых ошибок), а в
//! `bot::webhook` — прикладная часть webhook-а (секрет, дедуп, настройки).
//! Лимиты исходящих отправок (rate-limit, 429, отложенная доставка) — P3-T3:
//! здесь только один запрос = один вызов Bot API.
//!
//! Токен бота не попадает в логи: ошибки транспорта печатаются классификацией
//! (`таймаут`, `нет соединения`, …) без URL — `reqwest::Error` в тексте несёт
//! полный адрес вместе с токеном.

use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use teloxide::types::{InlineKeyboardMarkup, WebhookInfo};

use crate::config::Secret;
use crate::error::AppError;

/// Базовый адрес Bot API.
pub const DEFAULT_API_BASE: &str = "https://api.telegram.org";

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

/// Ответ Bot API: `{"ok": true, "result": …}` либо `{"ok": false, "description": …}`.
#[derive(Debug, Deserialize)]
struct ApiResponse<T> {
    ok: bool,
    result: Option<T>,
    description: Option<String>,
}

/// Отказ отправки, значимый для очереди (P3-T3b).
#[derive(Debug)]
pub enum SendFailure {
    /// Telegram ответил 429: ждать не меньше указанного `retry_after`.
    RateLimited { retry_after: Duration },
    /// Прочее: транспорт, ok=false без 429, битый ответ.
    Other(AppError),
}

/// Клиент методов Bot API.
///
/// Делится между webhook-диспетчером и HTTP-роутерами (`Arc<BotApi>`),
/// поэтому состояние — `Clone`-able: транспорт (`reqwest::Client`) и
/// `Secret` клонируются без копирования секретного содержимого.
#[derive(Clone)]
pub struct BotApi {
    http: reqwest::Client,
    base: String,
    token: Secret,
}

impl BotApi {
    /// Клиент к_prodукшн-Bot API.
    pub fn new(token: Secret) -> Self {
        Self::with_base(token, DEFAULT_API_BASE)
    }

    /// Клиент к произвольному адресу (испания — mock-сервер).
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
        let _: Value = self.call("setWebhook", Some(payload)).await?;
        Ok(())
    }

    /// `getWebhookInfo`: состояние webhook-а на стороне Telegram.
    ///
    /// Используется для exit-критерия этапа (`getWebhookInfo чист`): см.
    /// [`crate::bot::webhook::is_clean`].
    pub async fn get_webhook_info(&self) -> Result<WebhookInfo, AppError> {
        self.call("getWebhookInfo", None).await
    }

    /// `sendMessage`: текст ответа и, если нужно, инлайн-клаватура (P3-T2).
    ///
    /// Превью ссылок выключено: в списках задач и подсказках ссылки не должны
    /// разворачиваться в простыню.
    pub async fn send_message(
        &self,
        chat_id: i64,
        text: &str,
        keyboard: Option<&InlineKeyboardMarkup>,
    ) -> Result<(), AppError> {
        let _ = self
            .send_message_id_internal(chat_id, text, keyboard)
            .await?;
        Ok(())
    }

    /// Как [`send_message`](Self::send_message), но возвращает `message_id`
    /// отправленного сообщения (Telegram присваивает его на своей стороне).
    /// Нужен уведомлению владельцу (§8 ТЗ): `tg_message_id` пишется в заявку.
    pub async fn send_message_id(
        &self,
        chat_id: i64,
        text: &str,
        keyboard: Option<&InlineKeyboardMarkup>,
    ) -> Result<i64, AppError> {
        self.send_message_id_internal(chat_id, text, keyboard)
            .await?
            .ok_or_else(|| {
                tracing::error!("bot api: результат sendMessage без message_id");
                AppError::Internal
            })
    }

    /// Общая часть `send_message`/`send_message_id`: отправляет и отдаёт
    /// `message_id` (`None`, если бот ответил без него — mock без result).
    async fn send_message_id_internal(
        &self,
        chat_id: i64,
        text: &str,
        keyboard: Option<&InlineKeyboardMarkup>,
    ) -> Result<Option<i64>, AppError> {
        let payload = Self::message_payload(chat_id, text, keyboard)?;
        let result: Value = self.call("sendMessage", Some(payload)).await?;
        Ok(result.get("message_id").and_then(Value::as_i64))
    }

    /// `sendMessage` с `parse_mode=HTML`: возвращает `message_id`.
    ///
    /// Нужен уведомлению владельцу (§8 ТЗ): пользовательский текст экранирован
    /// вызывающим кодом, сообщение идёт как HTML.
    pub async fn send_message_html_id(
        &self,
        chat_id: i64,
        text: &str,
        keyboard: Option<&InlineKeyboardMarkup>,
    ) -> Result<i64, AppError> {
        let payload = Self::message_payload_html(chat_id, text, keyboard)?;
        let result: Value = self.call("sendMessage", Some(payload)).await?;
        result
            .get("message_id")
            .and_then(Value::as_i64)
            .ok_or_else(|| {
                tracing::error!("bot api: результат sendMessage без message_id");
                AppError::Internal
            })
    }

    /// `sendMessage`, но `429` возвращается отдельным случем с `retry_after`,
    /// чтобы очередь (P3-T3b) могла подождать окно и повторить.
    pub async fn send_message_with_limit(
        &self,
        chat_id: i64,
        text: &str,
        keyboard: Option<&InlineKeyboardMarkup>,
    ) -> Result<(), SendFailure> {
        let payload = Self::message_payload(chat_id, text, keyboard).map_err(SendFailure::Other)?;
        // Разбор ответа — как в `send_message`: `result` у `sendMessage` это объект
        // сообщения, поэтому тип — `Value`. С `()` разбор не прошёл бы никогда:
        // `Option<()>` из `null` даёт `None`, а из объекта — ошибку типа.
        let _: Value = self.call_detailed("sendMessage", Some(payload)).await?;
        Ok(())
    }

    /// Текст запроса `sendMessage`: ответ и, если нужно, инлайн-клаватура.
    fn message_payload(
        chat_id: i64,
        text: &str,
        keyboard: Option<&InlineKeyboardMarkup>,
    ) -> Result<Value, AppError> {
        Self::message_payload_inner(chat_id, text, keyboard, None)
    }

    /// Текст запроса `sendMessage` с `parse_mode=HTML` (уведомление владельцу, §8).
    fn message_payload_html(
        chat_id: i64,
        text: &str,
        keyboard: Option<&InlineKeyboardMarkup>,
    ) -> Result<Value, AppError> {
        Self::message_payload_inner(chat_id, text, keyboard, Some("HTML"))
    }

    fn message_payload_inner(
        chat_id: i64,
        text: &str,
        keyboard: Option<&InlineKeyboardMarkup>,
        parse_mode: Option<&str>,
    ) -> Result<Value, AppError> {
        let mut payload = json!({
            "chat_id": chat_id,
            "text": text,
            "link_preview_options": { "is_disabled": true },
        });
        if let Some(mode) = parse_mode {
            payload["parse_mode"] = json!(mode);
        }
        if let Some(keyboard) = keyboard {
            payload["reply_markup"] = serde_json::to_value(keyboard).map_err(|err| {
                tracing::error!(error = %err, "bot api: клавиатура не сериализуется");
                AppError::Internal
            })?;
        }
        Ok(payload)
    }

    /// `editMessageText`: обновить уже отправленное сообщение (например, список
    /// задач после смены статуса) вместе с клаваттурой.
    pub async fn edit_message_text(
        &self,
        chat_id: i64,
        message_id: i32,
        text: &str,
        keyboard: Option<&InlineKeyboardMarkup>,
    ) -> Result<(), AppError> {
        let mut payload = json!({
            "chat_id": chat_id,
            "message_id": message_id,
            "text": text,
            "link_preview_options": { "is_disabled": true },
        });
        if let Some(keyboard) = keyboard {
            payload["reply_markup"] = serde_json::to_value(keyboard).map_err(|err| {
                tracing::error!(error = %err, "bot api: клавиатура не сериализуется");
                AppError::Internal
            })?;
        }
        let _: Value = self.call("editMessageText", Some(payload)).await?;
        Ok(())
    }

    /// `editMessageText` с `parse_mode=HTML` (§8: edit уведомления владельцу).
    pub async fn edit_message_text_html(
        &self,
        chat_id: i64,
        message_id: i32,
        text: &str,
        keyboard: Option<&InlineKeyboardMarkup>,
    ) -> Result<(), AppError> {
        let mut payload = json!({
            "chat_id": chat_id,
            "message_id": message_id,
            "text": text,
            "parse_mode": "HTML",
            "link_preview_options": { "is_disabled": true },
        });
        if let Some(keyboard) = keyboard {
            payload["reply_markup"] = serde_json::to_value(keyboard).map_err(|err| {
                tracing::error!(error = %err, "bot api: клавиатура не сериализуется");
                AppError::Internal
            })?;
        }
        let _: Value = self.call("editMessageText", Some(payload)).await?;
        Ok(())
    }

    /// `answerCallbackQuery`: обязательный ответ на нажатие кнопки — иначе
    /// Telegram держит «часики» на кнопке у пользователя.
    ///
    /// `alert = true` — всплывающее окно (используется для отказов: «задача не
    /// найдена»), иначе короткая плашка снизу.
    pub async fn answer_callback_query(
        &self,
        callback_query_id: &str,
        text: Option<&str>,
        alert: bool,
    ) -> Result<(), AppError> {
        let mut payload = json!({
            "callback_query_id": callback_query_id,
            "show_alert": alert,
        });
        if let Some(text) = text {
            payload["text"] = json!(text);
        }
        let _: Value = self.call("answerCallbackQuery", Some(payload)).await?;
        Ok(())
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
            // `reqwest::Error`ечатает URL вместе с токеном — логируем только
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

    /// `send_message`, но `429` (rate-limit) возвращается отдельным случаем с
    /// `retry_after`, чтобы очередь (P3-T3b) могла подождать окно и повторить.
    ///
    /// Пауза читается из `parameters.retry_after` (и в теле с `ok=false`, и в
    /// HTTP-429-ответе), иначе из заголовка `Retry-After`, иначе по умолчанию —
    /// 1 с; больше 600 с — обрезаем с записью в лог (СЗ §7). Поведение `call`
    /// и существующих вызовов `send_message` не меняется.
    async fn call_detailed<T: DeserializeOwned>(
        &self,
        method: &str,
        payload: Option<Value>,
    ) -> Result<T, SendFailure> {
        let url = format!("{}/bot{}/{}", self.base, self.token.expose(), method);
        let request = match payload {
            Some(payload) => self.http.post(url).json(&payload),
            None => self.http.get(url),
        };

        let response = request.send().await.map_err(|err| {
            // `reqwest::Error`ечатает URL вместе с токеном — логируем только
            // классификацию ошибки и код ответа.
            tracing::error!(
                method,
                kind = transport_kind(&err),
                status = err.status().map(|status| status.as_u16()),
                "bot api: запрос не выполнен"
            );
            SendFailure::Other(AppError::Internal)
        })?;

        let status = response.status();
        let retry_header = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|raw| raw.trim().parse::<u64>().ok());

        // Тело читаем один раз и переиспользуем в обеих ветках разбора.
        let body = response.text().await.map_err(|_| {
            SendFailure::Other({
                tracing::error!(method, "bot api: ответ не разбирается");
                AppError::Internal
            })
        })?;

        if !status.is_success() {
            tracing::error!(method, status = status.as_u16(), "bot api: ответ с ошибкой");
            if status.as_u16() == 429 {
                return Err(SendFailure::RateLimited {
                    retry_after: retry_after_secs(&body, retry_header),
                });
            }
            return Err(SendFailure::Other(AppError::Internal));
        }

        let parsed: ApiResponse<T> = serde_json::from_str(&body).map_err(|_| {
            tracing::error!(method, "bot api: ответ не разбирается");
            SendFailure::Other(AppError::Internal)
        })?;

        if !parsed.ok {
            // При статусе 200 Telegram иногда присылает ok=false с error_code:429.
            if ApiErrorHints::parse(&body).error_code == Some(429) {
                tracing::error!(
                    method,
                    description = parsed.description.as_deref().unwrap_or("без описания"),
                    "bot api: метод вернул ok=false"
                );
                return Err(SendFailure::RateLimited {
                    retry_after: retry_after_secs(&body, retry_header),
                });
            }
            tracing::error!(
                method,
                description = parsed.description.as_deref().unwrap_or("без описания"),
                "bot api: метод вернул ok=false"
            );
            return Err(SendFailure::Other(AppError::Internal));
        }

        parsed.result.ok_or_else(|| {
            tracing::error!(method, "bot api: в ответе нет result");
            SendFailure::Other(AppError::Internal)
        })
    }
}

/// Подсказки из тела ошибка Bot API, нужные для определения retry_after.
#[derive(Debug, Default, Deserialize)]
#[allow(dead_code)]
struct ApiErrorHints {
    error_code: Option<u64>,
    #[serde(default)]
    parameters: RetryAfterParameters,
}

#[derive(Debug, Default, Deserialize)]
#[allow(dead_code)]
struct RetryAfterParameters {
    retry_after: Option<u64>,
}

impl ApiErrorHints {
    /// Разобрать тело ответа, если это валидный JSON-объект, иначе пустые подсказки.
    fn parse(body: &str) -> Self {
        serde_json::from_str(body).unwrap_or_default()
    }
}

/// Пауза перед повтором после 429: `parameters.retry_after` → секунды, иначе
/// заголовок `Retry-After`, иначе 1 с; больше 600 с — обрезаем с записью в лог.
fn retry_after_secs(body: &str, retry_header: Option<u64>) -> Duration {
    if let Ok(hints) = serde_json::from_str::<ApiErrorHints>(body)
        && let Some(secs) = hints.parameters.retry_after
    {
        return clamp_retry(Duration::from_secs(secs));
    }
    if let Some(secs) = retry_header {
        return clamp_retry(Duration::from_secs(secs));
    }
    Duration::from_secs(1)
}

/// Обрезать `retry_after` до 600 с, сообщив в лог о clavesike превышения.
fn clamp_retry(duration: Duration) -> Duration {
    const MAX_RETRY_AFTER: Duration = Duration::from_secs(600);
    if duration > MAX_RETRY_AFTER {
        tracing::warn!(
            retry_after_secs = duration.as_secs(),
            "retry_after > 600 с — обрезаем до 600 с"
        );
        MAX_RETRY_AFTER
    } else {
        duration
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn transport_error_is_classified_without_leaking_url() {
        // Порт 1 закрыт: соединение не устанавливается. Берём настоящую ошибку
        // транспорта и проверяем, что классификация короткая и не несёт ни
        // адреса, ни токена бота (СЗ §12: в логах секретов нет).
        let err = reqwest::Client::new()
            .get("http://127.0.0.1:1/bot123456:TEST-FIXTURE-TOKEN/getWebhookInfo")
            .send()
            .await
            .expect_err("порт 1 закрыт для соединений");

        // Токен действительно есть в тексте ошибки — поэтому в лог уходит не он,
        // а классификация.
        assert!(
            err.to_string().contains("TEST-FIXTURE-TOKEN"),
            "предпосылка испытания: reqwestечатает URL с токеном"
        );

        let kind = transport_kind(&err);
        assert!(!kind.contains("FIXTURE"), "классификация не несёт токен");
        assert!(!kind.contains("http"), "классификация не несёт адрес");
        assert_eq!(kind, "нет соединения", "отказ соединения — ветка connect");
    }

    #[tokio::test]
    async fn send_message_puts_text_and_keyboard_into_the_request() {
        let server = httpmock::MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(httpmock::Method::POST)
                .path("/bot123456:TEST-FIXTURE-TOKEN/sendMessage")
                .json_body_includes(
                    json!({
                        "chat_id": 42,
                        "text": "привет",
                        "reply_markup": {
                            "inline_keyboard": [[{ "text": "Кнопка", "callback_data": "c:ok" }]]
                        }
                    })
                    .to_string(),
                );
            then.status(200)
                .json_body(json!({ "ok": true, "result": true }));
        });

        let api = BotApi::with_base(Secret::new("123456:TEST-FIXTURE-TOKEN"), server.base_url());
        let keyboard =
            InlineKeyboardMarkup::new([[teloxide::types::InlineKeyboardButton::callback(
                "Кнопка",
                "c:ok",
            )]]);
        api.send_message(42, "привет", Some(&keyboard))
            .await
            .expect("sendMessage выполнен");
        mock.assert();
    }

    #[tokio::test]
    async fn bot_api_failure_becomes_an_error() {
        let server = httpmock::MockServer::start();
        server.mock(|when, then| {
            when.method(httpmock::Method::POST)
                .path("/bot123456:TEST-FIXTURE-TOKEN/sendMessage");
            then.status(200).json_body(json!({
                "ok": false,
                "error_code": 400,
                "description": "Bad Request: chat not found"
            }));
        });

        let api = BotApi::with_base(Secret::new("123456:TEST-FIXTURE-TOKEN"), server.base_url());
        assert!(
            api.send_message(1, "текст", None).await.is_err(),
            "ok=false обязан стать ошибкой"
        );
    }

    #[tokio::test]
    async fn send_message_with_limit_reports_429_with_retry_after() {
        let server = httpmock::MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(httpmock::Method::POST)
                .path("/bot123456:TEST-FIXTURE-TOKEN/sendMessage");
            then.status(429).json_body(json!({
                "ok": false,
                "error_code": 429,
                "parameters": { "retry_after": 1 },
                "description": "Too many requests"
            }));
        });

        let api = BotApi::with_base(Secret::new("123456:TEST-FIXTURE-TOKEN"), server.base_url());
        match api.send_message_with_limit(42, "тест", None).await {
            Err(SendFailure::RateLimited { retry_after }) => {
                assert_eq!(retry_after, Duration::from_secs(1));
            }
            other => panic!("429 должен стать RateLimited, получили {other:?}"),
        }
        mock.assert();
    }

    #[tokio::test]
    async fn send_message_with_limit_non_429_becomes_other() {
        let server = httpmock::MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(httpmock::Method::POST)
                .path("/bot123456:TEST-FIXTURE-TOKEN/sendMessage");
            then.status(200).json_body(json!({
                "ok": false,
                "error_code": 400,
                "description": "Bad Request: chat not found"
            }));
        });

        let api = BotApi::with_base(Secret::new("123456:TEST-FIXTURE-TOKEN"), server.base_url());
        match api.send_message_with_limit(1, "текст", None).await {
            Err(SendFailure::Other(_)) => {}
            other => panic!("ok=false без 429 должен стать Other, получили {other:?}"),
        }
        mock.assert();
    }

    #[tokio::test]
    async fn send_message_with_limit_429_without_param_uses_default() {
        let server = httpmock::MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(httpmock::Method::POST)
                .path("/bot123456:TEST-FIXTURE-TOKEN/sendMessage");
            then.status(429).json_body(json!({
                "ok": false,
                "description": "Too many requests"
            }));
        });

        let api = BotApi::with_base(Secret::new("123456:TEST-FIXTURE-TOKEN"), server.base_url());
        match api.send_message_with_limit(1, "тест", None).await {
            Err(SendFailure::RateLimited { retry_after }) => {
                assert_eq!(retry_after, Duration::from_secs(1));
            }
            _other => panic!("без retry_after — пауза по умолчанию 1 с"),
        }
        mock.assert();
    }
}
