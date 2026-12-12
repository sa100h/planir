//! Общий формат даты/времени с учётом таймзоны пользователя (0.3.0-12).
//!
//! Единственное место, где UTC превращается в местное время: напоминания
//! (`reminders::dispatch`), превью подтверждения голосового разбора
//! (`voice::confirm`), бот (`bot::handlers::tasks`, `bot::handlers::calendar`).
//! Сдвиг `tz_offset_minutes` берётся из профиля пользователя; если сдвиг — 0,
//! честно показываем UTC (с пометкой), иначе — локальное время без подписи.

use chrono::{DateTime, FixedOffset, Utc};

/// Местное время с учётом сдвига; невалидный сдвиг честно даёт UTC.
pub fn local(due: DateTime<Utc>, tz_offset_minutes: i32) -> DateTime<FixedOffset> {
    let offset = FixedOffset::east_opt(tz_offset_minutes * 60)
        // Невалидный сдвиг — честный UTC (0 секунд всегда валиден).
        .unwrap_or_else(|| FixedOffset::east_opt(0).expect("0 секунд — всегда валидно"));
    due.with_timezone(&offset)
}

/// Пометка UTC, когда местное время фактически совпадает с UTC.
fn utc_suffix(local: &DateTime<FixedOffset>) -> &'static str {
    if local.offset().local_minus_utc() == 0 {
        " UTC"
    } else {
        ""
    }
}

/// Полный формат («15.12.2026 13:00»), без времени — только дата.
pub fn fmt_full(due: DateTime<Utc>, tz_offset_minutes: i32, has_time: bool) -> String {
    let local = local(due, tz_offset_minutes);
    let suffix = utc_suffix(&local);
    if has_time {
        format!("{}{suffix}", local.format("%d.%m.%Y %H:%M"))
    } else {
        format!("{}{suffix}", local.format("%d.%m.%Y"))
    }
}

/// Короткий формат («15.12 13:00»), без времени — только дата.
pub fn fmt_short(due: DateTime<Utc>, tz_offset_minutes: i32, has_time: bool) -> String {
    let local = local(due, tz_offset_minutes);
    let suffix = utc_suffix(&local);
    if has_time {
        format!("{}{suffix}", local.format("%d.%m %H:%M"))
    } else {
        format!("{}{suffix}", local.format("%d.%m"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn full_format_converts_to_local_time() {
        let due = Utc.with_ymd_and_hms(2026, 12, 12, 10, 0, 0).unwrap();
        assert_eq!(fmt_full(due, 180, true), "12.12.2026 13:00");
        assert_eq!(fmt_full(due, 0, true), "12.12.2026 10:00 UTC");
    }

    #[test]
    fn short_format_drops_year_and_time_when_date_only() {
        let due = Utc.with_ymd_and_hms(2026, 12, 12, 10, 0, 0).unwrap();
        assert_eq!(fmt_short(due, 180, true), "12.12 13:00");
        assert_eq!(fmt_short(due, 180, false), "12.12");
        assert_eq!(fmt_short(due, 0, true), "12.12 10:00 UTC");
    }

    #[test]
    fn date_only_has_no_bogus_midnight_time() {
        let due = Utc.with_ymd_and_hms(2026, 12, 12, 0, 0, 0).unwrap();
        assert_eq!(fmt_short(due, 180, false), "12.12");
    }

    #[test]
    fn negative_offset_converts_backwards() {
        let due = Utc.with_ymd_and_hms(2026, 12, 12, 10, 0, 0).unwrap();
        assert_eq!(fmt_short(due, -300, true), "12.12 05:00");
    }

    #[test]
    fn invalid_offset_still_renders_utc() {
        let due = Utc.with_ymd_and_hms(2026, 12, 12, 10, 0, 0).unwrap();
        assert_eq!(fmt_short(due, 100_000, true), "12.12 10:00 UTC");
    }
}
