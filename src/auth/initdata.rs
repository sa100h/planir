//! Проверка и разбор Telegram `initData` (P1-T1).
//!
//! Схема подписи (официальная документация Telegram Mini Apps):
//! `secret_key = HMAC_SHA256(key = "WebAppData", data = bot_token)`, затем
//! `hash = HMAC_SHA256(key = secret_key, data = data_check_string)`, где
//! `data_check_string` — пары `key=value` (кроме `hash`), отсортированные по
//! ключу и соединённые `\n`. Значения берутся уже percent-decoded.
//!
//! Дисциплина безопасности (ТЗ §12):
//! * сравнение подписи — константное по времени (`Mac::verify_slice`);
//! * поля разбираются **только** после успешной проверки подписи;
//! * `auth_date` старше [`AUTH_TTL_SECS`] — отказ;
//! * ни `initData`, ни `bot_token` не логируются, ошибки не содержат значений.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

/// Время жизни подписи: 1 час.
pub const AUTH_TTL_SECS: i64 = 60 * 60;

/// Допустимое опережение часов клиента, секунды.
pub const CLOCK_SKEW_SECS: i64 = 60;

/// Ошибка валидации `initData`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InitDataError {
    /// Строка пуста.
    #[error("initData пуст")]
    Empty,
    /// Нет поля `hash`.
    #[error("в initData отсутствует hash")]
    MissingHash,
    /// Нет поля `auth_date`.
    #[error("в initData отсутствует auth_date")]
    MissingAuthDate,
    /// `auth_date` не число или из будущего.
    #[error("auth_date некорректен")]
    InvalidAuthDate,
    /// Подпись не совпала.
    #[error("подпись не совпадает")]
    BadSignature,
    /// Подпись истекла.
    #[error("подпись истекла")]
    Expired,
    /// Поле `user` отсутствует или не разобрано.
    #[error("поле user отсутствует или не разобрано")]
    InvalidUser,
    /// Некорректное percent-кодирование.
    #[error("некорректное percent-кодирование")]
    MalformedEncoding,
}

/// Пользователь из `initData`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TelegramUser {
    /// Telegram user id.
    pub id: i64,
    /// Имя.
    #[serde(default)]
    pub first_name: String,
    /// Фамилия.
    #[serde(default)]
    pub last_name: Option<String>,
    /// Username.
    #[serde(default)]
    pub username: Option<String>,
    /// Язык интерфейса.
    #[serde(default)]
    pub language_code: Option<String>,
    /// Premium-подписка.
    #[serde(default)]
    pub is_premium: Option<bool>,
}

/// Проверенные данные `initData`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedInitData {
    /// Пользователь (разобран только после валидной подписи).
    pub user: TelegramUser,
    /// Метка времени подписи (Unix-секунды).
    pub auth_date: i64,
    /// `query_id`, если передан.
    pub query_id: Option<String>,
}

impl VerifiedInitData {
    /// Истекла ли подпись к моменту `now`.
    pub fn is_expired_at(&self, now: i64) -> bool {
        now - self.auth_date > AUTH_TTL_SECS
    }
}

/// Проверить `initData` относительно текущего времени.
///
/// # Ошибки
/// [`InitDataError`] — пустая строка, отсутствие/подделка подписи, истёкший
/// `auth_date`, нечитаемый `user`.
pub fn verify(init_data: &str, bot_token: &str) -> Result<VerifiedInitData, InitDataError> {
    verify_at(init_data, bot_token, unix_now())
}

/// Проверить `initData` относительно заданного времени (для испытаний и replay-защиты).
///
/// # Ошибки
/// [`InitDataError`] — см. [`verify`].
pub fn verify_at(
    init_data: &str,
    bot_token: &str,
    now: i64,
) -> Result<VerifiedInitData, InitDataError> {
    if init_data.trim().is_empty() {
        return Err(InitDataError::Empty);
    }

    let fields = parse_fields(init_data)?;

    let provided_hash = fields.get("hash").ok_or(InitDataError::MissingHash)?;
    let provided = hex_decode(provided_hash).ok_or(InitDataError::BadSignature)?;

    let check_string = data_check_string(&fields);
    let secret = secret_key(bot_token)?;
    let mut mac = HmacSha256::new_from_slice(&secret).map_err(|_| InitDataError::BadSignature)?;
    mac.update(check_string.as_bytes());
    // Константное по времени сравнение: `verify_slice` не «раннее выходит» на
    // первом несовпавшем байте.
    mac.verify_slice(&provided)
        .map_err(|_| InitDataError::BadSignature)?;

    // --- Ниже — только после валидной подписи ---
    let auth_date = fields
        .get("auth_date")
        .ok_or(InitDataError::MissingAuthDate)?
        .parse::<i64>()
        .map_err(|_| InitDataError::InvalidAuthDate)?;
    if now - auth_date > AUTH_TTL_SECS {
        return Err(InitDataError::Expired);
    }
    if auth_date - now > CLOCK_SKEW_SECS {
        return Err(InitDataError::InvalidAuthDate);
    }

    let user_json = fields.get("user").ok_or(InitDataError::InvalidUser)?;
    let user: TelegramUser =
        serde_json::from_str(user_json).map_err(|_| InitDataError::InvalidUser)?;
    if user.id == 0 {
        return Err(InitDataError::InvalidUser);
    }

    Ok(VerifiedInitData {
        user,
        auth_date,
        query_id: fields.get("query_id").cloned(),
    })
}

/// Собрать подпись для набора **декодированных** полей.
///
/// Нужна генератору векторов и испытаниям; в рантайме не используется.
///
/// # Ошибки
/// [`InitDataError::BadSignature`] — недостижимая ошибка ключа HMAC.
pub fn sign_fields(fields: &[(&str, &str)], bot_token: &str) -> Result<String, InitDataError> {
    let map: BTreeMap<String, String> = fields
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect();
    let secret = secret_key(bot_token)?;
    let mut mac = HmacSha256::new_from_slice(&secret).map_err(|_| InitDataError::BadSignature)?;
    mac.update(data_check_string(&map).as_bytes());
    Ok(hex_encode(&mac.finalize().into_bytes()))
}

/// `data_check_string`: отсортированные пары без `hash`, соединённые `\n`.
fn data_check_string(fields: &BTreeMap<String, String>) -> String {
    fields
        .iter()
        .filter(|(key, _)| key.as_str() != "hash")
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `secret_key = HMAC_SHA256(key = "WebAppData", data = bot_token)`.
fn secret_key(bot_token: &str) -> Result<Vec<u8>, InitDataError> {
    let mut mac =
        HmacSha256::new_from_slice(b"WebAppData").map_err(|_| InitDataError::BadSignature)?;
    mac.update(bot_token.as_bytes());
    Ok(mac.finalize().into_bytes().to_vec())
}

/// Разобрать `key=value`-пары, percent-декодировав ключи и значения.
fn parse_fields(init_data: &str) -> Result<BTreeMap<String, String>, InitDataError> {
    let mut fields = BTreeMap::new();
    for pair in init_data.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        fields.insert(percent_decode(key)?, percent_decode(value)?);
    }
    Ok(fields)
}

/// Percent-декодирование (`%XX`, `+` → пробел) c проверкой UTF-8.
fn percent_decode(value: &str) -> Result<String, InitDataError> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' => {
                let pair = bytes
                    .get(index + 1..index + 3)
                    .ok_or(InitDataError::MalformedEncoding)?;
                let high = hex_digit(pair[0]).ok_or(InitDataError::MalformedEncoding)?;
                let low = hex_digit(pair[1]).ok_or(InitDataError::MalformedEncoding)?;
                out.push((high << 4) | low);
                index += 3;
            }
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| InitDataError::MalformedEncoding)
}

/// Значение одного hex-разряда.
fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Hex-декодирование строки с нечётной длиной/посторонними символами — `None`.
fn hex_decode(value: &str) -> Option<Vec<u8>> {
    let (pairs, remainder) = value.as_bytes().as_chunks::<2>();
    if !remainder.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(pairs.len());
    for pair in pairs {
        let high = hex_digit(pair[0])?;
        let low = hex_digit(pair[1])?;
        out.push((high << 4) | low);
    }
    Some(out)
}

/// Hex-кодирование в нижний регистр.
fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Текущее время в Unix-секундах (`0`, если часы сломаны — тогда подпись истекшая).
fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "123456:TEST-FIXTURE-TOKEN";

    #[test]
    fn percent_decoding_handles_utf8_and_plus() {
        assert_eq!(percent_decode("a%20b").unwrap_or_default(), "a b");
        assert_eq!(percent_decode("a+b").unwrap_or_default(), "a b");
        assert_eq!(
            percent_decode("%D0%9F%D1%80%D0%B8%D0%B2%D0%B5%D1%82").unwrap_or_default(),
            "Привет"
        );
        assert_eq!(percent_decode("100%25").unwrap_or_default(), "100%");
        assert_eq!(percent_decode("%zz"), Err(InitDataError::MalformedEncoding));
        assert_eq!(percent_decode("%d"), Err(InitDataError::MalformedEncoding));
    }

    #[test]
    fn data_check_string_sorts_and_skips_hash() {
        let mut fields = BTreeMap::new();
        fields.insert("hash".to_owned(), "deadbeef".to_owned());
        fields.insert("user".to_owned(), "{}".to_owned());
        fields.insert("auth_date".to_owned(), "1700000000".to_owned());
        assert_eq!(data_check_string(&fields), "auth_date=1700000000\nuser={}");
    }

    #[test]
    fn hex_round_trip() {
        let decoded = hex_decode("0a0bff").unwrap_or_default();
        assert_eq!(decoded, vec![0x0a, 0x0b, 0xff]);
        assert_eq!(hex_encode(&decoded), "0a0bff");
        assert_eq!(hex_decode("0a0b"), Some(vec![0x0a, 0x0b]));
        assert_eq!(hex_decode("abc"), None);
        assert_eq!(hex_decode("zz"), None);
    }

    #[test]
    fn signature_round_trip_with_fixture_token() {
        let fields = [("auth_date", "1800000000"), ("user", "{\"id\":7}")];
        let hash = sign_fields(&fields, TOKEN).unwrap_or_default();
        let init_data = format!("auth_date=1800000000&user=%7B%22id%22%3A7%7D&hash={hash}");

        let Ok(verified) = verify_at(&init_data, TOKEN, 1_800_000_000) else {
            panic!("подпись с фикстурным токеном не сошлась");
        };
        assert_eq!(verified.user.id, 7);

        // Тот же payload, но другой токен — отказ.
        assert_eq!(
            verify_at(&init_data, "123456:OTHER-TOKEN", 1_800_000_000),
            Err(InitDataError::BadSignature)
        );
    }

    /// Фиксированный вектор: значение посчитано НЕЗАВИСИМО на stdlib Python
    /// (`hmac.new(b"WebAppData", token).digest()` → `hmac.new(secret, dcs)`),
    /// то есть реализация сверена с другой реализацией той же схемы.
    #[test]
    fn signature_matches_independent_python_vector() {
        let user = r#"{"id":42,"first_name":"Owner","username":"testuser","language_code":"ru"}"#;
        let fields = [
            ("auth_date", "1800000000"),
            ("query_id", "AAF"),
            ("user", user),
        ];
        assert_eq!(
            sign_fields(&fields, TOKEN).unwrap_or_default(),
            "3cf6670474b3a2c2e00922a208795991dc329d66e56f0447fa615dde25dac358"
        );
    }
}
