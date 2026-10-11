//! Локальный STT-провайдер: OpenAI-совместимый whisper-сервер.
//!
//! Протокол: `POST {base_url}/audio/transcriptions` (multipart),
//! поля `file` / `model` / `language` / `response_format=json`.
//! Ключ не обязателен.

use std::time::Duration;

use serde::Deserialize;

use super::{SttError, Transcript, VoiceTranscriber};
use crate::config::{Config, Secret};
use crate::voice::intake::AudioFormat;

/// Отвеченный JSON провайдера: `{text, language?, duration?}`.
#[derive(Debug, Deserialize)]
struct Transcription {
    text: String,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
}

/// Клиент локального whisper-сервера.
pub struct LocalStt {
    http: reqwest::Client,
    base_url: String,
    model: String,
    language: String,
    timeout: Duration,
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
    #[allow(dead_code)]
    pub fn new(
        base_url: String,
        model: String,
        language: String,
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
            timeout,
        }
    }
}

impl VoiceTranscriber for LocalStt {
    async fn transcribe(&self, audio: &[u8], mime: &str) -> Result<Transcript, SttError> {
        let (name, content_type) = audio_part(mime)?;

        let form = reqwest::multipart::Form::new()
            .part("file", reqwest::multipart::Part::bytes(audio.to_vec()).file_name(name))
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

        let _ = content_type; // MIME в заголовке поля не фиксируем: имя файла из типа.
        Ok(Transcript {
            text: body.text,
            language: body.language,
            duration_secs: body.duration,
            provider: "local",
        })
    }
}

/// Классификация HTTP-статуса провайдера.
pub(super) fn classify_status(status: axum::http::StatusCode) -> SttError {
    let code = status.as_u16();
    if code == 401 || code == 403 || (400..404).contains(&code) {
        // Неверный ключ/маршрут — ретраем не лечится.
        SttError::Permanent(format!("провайдер вернул {code}"))
    } else {
        // 429, 408, 5xx — временные.
        SttError::Transient(format!("провайдер вернул {code}"))
    }
}

/// Имя файла поля `file` (из MIME, не из данных) и его Content-Type.
fn audio_part(mime: &str) -> Result<(&'static str, &'static str), SttError> {
    let mime = mime
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    match mime.as_str() {
        "audio/ogg" => {
            let f = AudioFormat::from_mime("audio/ogg").expect("белый список: audio/ogg");
            Ok(("audio.ogg", f.content_type()))
        }
        "audio/mpeg" => {
            let f = AudioFormat::from_mime("audio/mpeg").expect("белый список: audio/mpeg");
            Ok(("audio.mp3", f.content_type()))
        }
        "audio/mp4" | "audio/x-m4a" => {
            let f = AudioFormat::from_mime("audio/mp4").expect("белый список: audio/mp4");
            Ok(("audio.m4a", f.content_type()))
        }
        "audio/wav" => {
            let f = AudioFormat::from_mime("audio/wav").expect("белый список: audio/wav");
            Ok(("audio.wav", f.content_type()))
        }
        "audio/webm" => {
            let f = AudioFormat::from_mime("audio/webm").expect("белый список: audio/webm");
            Ok(("audio.webm", f.content_type()))
        }
        _ => Err(SttError::Permanent(format!(
            "MIME-тип {mime} не поддерживается STT"
        ))),
    }
}

/// Ключ STT-провайдера как `Option<Secret>` — не печатается (ТЗ §12).
pub(super) type KeyRef = Option<Secret>;
