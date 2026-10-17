//! Детерминированный разбор сроков из русской фразы (P4-T4, шаг 3).
//!
//! Правила (фиксированы спецификацией):
//! - даты: `ДД.ММ.ГГГГ [ЧЧ:ММ]`, `ГГГГ-ММ-ДД`, «завтра», «послезавтра»,
//!   «через N дней/недель» (цифры и русские слова), «в <день недели>»
//!   (ближайший день недели, включая сегодняшний);
//! - время: «в ЧЧ:ММ» (явное — приоритет), «утром» = 09:00, «днём» = 13:00,
//!   «вечером» = 18:00 (местное); ни даты, ни времени — `None` (срок не определён);
//! - «в ЧЧ:ММ» без даты → сегодня; если момент уже прошёл — завтра
//!   (голосовые сообщения о будущем);
//! - местное время считается через `FixedOffset::east_opt(tz_offset_minutes * 60)`;
//!   `tz_offset_minutes` — сдвиг из настроек пользователя (P4-T4b), дефолт —
//!   [`DEFAULT_TZ_OFFSET_MINUTES`]; наружу всегда `DateTime<Utc>`;
//! - внутри парсера **нет** `Utc::now()`: «сейчас» — поле `now` (инъекция);
//! - «на следующей неделе» в v1 не поддерживается → `None` (решение карты,
//!   зафиксировано в отчёте `docs/tasks/P4-T4.md`).

use chrono::{Datelike, Duration, FixedOffset, NaiveDate, NaiveDateTime, TimeZone as _, Utc};

/// Сдвиг таймзоны по умолчанию — 180 минут (+03:00, MSK).
///
/// P4-T4b: значение берётся из настроек пользователя (`users.tz_offset_minutes`),
/// но у того, кому настройка не задана (или её не удалось прочитать), срок
/// считается по этому сдвигу — как в v1 P4-T4. Живёт рядом с парсером, который
/// единственный его использует.
pub const DEFAULT_TZ_OFFSET_MINUTES: i32 = 180;

/// Детерминированный парсер дат: `now` — «сейчас» (инъекция),
/// `tz_offset_minutes` — сдвиг таймзоны пользователя (настройки; дефолт
/// [`DEFAULT_TZ_OFFSET_MINUTES`]).
#[derive(Debug, Clone)]
pub struct DateParser {
    pub now: chrono::DateTime<Utc>,
    pub tz_offset_minutes: i32,
}

impl DateParser {
    /// Парсер на заданный момент «сейчас» и сдвиг таймзоны пользователя.
    ///
    /// Конструктор не подставляет дефолт сам: «нет настройки → +180» решает
    /// вызывающий (P4-T5 читает настройку из БД), чтобы у значения был один
    /// источник.
    pub fn new(now: chrono::DateTime<Utc>, tz_offset_minutes: i32) -> Self {
        Self {
            now,
            tz_offset_minutes,
        }
    }

    /// Местный сдвиг таймзоны. `tz_offset_minutes * 60` всегда в ±18 часов —
    /// валидный диапазон `FixedOffset`, поэтому `expect` — константа.
    fn offset(&self) -> FixedOffset {
        FixedOffset::east_opt(self.tz_offset_minutes * 60).expect("сдвиг таймзоны в ±18 ч")
    }

    /// Разобрать срок фразы → момент, UTC. `None` — дата не найдена
    /// (ни явной, ни относительной формы; «на следующей неделе» в v1
    /// не поддерживается — тоже `None`).
    ///
    /// Время: явное «ЧЧ:ММ» → сегодня (завтра, если момент прошёл);
    /// «утром/днём/вечером» → 09:00/13:00/18:00 местного дня; при явной дате
    /// без времени — 09:00 местного дня; ни даты, ни времени — `None`.
    pub fn parse_due(&self, phrase: &str) -> Option<chrono::DateTime<Utc>> {
        let offset = self.offset();
        let local_now = self.now.with_timezone(&offset);
        let today = local_now.date_naive();
        // Токены — из нижнего регистра: «В пятницу» и «в пятницу» разбираются
        // одинаково (срок считается по самой фразе целиком, не по заголовку).
        let lowered = phrase.to_lowercase();
        let tokens = lowered.tokens();

        let local_date =
            explicit_local_date(&tokens).or_else(|| relative_local_date(&tokens, today));

        let local_date = match local_date {
            Some(date) => date,
            None => {
                // Никакой явной/относительной даты: явное время «ЧЧ:ММ»
                // (и слова «утром/днём/вечером») дают сегодня — если момент
                // прошёл, то завтра; совсем без времени → `None`.
                let (hour, minute) = time_phrase(&tokens)?;
                let naive =
                    NaiveDateTime::new(today, chrono::NaiveTime::from_hms_opt(hour, minute, 0)?);
                let mut moment = offset.from_local_datetime(&naive).single()?;
                if moment <= self.now {
                    moment += Duration::days(1);
                }
                return Some(moment.with_timezone(&Utc));
            }
        };

        let (hour, minute) = time_phrase(&tokens).unwrap_or((9, 0));

        let naive = NaiveDateTime::new(
            local_date,
            chrono::NaiveTime::from_hms_opt(hour, minute, 0)?,
        );
        let moment = offset.from_local_datetime(&naive).single()?;

        // Момент уже прошёл (явная дата «сегодня» до текущего момента) —
        // переносим на то же время следующего дня: будущее подразумевается.
        let mut due = moment;
        if due <= self.now {
            due += Duration::days(1);
        }
        Some(due.with_timezone(&Utc))
    }

    /// Разобрать «напоминание»: «за N минут/часов», «за час» → минуты до
    /// события. Остальные формы («за две недели») — `None`.
    pub fn parse_remind_offset(&self, phrase: &str) -> Option<i32> {
        let lowered = phrase.to_lowercase();
        let tokens: Vec<&str> = lowered.tokens();
        let words: Vec<&str> = tokens
            .iter()
            .map(|token| token.trim_matches(|c: char| !c.is_alphanumeric()))
            .collect();
        let za_pos = words.iter().position(|token| *token == "за")?;
        let idx = za_pos + 1;
        let first = words.get(idx).copied().unwrap_or("");

        // «за час» — подразумеваемое «за 1 час».
        if matches!(first, "час" | "часа" | "часов") {
            return Some(60);
        }

        let value = (word_number(first).or_else(|| parse_u16(first).map(u32::from))?) as i32;
        let unit = tokens.get(idx + 1)?;
        if unit.contains("минут") {
            Some(value)
        } else if unit.contains("час") {
            Some(value * 60)
        } else {
            None
        }
    }
}

/// Форматированный явный день в фразе: `ДД.ММ.ГГГГ` или `ГГГГ-ММ-ДД`.
fn explicit_local_date(tokens: &[&str]) -> Option<NaiveDate> {
    for token in tokens {
        if let Ok(date) = NaiveDate::parse_from_str(token, "%d.%m.%Y") {
            return Some(date);
        }
        if let Ok(date) = NaiveDate::parse_from_str(token, "%Y-%m-%d") {
            return Some(date);
        }
    }
    None
}

/// Относительный день: «послезавтра», «завтра», «через N дней/недель»
/// (в том числе без числа: «через день», «через неделю»), «<день недели>» —
/// ближайшее будущее.
fn relative_local_date(tokens: &[&str], today: NaiveDate) -> Option<NaiveDate> {
    if tokens.contains(&"послезавтра") {
        return Some(today + Duration::days(2));
    }
    if tokens.contains(&"завтра") {
        return Some(today + Duration::days(1));
    }

    if let Some(i) = tokens.iter().position(|token| *token == "через") {
        let next = tokens.get(i + 1)?;
        // Числа может не быть вовсе: «через неделю» = «через 1 неделю».
        let (value, unit) = match word_number(next).or_else(|| parse_u16(next).map(u32::from)) {
            Some(value) => (value, tokens.get(i + 2)?),
            None => (1, next),
        };
        let days = if unit.contains("недел") {
            i64::from(value) * 7
        } else if unit.contains("дн") {
            i64::from(value)
        } else {
            return None;
        };
        return Some(today + Duration::days(days));
    }

    tokens
        .iter()
        .find_map(|token| weekday_number(token))
        .map(|weekday| {
            let today_num = today.weekday().number_from_monday() as i32; // 1 = понедельник … 7 = воскресенье
            let delta = (weekday - today_num + 7) % 7;
            today + Duration::days(delta as i64)
        })
}

/// Время в фразе: явное «ЧЧ:ММ» приоритетнее слов («утром/днём/вечером»).
fn time_phrase(tokens: &[&str]) -> Option<(u32, u32)> {
    if let Some(hm) = tokens.iter().find_map(|token| clock_word(token)) {
        return Some(hm);
    }
    tokens.iter().find_map(|token| {
        let cleaned = token.trim_matches(|c: char| !c.is_alphanumeric());
        match cleaned {
            "утром" => Some((9, 0)),
            "днём" | "днем" => Some((13, 0)),
            "вечером" => Some((18, 0)),
            _ => None,
        }
    })
}

/// «ЧЧ:ММ» в токене.
fn clock_word(token: &str) -> Option<(u32, u32)> {
    let colon = token.find(':')?;
    let hours = parse_u16(&token[..colon])?;
    let minutes = token.get(colon + 1..).and_then(|rest| {
        rest.trim_end_matches(['.', ',', '!', '?'])
            .parse::<u16>()
            .ok()
    })?;
    if hours <= 23 && minutes <= 59 {
        Some((hours as u32, minutes as u32))
    } else {
        None
    }
}

/// Номер дня недели по имени (рус., любые падежи: «пятницу», «субботы»…).
fn weekday_number(token: &str) -> Option<i32> {
    let cleaned = token.trim_matches(|c: char| !c.is_alphanumeric());
    if cleaned.is_empty() {
        return None;
    }
    // Сопоставление по основам, а не по именительному падежу: в фразе день идёт
    // в винительном («в пятницу») или родительном («до субботы»), и «пятницу»
    // не начинается с «пятница».
    const WEEKDAYS: [(&str, i32); 7] = [
        ("понедельник", 1),
        ("вторник", 2),
        ("сред", 3),
        ("четверг", 4),
        ("пятниц", 5),
        ("суббот", 6),
        ("воскресен", 7),
    ];
    WEEKDAYS
        .iter()
        .find(|(stem, _)| cleaned.starts_with(stem))
        .map(|(_, number)| *number)
}

/// Русские числовые слова 1..20 («через два дня», «за две недели»).
fn word_number(token: &str) -> Option<u32> {
    const WORDS: [(&str, u32); 20] = [
        ("один", 1),
        ("одна", 1),
        ("одного", 1),
        ("два", 2),
        ("две", 2),
        ("трёх", 3),
        ("три", 3),
        ("четыре", 4),
        ("пять", 5),
        ("шесть", 6),
        ("семь", 7),
        ("восемь", 8),
        ("девять", 9),
        ("десять", 10),
        ("одиннадцать", 11),
        ("двенадцать", 12),
        ("тринадцать", 13),
        ("четырнадцать", 14),
        ("пятнадцать", 15),
        ("двадцать", 20),
    ];
    WORDS
        .iter()
        .find(|(word, _)| *word == token)
        .map(|(_, number)| *number)
}

fn parse_u16(token: &str) -> Option<u16> {
    token.parse::<u16>().ok()
}

/// Токенизация с обрезкой хвостовой пунктуации: `18:00,` → `18:00`.
trait PhraseExt {
    fn tokens(&self) -> Vec<&str>;
}

impl PhraseExt for str {
    fn tokens(&self) -> Vec<&str> {
        self.split_whitespace()
            .map(|token| {
                let trimmed = token.trim_matches(|c: char| !c.is_alphanumeric() && c != ':');
                if trimmed.is_empty() { token } else { trimmed }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parser(now: &str, tz: i32) -> DateParser {
        let now = chrono::DateTime::parse_from_rfc3339(now)
            .expect("константа в тесте")
            .with_timezone(&chrono::Utc);
        DateParser::new(now, tz)
    }

    fn z(s: &str) -> chrono::DateTime<Utc> {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%MZ")
            .expect("константа в тесте")
            .and_utc()
    }

    // — явные даты —
    #[test]
    fn dot_date_with_time() {
        let p = parser("2026-10-11T09:00:00Z", 180);
        assert_eq!(
            p.parse_due("Сдать отчёт 12.10.2026 18:00"),
            Some(z("2026-10-12T15:00Z"))
        );
    }

    #[test]
    fn iso_date_without_time_defaults_to_morning_local() {
        let p = parser("2026-10-11T09:00:00Z", 180);
        assert_eq!(
            p.parse_due("Купить билеты 2026-10-25"),
            Some(z("2026-10-25T06:00Z"))
        );
    }

    // — относительные —
    #[test]
    fn tomorrow_and_day_after() {
        let p = parser("2026-10-11T09:00:00Z", 180);
        assert_eq!(
            p.parse_due("Позвонить завтра"),
            Some(z("2026-10-12T06:00Z"))
        );
        assert_eq!(
            p.parse_due("Позвонить послезавтра"),
            Some(z("2026-10-13T06:00Z"))
        );
    }

    #[test]
    fn in_n_days_and_weeks_words_and_digits() {
        let p = parser("2026-10-11T09:00:00Z", 180);
        assert_eq!(
            p.parse_due("Созвон через 2 дня"),
            Some(z("2026-10-13T06:00Z"))
        );
        assert_eq!(
            p.parse_due("Созвон через два дня"),
            Some(z("2026-10-13T06:00Z"))
        );
        assert_eq!(
            p.parse_due("Сдать проект через неделю"),
            Some(z("2026-10-18T06:00Z"))
        );
        assert_eq!(
            p.parse_due("Сдать проект через 2 недели"),
            Some(z("2026-10-25T06:00Z"))
        );
    }

    #[test]
    fn nearest_future_weekday() {
        // now = 2026-10-11 (вс); «пятница» → 16.10, «понедельник» → 12.10.
        let p = parser("2026-10-11T09:00:00Z", 180);
        assert_eq!(
            p.parse_due("Встреча в пятницу"),
            Some(z("2026-10-16T06:00Z"))
        );
        assert_eq!(
            p.parse_due("Созвон в понедельник утром"),
            Some(z("2026-10-12T06:00Z"))
        );
        // «сегодняшний» день недели → ближайший — сегодня (13:00 местное).
        assert_eq!(
            p.parse_due("Выход в воскресенье днём"),
            Some(z("2026-10-11T10:00Z"))
        );
    }

    // — время дня и «в ЧЧ:ММ» —
    #[test]
    fn time_of_day_words() {
        // now = 12:00 местного: «утром» (09:00) уже прошло → завтра,
        // «днём» (13:00) и «вечером» (18:00) ещё впереди → сегодня.
        let p = parser("2026-10-11T09:00:00Z", 180);
        assert_eq!(
            p.parse_due("Принести воду утром"),
            Some(z("2026-10-12T06:00Z"))
        );
        // 13:00 местное = 10:00Z.
        assert_eq!(
            p.parse_due("Принести воду днём"),
            Some(z("2026-10-11T10:00Z"))
        );
        assert_eq!(
            p.parse_due("Принести воду вечером"),
            Some(z("2026-10-11T15:00Z"))
        );
    }

    #[test]
    fn time_only_today_or_tomorrow() {
        let p = parser("2026-10-11T09:00:00Z", 180);
        // 15:00 местное = 12:00Z > now → сегодня.
        assert_eq!(p.parse_due("Встреча в 15:00"), Some(z("2026-10-11T12:00Z")));
        // 08:00 местное = 05:00Z < now → завтра.
        assert_eq!(
            p.parse_due("Передать ключи в 08:00"),
            Some(z("2026-10-12T05:00Z"))
        );
    }

    #[test]
    fn explicit_date_in_past_is_shifted_to_tomorrow() {
        let p = parser("2026-10-11T09:00:00Z", 180);
        // Сегодня 11.10, 04:00 местное = 01:00Z — прошло → завтра.
        assert_eq!(
            p.parse_due("Встреча 11.10.2026 04:00"),
            Some(z("2026-10-12T01:00Z"))
        );
        // 13:00 местное = 10:00Z — ещё впереди → сегодня.
        assert_eq!(
            p.parse_due("Встреча 11.10.2026 13:00"),
            Some(z("2026-10-11T10:00Z"))
        );
    }

    // — напоминание —
    #[test]
    fn remind_offset_minutes_hours_and_words() {
        let p = parser("2026-10-11T09:00:00Z", 180);
        assert_eq!(p.parse_remind_offset("напомни за 15 минут"), Some(15));
        assert_eq!(p.parse_remind_offset("напомни за час"), Some(60));
        assert_eq!(p.parse_remind_offset("напомни за 2 часа"), Some(120));
        assert_eq!(p.parse_remind_offset("завтра за час"), Some(60));
        assert_eq!(
            p.parse_remind_offset("напомнить за две недели"),
            None,
            "«неделя» — не минута и не час"
        );
        assert_eq!(p.parse_remind_offset("без напоминания"), None);
    }

    // — мусор и пустое —
    #[test]
    fn garbage_returns_none_without_panic() {
        let p = parser("2026-10-11T09:00:00Z", 180);
        assert_eq!(p.parse_due(""), None);
        assert_eq!(p.parse_due("   "), None);
        assert_eq!(p.parse_due("🎉🔊"), None);
        assert_eq!(p.parse_remind_offset(""), None);
    }

    // — таймзона: не только MSK —
    #[test]
    fn tz_offset_is_not_hardcoded() {
        // UTC: «завтра» без времени = 09:00 местного = 12.10 09:00Z.
        let p = parser("2026-10-11T09:00:00Z", 0);
        assert_eq!(
            p.parse_due("Позвонить завтра"),
            Some(z("2026-10-12T09:00Z"))
        );
        // Аляска (−600): «сейчас» там 2026-10-10 23:00, значит «завтра» —
        // 11.10 09:00 местного = 19:00Z того же дня.
        let p = parser("2026-10-11T09:00:00Z", -600);
        assert_eq!(
            p.parse_due("Позвонить завтра"),
            Some(z("2026-10-11T19:00Z"))
        );
    }

    // — P4-T4b: сдвиг таймзоны берётся из настроек пользователя —
    #[test]
    fn default_offset_is_msk_and_constructor_wires_it() {
        assert_eq!(DEFAULT_TZ_OFFSET_MINUTES, 180, "дефолт v1 — MSK (+03:00)");
        let p = DateParser::new(z("2026-10-11T09:00Z"), DEFAULT_TZ_OFFSET_MINUTES);
        // 09:00 местного (+03:00) = 06:00Z.
        assert_eq!(
            p.parse_due("Позвонить завтра в 9:00"),
            Some(z("2026-10-12T06:00Z"))
        );
    }

    #[test]
    fn same_phrase_different_offsets_give_different_utc() {
        let msk = DateParser::new(z("2026-10-11T09:00Z"), 180);
        let plus10 = DateParser::new(z("2026-10-11T09:00Z"), 600);
        let a = msk.parse_due("завтра в 9");
        let b = plus10.parse_due("завтра в 9");
        assert_ne!(a, b, "сдвиг таймзоны обязан менять UTC-момент");
        // +180 (MSK): «завтра» = 12.10, 09:00 местного (слово «в 9» → 09:00) = 06:00Z.
        assert_eq!(a, Some(z("2026-10-12T06:00Z")));
        // +600 (UTC+10): «завтра» = 12.10, 09:00 местного = 23:00Z 11.10.
        assert_eq!(b, Some(z("2026-10-11T23:00Z")));
    }
}
