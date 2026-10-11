//! «Планир» — модуль синхронизации календаря.
//!
//! P0-T1: каркас. P5-T1: iCalendar-слой ([`ics`]) — событие из задачи и разбор
//! чужого календаря. P5-T2: интерфейс провайдера ([`provider`]) и конверт
//! секретов ([`crate::crypto::envelope`]). Транспорт (CalDAV) — P5-T3,
//! синхронизация — P5-T5.

pub mod caldav;
pub mod ics;
pub mod provider;
pub mod sync;
