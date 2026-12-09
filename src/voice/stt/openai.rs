//! OpenAI-совместимый внешний STT-провайдер.
//!
//! Протокол — тот же, что у локального сервера:
//! `POST {base_url}/audio/transcriptions` (multipart, поле `file`),
//! плюс обязательный заголовок `Authorization: Bearer <ключ>`.
//! Ключ берётся из `STT_API_KEY`; без ключа → `Permanent`-ошибка
//! (без паники, ТЗ P4-T3 шаг 4).

use std::time::Duration;

use serde::Deserialize;

use super::{SttError, Transcript, VoiceTranscriber, audio_part, classify_status};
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
#[derive(Debug, Clone)]
pub struct OpenAiStt {
    pub http: reqwest::Client,
    pub base_url: String,
    pub model: String,
    pub language: String,
    pub api_key: Option<Secret>,
    pub timeout: Duration,
}

impl OpenAiStt {
    /// Конструктор из конфига (`STT_*`). Без `STT_API_KEY` ключ хранится
    /// `None` — на запрос вернётся `Permanent("не задан STT_API_KEY")`, без паники.
    pub fn from_config(config: &Config) -> Self {
        Self::new(
            config.stt_base_url.clone(),
            config.stt_model.clone(),
            config.stt_language.clone(),
            config.stt_api_key.clone(),
            Duration::from_secs(config.stt_timeout_secs),
        )
    }

    /// Прямой конструктор (испытания — подстановка произвольного адреса).
    pub fn new(
        base_url: String,
        model: String,
        language: String,
        api_key: Option<Secret>,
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

        let request = match self.api_key.as_ref() {
            Some(key) => request.header("Authorization", format!("Bearer {}", key.expose())),
            None => {
                return Err(SttError::Permanent("не задан STT_API_KEY".to_owned()));
            }
        };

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
            crate::metrics::record_voice_stt_failure(status.as_u16());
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
            provider: "openai",
        })
    }

    fn provider_name(&self) -> &'static str {
        "openai"
    }
}
