//! Модуль `users` (P1-T2 · users-me-api).
//!
//! Реализует обработку профиля: bootstrap при первом заходе, согласие на
//! обработку данных (AC «403 без согласия»), рекомендации дефолного напоминания
//! (AC «Дефолтые напоминания в PROTECTED переписке»), удаление аккаунта
//! (AC «Удаление аккаунта» `DELETE /me`).
//!
//! Структура:
//! - `mod repo` — уровень доступа к данным (`UsersRepo` + `SqlxUsersRepo`).
//! - `mod service` — facade-слой (`ProfileService`) — bootstrap/согласие/валидация.
//! - `mod dto` — структуры данных (`UserRecord`, `UpdateProfile`).

pub mod dto;
pub mod repo;
pub mod service;

pub use dto::{UserRecord, UpdateProfile};
pub use repo::{SqlxUsersRepo, UsersRepo};
pub use service::ProfileService;

/// Смещение дефолного напоминания в минутах (AC «Дефолтые напоминания»).
pub const DEFAULT_OFFSET_MINUTES: i32 = 60;

/// Min-смещение дефолного напоминания в минутах (AC «Дефолтые напоминания»).
pub const MIN_OFFSET_MINUTES: i32 = 0;

/// Max-смещение дефолного напоминания в минутах (AC «Дефолтые напоминания»).
pub const MAX_OFFSET_MINUTES: i32 = 7 * 24 * 60;

/// Версия API, префикс пути (AC «GET /me — маршрут»): `/api/v1/me`.
pub const API_VERSION: &str = "/api/v1";
