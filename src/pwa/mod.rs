//! PWA-вход (ТЗ docs/ops/pwa-tz.md §3): генерация кодов и токенов, хеширование,
//! нормализация имен устройств.
//!
//! Инварианты:
//! - токен = 32 случайных байта → base64url (без `=`); в БД хранится только
//!   `sha256(token)` — сырых токенов в БД/логах/отчётах нет;
//! - код = 6 цифр, уникален среди `pending`-заявок (проверяет маршрут, не модуль);
//! - `device_name` — текст ≤64 символов после отсечения управляющих символов
//!   (ТЗ §3.3, 422 при пустом имени).

use aes_gcm::aead::{OsRng, rand_core::RngCore};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
use sha2::{Digest, Sha256};

/// Длина кода в цифрах (ТЗ §3.2).
pub const CODE_LEN: usize = 6;

/// Максимальная длина `device_name` после нормализации (ТЗ §3.3).
pub const MAX_DEVICE_NAME: usize = 64;

/// Сгенерировать 32 случайных байта (CSPRNG, via `OsRng`).
pub fn generate_token_bytes() -> [u8; 32] {
    let mut buf = [0u8; 32];
    let mut rng = OsRng;
    RngCore::fill_bytes(&mut rng, &mut buf);
    buf
}

/// Токен в человекочитаемом виде: base64url без паддинга.
pub fn token_from_bytes(bytes: &[u8]) -> String {
    B64URL.encode(bytes)
}

/// Шестицифровый код (0..=999999, ведущие нули сохраняются при форматировании).
pub fn generate_code() -> u32 {
    let mut buf = [0u8; 4];
    let mut rng = OsRng;
    RngCore::fill_bytes(&mut rng, &mut buf);
    u32::from_le_bytes(buf) % 1_000_000
}

/// Формат кода для передачи боту: "6 цифр" (ТЗ §3.4).
pub fn format_code(code: u32) -> String {
    format!("{code:0width$}", width = CODE_LEN)
}

/// sha256(token) в hex — только так токен появляется в БД и в логах.
pub fn sha256_token(token: &str) -> String {
    hex_encode(Sha256::digest(token.as_bytes()))
}

/// Нормализация `device_name` (ТЗ §3.3): управляющие символы отсекаются,
/// пробелы trim, длиннее 64 символов — обрезка, пустой после очистки — `None`.
pub fn normalize_device_name(raw: &str) -> Option<String> {
    let cleaned: String = raw.chars().filter(|ch| !ch.is_control()).collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut end = trimmed.chars().count();
    if end > MAX_DEVICE_NAME {
        end = MAX_DEVICE_NAME;
    }
    let short: String = trimmed.chars().take(end).collect();
    Some(short)
}

/// hex-кодирование байтов.
fn hex_encode(bytes: impl AsRef<[u8]>) -> String {
    let mut out = String::with_capacity(bytes.as_ref().len() * 2);
    for b in bytes.as_ref() {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_is_base64url_no_pad_and_32_bytes_backed() {
        let bytes = generate_token_bytes();
        let token = token_from_bytes(&bytes);
        // 32 байта → base64url без паддинга = 43 символа.
        assert_eq!(token.len(), 43);
        assert!(!token.contains('='));
        assert!(!token.contains('+'));
        assert!(!token.contains('/'));
    }

    #[test]
    fn code_is_six_digits_and_unique_enough() {
        let code = generate_code();
        assert!(code < 1_000_000);
        let formatted = format_code(code);
        assert_eq!(formatted.len(), 6);
        assert!(formatted.chars().all(|c| c.is_ascii_digit()));
    }

    #[test]
    fn hash_is_hex_and_stable() {
        let token = "test-token-value";
        let hash = sha256_token(token);
        assert_eq!(hash.len(), 64);
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(hash, sha256_token(token));
        assert_ne!(hash, sha256_token("other-token"));
    }

    #[test]
    fn device_name_trims_and_truncates() {
        assert_eq!(
            normalize_device_name("  iPhone  ").as_deref(),
            Some("iPhone")
        );
        assert_eq!(
            normalize_device_name("a\u{0007}b\u{0001}").as_deref(),
            Some("ab")
        );
        assert_eq!(normalize_device_name("   "), None);
        let long = "x".repeat(200);
        assert_eq!(normalize_device_name(&long).unwrap().len(), 64);
        // Много байтов с многобайтовыми символами не должны ломать границу.
        let unicode = "ы".repeat(100);
        assert_eq!(normalize_device_name(&unicode).unwrap().chars().count(), 64);
    }
}
