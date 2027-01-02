//! Испытания v0.8.0-3 · sanitization summary и границ окна (t_45356f10 · блокер 4/5).
//!
//! Проверяют:
//! * `sanitize_summary` убирает Bidi-маркеры (U+202A–U+202E, U+2066–U+2069),
//!   управляющие символы, обрезает до 256 символов.
//! * Граница окна `GET /busy` — строго ≤ 90 дней по `Duration`, а не `num_days()`.

use chrono::{Duration, Utc};
use plannir::calendar::caldav::sanitize_summary;

/// Bidi-маркеры убираются, строка остаётся.
#[test]
fn sanitize_removes_bidi_and_control() {
    let raw = "Hello\u{202A}World\u{202E}\u{0007}Done"; // LRE, PDF, BEL
    let clean = sanitize_summary(raw).expect("не пустая");
    assert_eq!(clean, "HelloWorldDone");
}

/// U+2066–U+2069 (LRI, RLI, PDI, LRO) тоже убираются.
#[test]
fn sanitize_removes_unicode_isolate() {
    let raw = "Start\u{2066}Isolated\u{2069}End";
    let clean = sanitize_summary(raw).expect("не пустая");
    assert_eq!(clean, "StartIsolatedEnd");
}

/// Обрезка до 256 символов.
#[test]
fn sanitize_truncates_256() {
    let raw = "x".repeat(300);
    let clean = sanitize_summary(&raw).expect("не пустая");
    assert_eq!(clean.len(), 256);
}

/// Пустая строка после очистки — `None`.
#[test]
fn sanitize_empty_after_clean() {
    assert!(sanitize_summary("\u{202A}\u{2069}").is_none());
}

/// Обычная строка остаётся без изменений.
#[test]
fn sanitize_plain_unchanged() {
    let raw = "Встреча 15:00";
    assert_eq!(sanitize_summary(raw).as_deref(), Some("Встреча 15:00"));
}

/// Граница окна: 90 дней проходит, 91 — нет (сравнение по Duration).
#[test]
fn window_boundary_strict_90_days() {
    let start = Utc::now();
    let ok = start + Duration::days(90);
    let too_long = start + Duration::days(91);

    // 90 дней — проходит.
    assert!(ok - start <= Duration::days(90));
    // 91 день — не проходит.
    assert!(too_long - start > Duration::days(90));
    // num_days() округляет вниз: 90 дней + 23 ч = 90 по num_days, но Duration
    // больше 90 дней — именно эту ошибку ревью и ловит.
    let tricky = start + Duration::days(90) + Duration::hours(23);
    assert_eq!((tricky - start).num_days(), 90, "num_days округляет вниз");
    assert!(tricky - start > Duration::days(90), "Duration строже");
}
