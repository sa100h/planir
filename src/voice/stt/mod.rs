//! STT-адаптер (P4-T3): байты аудио + MIME → текст транскрипта.
//!
//! Протокол — OpenAI-совместимый `POST {base_url}/audio/transcriptions`
//! (multipart, поле `file`). Две реализации: [`LocalStt`] — локальный
//! whisper-сервер, [`OpenAiStt`] — внешний OpenAI-совместимый API.
//!
//! Три попытки (`MAX_ATTEMPTS` = 1 + 2 ретрая) на `Transient`-ошибки с
//! экспоненциальной паузой от `RETRY_BASE_DELAY_MS`. `Permanent`-ошибки
//! ретраев не ждут.
//!
//! **Логируем** только метрики (`audio_bytes`, `duration_secs`, `attempts`,
//! `provider`) и классификацию/коды ошибок — **никогда** текст транскрипта,
//! API-ключ или строку подключения (ТЗ §12).

pub mod local;
pub mod openai;

use std::time::Duration;

use thiserror::Error;
use tokio::time::sleep;

use crate::config::Config;

pub use local::LocalStt;
pub use openai::OpenAiStt;

/// Текст транскрипта и метаданные, вернутые провайдером.
#[derive(Debug, Clone, PartialEq)]
pub struct Transcript {
    /// Распознанный текст.
    pub text: String,
    /// Язык (если провайдер сообщил).
    pub language: Option<String>,
    /// Длительность аудио (если провайдер сообщил), секунды.
    pub duration_secs: Option<f64>,
    /// Провидер: `"local"` или `"openai"`.
    pub provider: &'static str,
}

/// Классификация ошибки STT: ретрается ли.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum SttError {
    /// Обратимая ошибка — повтор имеет смысл (таймаут, 429, 5xx, сеть).
    #[error("временная ошибка STT: {0}")]
    Transient(String),
    /// Необратимая ошибка — повтор бесполезен (401, неверный ответ, пустой текст).
    #[error("перманентная ошибка STT: {0}")]
    Permanent(String),
}

impl SttError {
    /// `true` — на эту ошибку повторяют попытку.
    pub fn is_transient(&self) -> bool {
        matches!(self, Self::Transient(_))
    }

    /// `true`, если STT-ошибка — серверная (5xx): для метрики `stt_failures{code="server"}`.
    /// Клиентская (4xx, например 415 «битый файл») — `false` (`code="client"`).
    ///
    /// Код ответа уже записан провайдером в текст ошибки
    /// («провайдер вернул {code}»), поэтому извлекаем его оттуда; если кода нет
    /// («нет попыток» / «без ключа») — считаем серверной (дефолт 5xx).
    pub fn is_success_code(&self) -> bool {
        // Код ответа выносится из строки «провайдер вернул {code}» — это единственный
        // случай, где в тексте есть реальный HTTP-код (3 цифры в конце). Все остальные
        // сообщения («таймаут > 30 с», «без ключа», «нет попыток») кода не несут —
        // считаем серверными (дефолт 5xx).
        match self {
            Self::Transient(msg) | Self::Permanent(msg) => {
                parse_http_code(msg).map(|code| code >= 500).unwrap_or(true)
            }
        }
    }

    /// Номер HTTP-кода отказа (например 415 для битого файла), если он есть в
    // тексте ошибки. None — код не удалось извлечь (таймаут, absence ключа).
    pub fn code(&self) -> Option<u16> {
        match self {
            Self::Transient(msg) | Self::Permanent(msg) => parse_http_code(msg),
        }
    }
}

/// Извлечь 3-значный код ответа из строки ошибки STT. Првайдер форматирует
/// ошибку как «проайдер вернул {code}» — код стоит последним, 3 цифры.
/// Возвращает `None`, если кода нет в тексте.
///
/// Определение вынесено в свободную функцию модуля, чтобы из него не делать
/// приватный метод `impl SttError`.
pub(crate) fn parse_http_code(msg: &str) -> Option<u16> {
    // Ищем первый 3-значный ряд цифр в строке (код из «проайдер вернул {code}»).
    // Идём по `char_indices`, а не по byte-индексам: строка UTF-8 (кириллица),
    // поэтому подстрока по byte-индексу может упасть из-за границы символа.
    for (idx, ch) in msg.char_indices() {
        if !ch.is_ascii_digit() {
            continue;
        }
        // ch — цифра; проверяем 3 последовательные цифры, начиная с этого символа.
        let mut num = String::with_capacity(3);
        let mut scan = msg.chars().skip(idx);
        for _ in 0..3 {
            match scan.next() {
                Some(c) if c.is_ascii_digit() => num.push(c),
                _ => break,
            }
        }
        if num.len() == 3 {
            return num.parse().ok();
        }
    }
    None
}

/// Максимум попыток на одно распознавание: 1 первичная + 2 ретрая.
pub const MAX_ATTEMPTS: u8 = 3;

/// Базовая пауза перед первым ретраем; далее ×2 на каждый следующий.
pub const RETRY_BASE_DELAY_MS: u64 = 500;

/// Трейт распознавания. Статическая диспетчеризация (AFIT) — `dyn`-объект
/// из него не делают; выбор провайдера — через [`SttProvider`].
///
/// `Send`-рантайм и авто-трэиты на будущие future не фиксируются
/// (внутренний трейт, только свои реализации).
#[allow(async_fn_in_trait)]
pub trait VoiceTranscriber {
    /// Распознать `audio` (MIME `mime`). Возврат — [`Transcript`] или классифицированная [`SttError`].
    async fn transcribe(&self, audio: &[u8], mime: &str) -> Result<Transcript, SttError>;

    /// Имя провайдера для метрик (`provider`).
    fn provider_name(&self) -> &'static str;
}

/// Имя провайдера в конфиге (clap `ValueEnum`).
///
/// Каноническое значение `openai` задано явно: без атрибута clap выводил бы
/// `open-ai` из имени варианта, и `STT_PROVIDER=openai` (значение из
/// `.env.example`, `deploy/compose.yaml` и спецификации карты) отвергалось бы
/// с `invalid value`. Дефисная форма оставлена синонимом.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum SttProviderKind {
    /// Локальный whisper-сервер (дефолт).
    Local,
    /// Внешний OpenAI-совместимый API.
    #[value(name = "openai", alias = "open-ai")]
    OpenAi,
}

/// Конкретный провайдер — enum, замыкающий на реализацию [`VoiceTranscriber`].
///
/// Статическая диспетчеризация: `Box<dyn VoiceTranscriber>` не строится,
/// потому что AFIT с `dyn` несовместимы (см. ТЗ P4-T3, шаг 1).
/// `reqwest::Client` не даёт `Eq`, поэтому `PartialEq`/`Eq` на обёртке не
/// выводятся; сравнение в испытаниях — по поведению.
pub enum SttProvider {
    /// Локальный whisper-сервер.
    Local(LocalStt),
    /// Внешний OpenAI-совместимый API.
    OpenAi(OpenAiStt),
}

impl std::fmt::Debug for SttProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple(match self {
            Self::Local(_) => "SttProvider::Local",
            Self::OpenAi(_) => "SttProvider::OpenAi",
        })
        .finish()
    }
}

impl SttProvider {
    /// Построить провайдер из конфига (ключ `STT_PROVIDER` выбирает ветку).
    pub fn from_config(config: &Config) -> Self {
        match config.stt_provider {
            SttProviderKind::Local => Self::Local(LocalStt::from_config(config)),
            SttProviderKind::OpenAi => Self::OpenAi(OpenAiStt::from_config(config)),
        }
    }

    /// Имя провайдера для метрик (`provider`).
    pub fn name(&self) -> &'static str {
        match self {
            Self::Local(_) => "local",
            Self::OpenAi(_) => "openai",
        }
    }

    /// Вид провайдера по значению (`SttProviderKind`).
    pub fn kind(&self) -> SttProviderKind {
        match self {
            Self::Local(_) => SttProviderKind::Local,
            Self::OpenAi(_) => SttProviderKind::OpenAi,
        }
    }
}

impl VoiceTranscriber for SttProvider {
    async fn transcribe(&self, audio: &[u8], mime: &str) -> Result<Transcript, SttError> {
        match self {
            Self::Local(inner) => inner.transcribe(audio, mime).await,
            Self::OpenAi(inner) => inner.transcribe(audio, mime).await,
        }
    }

    fn provider_name(&self) -> &'static str {
        self.name()
    }
}

/// Классификация HTTP-статуса провайдера: 401/403/4xx<404 — перманентные
/// (неверный ключ, маршрут), 408/429/5xx — временные.
pub(crate) fn classify_status(status: axum::http::StatusCode) -> SttError {
    let code = status.as_u16();
    if code == 401 || code == 403 || (400..404).contains(&code) {
        SttError::Permanent(format!("провайдер вернул {code}"))
    } else {
        SttError::Transient(format!("провайдер вернул {code}"))
    }
}

/// Имя файла поля `file` и проверка MIME: только белый список
/// [`crate::voice::intake::AudioFormat`]. Данные аудио в путь не попадают.
pub(crate) fn audio_part(mime: &str) -> Result<String, SttError> {
    let mime = mime
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    match mime.as_str() {
        "audio/ogg" => Ok("audio.ogg".to_owned()),
        "audio/mpeg" => Ok("audio.mp3".to_owned()),
        "audio/mp4" | "audio/x-m4a" => Ok("audio.m4a".to_owned()),
        "audio/wav" => Ok("audio.wav".to_owned()),
        "audio/webm" => Ok("audio.webm".to_owned()),
        _ => Err(SttError::Permanent(format!(
            "MIME-тип {mime} не поддерживается STT"
        ))),
    }
}

/// Общая обёртка ретраев: до `MAX_ATTEMPTS` попыток, пауза
/// `RETRY_BASE_DELAY_MS * 2^n` перед повтором, повтор — только
/// на [`SttError::Transient`]. Метрики пишутся в `tracing` после попытки.
pub async fn transcribe_with_retry<T: VoiceTranscriber>(
    provider: &T,
    audio: &[u8],
    mime: &str,
) -> Result<Transcript, SttError> {
    let mut last_err: Option<SttError> = None;
    let provider_name = provider.provider_name();

    for attempt in 0..MAX_ATTEMPTS {
        match provider.transcribe(audio, mime).await {
            Ok(transcript) => {
                tracing::info!(
                    audio_bytes = audio.len(),
                    provider = provider_name,
                    attempts = attempt + 1,
                    duration_secs = transcript.duration_secs,
                    "stt: транскрипт получен"
                );
                return Ok(transcript);
            }
            Err(err) => {
                let transient = err.is_transient();
                tracing::warn!(
                    audio_bytes = audio.len(),
                    provider = provider_name,
                    attempts = attempt + 1,
                    kind = if transient { "transient" } else { "permanent" },
                    error = %err,
                    "stt: попытка не удалась"
                );
                last_err = Some(err);
                if !transient {
                    let fatal = last_err.take().expect("ошибка сохранена выше в этой ветке");
                    return Err(fatal);
                }
                if attempt + 1 < MAX_ATTEMPTS {
                    let delay_ms = RETRY_BASE_DELAY_MS * 2u64.pow(u32::from(attempt));
                    sleep(Duration::from_millis(delay_ms)).await;
                }
            }
        }
    }

    let err = last_err.unwrap_or_else(|| SttError::Transient("нет попыток".to_owned()));
    // Ошибка STT долетела: один инкремент `stt_failures` на задачу (не на попытку —
    // кардинальность метки `code` ограничена классами, а не попытками). Permanent (4xx,
    // например 415) и Transient-истощение (429/5xx) учитываются одинаково.
    crate::metrics::record_stt_failure(err.is_success_code());
    Err(err)
}
