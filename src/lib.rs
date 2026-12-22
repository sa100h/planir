//! «Планир» — Rust-каркас backend'а для Telegram-планировщика задач.
//!
//! Это каркас (zero business logic): восемь функциональных модулей, куда на
//! следующих этапах (P1–P9) будет добавлена логика. Здесь — только модули,
//! зависимости и точки входа (`server`, `jobs`).

// --- Инфраструктура приложения (P0-T5) ---
pub mod config;
pub mod error;
pub mod metrics; // P9-T2: экспозиция метрик в Prometheus (`/metrics`, `install` в server/jobs).
pub mod ratelimit;
pub mod shutdown;
pub mod state;

// --- Функциональные модули (список зафиксирован в ТЗ §3, П0-Т1) ---
pub mod admin;
pub mod auth;
pub mod bot;
pub mod calendar;
pub mod categories;
pub mod crypto;
pub mod db;
pub mod feedback;
pub mod http;
pub mod jobs;
pub mod priorities;
pub mod privacy;
pub mod pwa;
pub mod reminders;
pub mod storage;
pub mod tasks;
pub mod telemetry;
pub mod timefmt;
pub mod users;
pub mod voice;
