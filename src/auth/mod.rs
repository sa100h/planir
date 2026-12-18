//! «Планир» — модуль авторизации.
//!
//! P1-T1: проверка Telegram `initData` (HMAC-SHA256, TTL 1 час) и axum-extractor
//! [`AuthUser`]. Rate-limit — P1-T3. 0.6.0-1: Bearer-вход по коду из бота
//! (PWA) — тот же extractor, второй путь.

pub mod extractor;
pub mod initdata;

pub use extractor::{AuthSource, AuthUser, INIT_DATA_HEADER};
pub use initdata::{InitDataError, TelegramUser, VerifiedInitData, verify};
