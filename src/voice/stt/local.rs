//! Локальный STT-провайдер: OpenAI-совместимый whisper-сервер.
//!
//! Протокол: `POST {base_url}/audio/transcriptions` (multipart),
//! поля `file` / `model` / `language` / `response_format=json`.
//!
//! Ключ не обязателен, но если `STT_API_KEY` задан — уходит заголовком
//! `Authorization: Bearer …`. Так стенд (P4-T6) держит whisper-сервис
//! закрытым ключом, а «голый» локальный сервер продолжает работать без него
//! (живая приёмка `tests/stt_live.rs` поймала этот случай: сервис отвечал 401,
//! потому что провайдер не отправлял настроенный ключ).

use std::time::Duration;

use serde::Deserialize;

use super::{SttError, Transcript, VoiceTranscriber, audio_part, classify_status};
use crate::config::{Config, Secret};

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
    /// Ключ заголовка `Authorization`; `None` — запрос без заголовка.
    pub api_key: Option<Secret>,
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
        .with_api_key(config.stt_api_key.clone())
    }

    /// Прямой конструктор (испытания — подстановка произвольного адреса).
    /// Ключа нет; для закрытого сервера — [`LocalStt::with_api_key`].
    pub fn new(base_url: String, model: String, language: String, timeout: Duration) -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(timeout)
                .build()
                .expect("reqwest-клиент собирается из фиксированных настроек"),
            base_url: base_url.trim_end_matches('/').to_owned(),
            model,
            language,
            api_key: None,
            timeout,
        }
    }

    /// Ключ для заголовка `Authorization` (значение не логируется).
    pub fn with_api_key(mut self, api_key: Option<Secret>) -> Self {
        self.api_key = api_key;
        self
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

        // Ключ отправляем только если он настроен: ключ в лог не попадает.
        let request = match self.api_key.as_ref() {
            Some(key) => request.header("Authorization", format!("Bearer {}", key.expose())),
            None => request,
        };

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
