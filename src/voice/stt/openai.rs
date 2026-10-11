//! OpenAI-совместимый внешний STT-провайдер.
//!
//! Протокол — тот же, что у локального сервера:
//! `POST {base_url}/audio/transcriptions` (multipart, поле `file`),
//! плюс обязательный заголовок `Authorization: Bearer <ключ>`.
//! Ключ берётся из `STT_API_KEY`; без ключа — `Permanent`-ошибка.

use std::time::Duration;

use serde::Deserialize;

use super::{SttError, Transcript, VoiceTranscriber};
use crate::config::{Config, Secret};

/// Отвеченный JSON провайдера: `{text, language?, duration?}`.
#[derive(Debug, Deserialize)]
struct Transcription {
    text: String,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
}

/// Клиент внешнего OpenAI-совместимого API.
pub struct OpenAiStt {
    http: reqwest::Client,
    base_url: String,
    model: String,
    language: String,
    api_key: Secret,
    timeout: Duration,
}

impl OpenAiStt {
    /// Конструктор из конфига (`STT_*`); без `STT_API_KEY` — паника
    /// на старте процесса (нехватка секрета — ошибка развёртывания).
    pub fn from_config(config: &Config) -> Self {
        let api_key = config
            .stt_api_key
            .clone()
            .unwrap_or_else(|| panic!("STT_PROVIDER=openai требует STT_API_KEY"));
        Self::new(
            config.stt_base_url.clone(),
            config.stt_model.clone(),
            config.stt_language.clone(),
            api_key,
            Duration::from_secs(config.stt_timeout_secs),
        )
    }

    /// Прямой конструктор (испытания — подстановка произвольного адреса).
    #[allow(dead_code)]
    pub fn new(
        base_url: String,
        model: String,
        language: String,
        api_key: Secret,
        timeout: Duration,
    ) -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(timeout)
                .build()
                .expect("reqwest-клиент собирается из фиксированных настроек"),
            base_url: base_url.trim_end_matches('/').to_owned(),
            model,
            language,
            api_key,
            timeout,
        }
    }
}

impl VoiceTranscriber for OpenAiStt {
    async fn transcribe(&self, audio: &[u8], mime: &str) -> Result<Transcript, SttError> {
        let name = super::audio_part(mime)?;

        let form = reqwest::multipart::Form::new()
            .part(
                "file",
                reqwest::multipart::Part::bytes(audio.to_vec()).file_name(name),
            )
            .text("model", self.model.clone())
            .text("language", self.language.clone())
            .text("response_format", "json");

        let request = self
            .http
            .post(format!("{}/audio/transcriptions", self.base_url))
            .header("Authorization", format!("Bearer {}", self.api_key.expose()))
            .multipart(form);

        let response = request.send().await.map_err(|err| {
            if err.is_timeout() {
                SttError::Transient(format!(
                    "таймаут > {} с обращения к провайдеру",
                    self.timeout.as_secs()
                ))
            } else {
                SttError::Transient("ошибка сети при обращении к STT-провайдеру".to_owned())
            }
        })?;

        let status = response.status();
        if !status.is_success() {
            return Err(super::classify_status(status));
        }

        let body: Transcription = response.json().await.map_err(|err| {
            SttError::Permanent(format!("ответ провайдера не разбирается как JSON: {err}"))
        })?;

        if body.text.trim().is_empty() {
            return Err(SttError::Permanent(
                "провайдер вернул пустой транскрипт".to_owned(),
            ));
        }

        Ok(Transcript {
            text: body.text,
            language: body.language,
            duration_secs: body.duration,
            provider: "openai",
        })
    }
}
