//! PWA-вход (ТЗ docs/ops/pwa-tz.md §3): генерация кодов и токенов, хеширование.
//!
//! Инварианты:
//! - токен = 32 случайных байта → base64url (без `=`); в БД хранится только
//!   `sha256(token)` — сырых токенов в БД/логах/отчётах нет;
//! - код = 6 цифр, уникален среди `pending`-заявок (проверяет маршрут, не модуль);
//! - `expires_at` = 180 дней от выдачи (ТЗ §3.1).

use aes_gcm::aead::{rand_core::RngCore, OsRng};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
use sha2::{Digest, Sha256};

/// TTL выданного токена, дни (ТЗ §3.1).
pub const TOKEN_TTL_DAYS: i64 = 180;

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
    format!("{code:06}")
}

/// sha256(token) в hex — только так токен появляется в БД и в логах.
pub fn sha256_token(token: &str) -> String {
    hex_encode(Sha256::digest(token.as_bytes()))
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
        assert_eq!(token.len(), 43); // 32 байта → base64url без паддинга = 43 символа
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
}
