//! Маршруты Mini App API (P1+).
//!
//! Каждая тема — отдельный модуль со своим `router()`: модуль отдаёт группу
//! маршрутов, а `src/http/mod.rs::router()` собирает их вместе с каркасными
//! `/healthz`/`/readyz` и middleware.

pub mod confirmations;
pub mod me;
pub mod tasks;
pub mod voice;
pub mod webhook;
