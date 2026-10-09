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

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use teloxide::types::{InlineKeyboardMarkup, WebhookInfo};

use crate::bot::webhook::{ALLOWED_UPDATES, MAX_CONNECTIONS};
use crate::config::Secret;
use crate::error::AppError;

/// Базовый адрес Bot API.
pub const DEFAULT_API_BASE: &str = "https://api.telegram.org";

/// Ответ Bot API: `{"ok": true, "result": …}` либо `{"ok": false, "description": …}`.
#[derive(Debug, Deserialize)]
struct ApiResponse<T> {
    ok: bool,
    result: Option<T>,
    description: Option<String>,
}

/// Клиент методов Bot API.
pub struct BotApi {
    http: reqwest::Client,
    base: String,
    token: Secret,
}

impl BotApi {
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
        let _: Value = self.call("setWebhook", Some(payload)).await?;
        Ok(())
    }

    /// `getWebhookInfo`: состояние webhook-а на стороне Telegram.
    ///
    /// Используется для exit-критерия этапа («`getWebhookInfo` чист»): см.
    /// [`crate::bot::webhook::is_clean`].
    pub async fn get_webhook_info(&self) -> Result<WebhookInfo, AppError> {
        self.call("getWebhookInfo", None).await
    }

    /// `sendMessage`: текст ответа и, если нужно, инлайн-клавиатура (P3-T2).
    ///
    /// Превью ссылок выключено: в списках задач и подсказках ссылки не должны
    /// разворачиваться в простыню.
    pub async fn send_message(
        &self,
        chat_id: i64,
        text: &str,
        keyboard: Option<&InlineKeyboardMarkup>,
    ) -> Result<(), AppError> {
        let mut payload = json!({
            "chat_id": chat_id,
            "text": text,
            "link_preview_options": { "is_disabled": true },
        });
        if let Some(keyboard) = keyboard {
            payload["reply_markup"] = serde_json::to_value(keyboard).map_err(|err| {
                tracing::error!(error = %err, "bot api: клавиатура не сериализуется");
                AppError::Internal
            })?;
        }
        let _: Value = self.call("sendMessage", Some(payload)).await?;
        Ok(())
    }

    /// `editMessageText`: обновить уже отправленное сообщение (например, список
    /// задач после смены статуса) вместе с клавиатурой.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn transport_error_is_classified_without_leaking_url() {
        // Порт 1 закрыт: соединение не устанавливается. Берём настоящую ошибку
        // транспорта и проверяем, что классификация короткая и не несёт ни
        // адреса, ни токена бота (ТЗ §12: в логах секретов нет).
        let err = reqwest::Client::new()
            .get("http://127.0.0.1:1/bot123456:TEST-FIXTURE-TOKEN/getWebhookInfo")
            .send()
            .await
            .expect_err("порт 1 закрыт для соединений");

        // Токен действительно есть в тексте ошибки — поэтому в лог уходит не он,
        // а классификация.
        assert!(
            err.to_string().contains("TEST-FIXTURE-TOKEN"),
            "предпосылка испытания: reqwest печатает URL с токеном"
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
                .json_body_partial(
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
}
