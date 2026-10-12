//! P8-T2 · маскирование персональных данных в логах.
//!
//! Логи уходят наружу: в journald, в сборщик, в файл на диске. Значит, всё, что
//! в них попадает, живёт вне контура защиты БД. Поэтому в лог не должны
//! попадать ни Telegram-идентификаторы, ни адреса почты, ни расшифровки голоса
//! (транскрипт хранится в приватном объектном хранилище, а не в тексте лога).
//!
//! Два механизма:
//!
//! * [`Masker`] — чистые функции маскирования ([`Masker::uid`],
//!   [`Masker::email`], [`Masker::text`]), годные и для лога, и для ответа API;
//! * [`MaskedFormat`] — формат событий `tracing`, который сам применяет маску к
//!   полям с «чувствительными» именами. Формат нужен потому, что имя поля
//!   (`tg_user_id`) ничего не говорит о том, кто его пишет: ставить маску
//!   руками в каждой строке `tracing::info!` — значит однажды забыть.
//!
//! # Что именно скрывается
//!
//! С включённой солью (`PII_SALT`) идентификатор превращается в первые 10
//! hex-символов `sha256(соль ‖ имя ‖ значение)`: по нему можно склеить события
//! одного пользователя в рамках одной инсталляции, но восстановить сам id
//! перебором нельзя. Без соли остаётся только усечение (последние три цифры) —
//! это заметно слабее, поэтому старт без соли пишет предупреждение, а в
//! `deploy/hardening.md` она обязательна для прода.
//!
//! Полные идентификаторы не пропадают из системы: они лежат в БД, доступной
//! только сервису, — лог не является местом для их хранения.
//!
//! # Границы
//!
//! Поля span'ов печатаются штатным форматёром (их немного: `request_id`,
//! `method`, `path`) и **не** проходят через маску — персональные данные в поля
//! span'ов не класть, только в события. Испытание `tests/pii_mask.rs` проверяет
//! и маску событий, и то, что `request_id` со span'а не потерялся.

use std::fmt;
use std::sync::Arc;

use sha2::{Digest as _, Sha256};
use tracing::field::{Field, Visit};
use tracing::{Event, Subscriber};
use tracing_subscriber::fmt::format::{FormatEvent, FormatFields, Writer};
use tracing_subscriber::fmt::{FmtContext, FormattedFields};
use tracing_subscriber::registry::LookupSpan;

use crate::config::Config;

/// Сколько hex-символов хэша остаётся в маскированном идентификаторе.
const UID_HASH_CHARS: usize = 10;

/// Сколько последних цифр идентификатора остаётся при усечении (без соли).
const UID_TRUNCATED_DIGITS: usize = 3;

/// Замена скрытого значения.
pub const REDACTED: &str = "[скрыто]";

/// Поля, значения которых не попадают в лог открытыми.
///
/// Имена — из фактического кода (`grep -rn 'tg_user_id\|chat_id\|email\|transcript' src`),
/// а не из общих соображений: маска обязана покрывать те места, которые есть.
const SENSITIVE_FIELDS: &[&str] = &[
    "tg_user_id",
    "chat_id",
    "email",
    "transcript",
    "text",
    "title",
];

/// Маска персональных данных.
///
/// Клонируется дёшево (`Arc` внутри не нужен: соль — короткая строка), но в
/// форматёре живёт под `Arc`, потому что `FormatEvent` требует `Send + Sync` и
/// разделяется между потоками подписчика.
#[derive(Debug, Clone)]
pub struct Masker {
    /// Соль ключевого хэша; `None` — соли нет, только усечение.
    salt: Option<Vec<u8>>,
}

impl Masker {
    /// Маска с солью (`None` — без соли, идентификаторы усекаются).
    pub fn new(salt: Option<&str>) -> Self {
        let salt = salt
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| value.as_bytes().to_vec());
        Self { salt }
    }

    /// Маска из конфигурации сервиса (`PII_SALT`).
    pub fn from_config(config: &Config) -> Self {
        Self::new(config.pii_salt.as_ref().map(|salt| salt.expose()))
    }

    /// Есть ли соль (хэш вместо усечения).
    pub fn has_salt(&self) -> bool {
        self.salt.is_some()
    }

    /// Замаскировать Telegram-идентификатор.
    ///
    /// Со стабильным ключом значение одинаково во всех записях и перезапусках —
    /// именно это и нужно, чтобы связывать события одного пользователя.
    pub fn uid(&self, id: i64) -> String {
        match &self.salt {
            Some(salt) => {
                let mut hasher = Sha256::new();
                hasher.update(salt);
                hasher.update(b":tg:");
                hasher.update(id.to_string().as_bytes());
                let digest = hasher.finalize();
                let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
                format!("u_{}", &hex[..UID_HASH_CHARS])
            }
            None => {
                let digits = id.unsigned_abs().to_string();
                let keep = digits.len().saturating_sub(UID_TRUNCATED_DIGITS);
                let tail: String = digits.chars().skip(keep).collect();
                format!("u_***{tail}")
            }
        }
    }

    /// Замаскировать адрес почты: домен остаётся (нужен для диагностики
    /// доставки), локальная часть скрывается.
    pub fn email(&self, email: &str) -> String {
        match email.split_once('@') {
            Some((local, domain)) if !domain.is_empty() => {
                let head: String = local.chars().take(1).collect();
                match head.is_empty() {
                    true => format!("***@{domain}"),
                    false => format!("{head}***@{domain}"),
                }
            }
            // Не почта — обращаемся как с произвольным текстом.
            _ => self.text(email),
        }
    }

    /// Замаскировать свободный текст (расшифровка голоса, заголовок задачи).
    pub fn text(&self, text: &str) -> String {
        format!("{REDACTED} ({} симв.)", text.chars().count())
    }

    /// Чувствительно ли поле с таким именем.
    pub fn is_sensitive_field(field: &str) -> bool {
        SENSITIVE_FIELDS.contains(&field)
    }

    /// Замаскировать значение поля по его имени (незнакомые поля не трогаем).
    pub fn mask_field(&self, field: &str, value: &str) -> String {
        match field {
            "email" => self.email(value),
            "transcript" | "text" | "title" => self.text(value),
            "tg_user_id" | "chat_id" => match value.parse::<i64>() {
                Ok(id) => self.uid(id),
                Err(_) => self.text(value),
            },
            _ => value.to_owned(),
        }
    }
}

/// Формат событий `tracing` с маскированием полей.
///
/// Повторяет назначение штатного форматёра (`json` для прода, строка для dev),
/// но значения чувствительных полей прогоняет через [`Masker`].
pub struct MaskedFormat {
    masker: Arc<Masker>,
    json: bool,
}

impl MaskedFormat {
    /// Формат с заданной маской; `json` — одна JSON-строка на событие.
    pub fn new(masker: Arc<Masker>, json: bool) -> Self {
        Self { masker, json }
    }
}

impl<S, N> FormatEvent<S, N> for MaskedFormat
where
    S: Subscriber + for<'lookup> LookupSpan<'lookup>,
    N: for<'writer> FormatFields<'writer> + 'static,
{
    fn format_event(
        &self,
        ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let metadata = event.metadata();
        let mut fields = Fields::default();
        event.record(&mut fields);
        let message = fields.message.take().unwrap_or_default();
        let span_context = span_context(ctx);

        if self.json {
            let mut object = serde_json::Map::new();
            object.insert(
                "timestamp".to_owned(),
                serde_json::Value::String(chrono::Utc::now().to_rfc3339()),
            );
            object.insert(
                "level".to_owned(),
                serde_json::Value::String(metadata.level().as_str().to_lowercase()),
            );
            object.insert(
                "target".to_owned(),
                serde_json::Value::String(metadata.target().to_owned()),
            );
            object.insert("message".to_owned(), serde_json::Value::String(message));
            if let Some(span) = span_context {
                object.insert("span".to_owned(), serde_json::Value::String(span));
            }
            for (name, value) in fields.masked(&self.masker) {
                object.insert(name, serde_json::Value::String(value));
            }
            writeln!(writer, "{}", serde_json::Value::Object(object))
        } else {
            write!(
                writer,
                "[{}] {} ",
                chrono::Utc::now().to_rfc3339(),
                metadata.level().as_str().to_lowercase()
            )?;
            if let Some(span) = span_context {
                write!(writer, "{span} ")?;
            }
            write!(writer, "{message}")?;
            for (name, value) in fields.masked(&self.masker) {
                write!(writer, " {name}={value}")?;
            }
            writeln!(writer)
        }
    }
}

/// Контекст span'ов события (`http{request_id=… method=… path=…}`).
fn span_context<S, N>(ctx: &FmtContext<'_, S, N>) -> Option<String>
where
    S: Subscriber + for<'lookup> LookupSpan<'lookup>,
    N: for<'writer> FormatFields<'writer> + 'static,
{
    let scope = ctx.event_scope()?;
    let mut rendered = String::new();
    for span in scope.from_root() {
        if !rendered.is_empty() {
            rendered.push(':');
        }
        rendered.push_str(span.name());
        let extensions = span.extensions();
        if let Some(fields) = extensions.get::<FormattedFields<N>>() {
            // `FormattedFields::fields` — публичное поле, а не метод.
            let fields = fields.fields.as_str();
            if !fields.is_empty() {
                rendered.push('{');
                rendered.push_str(fields);
                rendered.push('}');
            }
        }
    }
    match rendered.is_empty() {
        true => None,
        false => Some(rendered),
    }
}

/// Поля события: сообщение отдельно, остальные — списком в порядке записи.
#[derive(Default)]
struct Fields {
    message: Option<String>,
    other: Vec<(String, String)>,
}

impl Fields {
    /// Поля с применённой маской.
    fn masked(&self, masker: &Masker) -> Vec<(String, String)> {
        self.other
            .iter()
            .map(|(name, value)| {
                let value = match Masker::is_sensitive_field(name) {
                    true => masker.mask_field(name, value),
                    false => value.clone(),
                };
                (name.clone(), value)
            })
            .collect()
    }

    /// Записать поле, отделив сообщение.
    fn push(&mut self, field: &Field, value: String) {
        match field.name() {
            "message" => self.message = Some(value),
            name => self.other.push((name.to_owned(), value)),
        }
    }
}

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.push(field, format!("{value:?}"));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.push(field, value.to_owned());
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.push(field, value.to_string());
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.push(field, value.to_string());
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        self.push(field, value.to_string());
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.push(field, value.to_string());
    }

    fn record_error(&mut self, field: &Field, value: &(dyn std::error::Error + 'static)) {
        self.push(field, value.to_string());
    }
}
