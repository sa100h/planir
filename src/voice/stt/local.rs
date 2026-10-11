//! Локальный STT-провайдер: OpenAI-совместимый whisper-сервер.
//!
//! Протокол: `POST {base_url}/audio/transcriptions` (multipart),
//! поля `file` / `model` / `language` / `response_format=json`.
//! Ключ не обязателен.

use std::time::Duration;

use serde::Deserialize;

use super::{SttError, Transcript, VoiceTranscriber, audio_part, classify_status};
use crate::config::Config;

/// Ответ провайдера: `{text, language?, duration?}`.
#[derive(Debug, Deserialize)]
struct Transcription {
    text: String,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
}

/// Клиент локального whisper-сервера.
#[derive(Debug, Clone)]
pub struct LocalStt {
    pub http: reqwest::Client,
    pub base_url: String,
    pub model: String,
    pub language: String,
    pub timeout: Duration,
}

impl LocalStt {
    /// Конструктор из конфига (`STT_*`).
    pub fn from_config(config: &Config) -> Self {
        Self::new(
            config.stt_base_url.clone(),
            config.stt_model.clone(),
            config.stt_language.clone(),
            Duration::from_secs(config.stt_timeout_secs),
        )
    }

    /// Прямой конструктор (испытания — подстановка произвольного адреса).
    pub fn new(base_url: String, model: String, language: String, timeout: Duration) -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(timeout)
                .build()
                .expect("reqwest-клиент собирается из фиксированных настроек"),
            base_url: base_url.trim_end_matches('/').to_owned(),
            model,
            language,
            timeout,
        }
    }
}

impl VoiceTranscriber for LocalStt {
    async fn transcribe(&self, audio: &[u8], mime: &str) -> Result<Transcript, SttError> {
        let file_name = audio_part(mime)?;
        let form = reqwest::multipart::Form::new()
            .part(
                "file",
                reqwest::multipart::Part::bytes(audio.to_vec()).file_name(file_name),
            )
            .text("model", self.model.clone())
            .text("language", self.language.clone())
            .text("response_format", "json");

        let request = self
            .http
            .post(format!("{}/audio/transcriptions", self.base_url))
            .multipart(form);

        let response = request.send().await.map_err(|err| {
            if err.is_timeout() {
                SttError::Transient(format!(
                    "таймаут > {} с обращения к провайдеру",
                    self.timeout.as_secs()
                ))
            } else {
                // Нет соединения, DNS и прочее — провайдер может подниматься.
                SttError::Transient("ошибка сети при обращении к STT-провайдеру".to_owned())
            }
        })?;

        let status = response.status();
        if !status.is_success() {
            return Err(classify_status(status));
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
            provider: "local",
        })
    }

    fn provider_name(&self) -> &'static str {
        "local"
    }
}
