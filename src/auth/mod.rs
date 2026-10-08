//! «Планир» — модуль авторизации.
//!
//! P1-T1: проверка Telegram `initData` (HMAC-SHA256, TTL 1 час) и axum-extractor
//! [`AuthUser`]. Rate-limit — P1-T3.

pub mod extractor;
pub mod initdata;

pub use extractor::{AuthUser, INIT_DATA_HEADER};
pub use initdata::{InitDataError, TelegramUser, VerifiedInitData, verify};
