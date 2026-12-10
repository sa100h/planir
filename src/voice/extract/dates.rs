//! Детерминированный разбор сроков из русской фразы (P4-T4, шаг 3).
//!
//! Правила (фиксированы спецификацией):
//! - даты: `ДД.ММ.ГГГГ [ЧЧ:ММ]`, `ГГГГ-ММ-ДД`, «завтра», «послезавтра»,
//!   «через N дней/недель» (цифры и русские слова), «в <день недели>»
//!   (ближайший день недели, включая сегодняшний);
//! - время: «в ЧЧ:ММ» / «к ЧЧ:ММ» (явное — приоритет), «в 13», «в 13 часов»,
//!   «к 13», «в час дня», «в два часа дня», «в полдень», «в полночь»,
//!   «в 9 утра», «в 9 вечера», «в 21 час», «утром» = 09:00, «днём» = 13:00,
//!   «вечером» = 18:00 (местное); слова «утра/дня/вечера/ночи» корректируют
//!   12-часовые значения («вечера/ночи» + часы < 12 → +12);
//!   ни даты, ни времени — `None` (срок не определён);
//! - дата без времени → полночь местного дня, `due_has_time = false`;
//!   «в ЧЧ:ММ» / названое время без даты → сегодня; если момент уже прошёл — завтра
//!   (голосовые сообщения о будущем);
//! - местное время считается через `FixedOffset::east_opt(tz_offset_minutes * 60)`;
//!   `tz_offset_minutes` — сдвиг из настроек пользователя (P4-T4b), дефолт —
//!   [`DEFAULT_TZ_OFFSET_MINUTES`]; наружу всегда `DateTime<Utc>`;
//! - внутри парсера **нет** `Utc::now()`: «сейчас» — поле `now` (инъекция);
//! - «на следующей неделе» в v1 не поддерживается → `None` (решение карты,
//!   зафиксировано в отчёте `docs/tasks/P4-T4.md`).

use chrono::{
    Datelike, Duration, FixedOffset, NaiveDate, NaiveDateTime, TimeZone as _, Utc,
};

/// Сдвиг таймзоны по умолчанию — 180 минут (+03:00, MSK).
///
/// P4-T4b: значение берётся из настроек пользователя (`users.tz_offset_minutes`),
/// но у того, кому настройка не задана (или её не удалось прочитать), срок
/// считается по этому сдвигу — как в v1 P4-T4. Живёт рядом с парсером, который
/// единственный его использует.
pub const DEFAULT_TZ_OFFSET_MINUTES: i32 = 180;

/// Разобранный срок: момент в UTC и есть ли в нём явное время.
///
/// `has_time = false` — дата без времени (полночь местного дня): `due_has_time`
/// в БД пишется как `false`, чтобы UI мог скрыть время (0.3.0-1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DueParsed {
    pub moment: chrono::DateTime<Utc>,
    pub has_time: bool,
}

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

    /// Разобрать срок фразы → `(moment, has_time)`. `None` — дата не найдена
    /// (ни явной, ни относительной формы; «на следующей неделе» в v1
    /// не поддерживается — тоже `None`).
    ///
    /// `has_time` — есть ли в фразе явное время: названные часы/минуты или слова
    /// времени («утром/днём/вечером/полдень/полночь/9 утра» …) → `true`; дата без
    /// времени → `false` и момент = полночь местного дня.
    pub fn parse_due_full(&self, phrase: &str) -> Option<DueParsed> {
        let offset = self.offset();
        let local_now = self.now.with_timezone(&offset);
        let today = local_now.date_naive();
        // Токены — из нижнего регистра: «В пятницу» и «в пятницу» разбираются
        // одинаково (срок считается по самой фразе целиком, не по заголовку).
        let lowered = phrase.to_lowercase();
        let tokens = lowered.tokens();

        let local_date =
            explicit_local_date(&tokens).or_else(|| relative_local_date(&tokens, today));

        let explicit_time = time_phrase(&tokens);

        let local_date = match local_date {
            Some(date) => date,
            None => {
                // Никакой явной/относительной даты: время «произвольной формы»
                // дают сегодня — если момент прошёл, то завтра; совсем без
                // времени → `None`.
                let (hour, minute) = explicit_time?;
                let naive =
                    NaiveDateTime::new(today, chrono::NaiveTime::from_hms_opt(hour, minute, 0)?);
                let mut moment = offset.from_local_datetime(&naive).single()?;
                if moment <= self.now {
                    moment += Duration::days(1);
                }
                return Some(DueParsed {
                    moment: moment.with_timezone(&Utc),
                    has_time: true,
                });
            }
        };

        let (hour, minute, has_time) = match explicit_time {
            Some((h, m)) => (h, m, true),
            None => (0, 0, false),
        };

        let naive = NaiveDateTime::new(
            local_date,
            chrono::NaiveTime::from_hms_opt(hour, minute, 0)?,
        );
        let moment = offset.from_local_datetime(&naive).single()?;

        // Момент уже прошёл (явная дата «сегодня» до текущего момента) —
        // переносим на то же время (или полночь) следующего дня: будущее
        // подразумевается.
        let mut due = moment;
        if due <= self.now {
            due += Duration::days(1);
        }
        Some(DueParsed {
            moment: due.with_timezone(&Utc),
            has_time,
        })
    }

    /// Разобрать срок фразы → момент, UTC. `None` — дата не найдена.
    /// `has_time` отбрасывается: время-флаг смотрите в [`parse_due_full`].
    pub fn parse_due(&self, phrase: &str) -> Option<chrono::DateTime<Utc>> {
        self.parse_due_full(phrase).map(|parsed| parsed.moment)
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

/// Время в фразе: явное «ЧЧ:ММ» приоритетнее всего, затем слова-метки
/// («в полдень», «в полночь»), потом слова периода («утром/днём/вечером»),
/// затем «в/к» + число + опциональное «час(а/ов)» + опциональный суффикс
/// «утра/дня/вечера/ночи» («в 13», «в 13 часов», «к 13:30», «в час дня»,
/// «в два часа дня», «в 9 утра», «в 9 вечера», «в 21 час»).
///
/// Суффиксы «утра/дня/вечера/ночи» корректируют 12-часовое значение:
/// «утра» — как есть, «дня/вечера/ночи» — при часах < 12 часы +12.
/// Возвращает `None`, если в фразе нет ни одного названного времени.
fn time_phrase(tokens: &[&str]) -> Option<(u32, u32)> {
    if let Some(hm) = tokens.iter().find_map(|token| clock_word(token)) {
        return Some(hm);
    }

    // Слова-метки периодов дня.
    if tokens.iter().any(|token| {
        token
            .trim_matches(|c: char| !c.is_alphanumeric())
            .starts_with("полден")
    }) {
        return Some((12, 0));
    }
    if tokens.iter().any(|token| {
        token
            .trim_matches(|c: char| !c.is_alphanumeric())
            .starts_with("полноч")
    }) {
        return Some((0, 0));
    }

    tokens
        .iter()
        .find_map(|token| {
            let cleaned = token.trim_matches(|c: char| !c.is_alphanumeric());
            match cleaned {
                "утром" => Some((9, 0)),
                "днём" | "днем" => Some((13, 0)),
                "вечером" => Some((18, 0)),
                _ => None,
            }
        })
        .or_else(|| time_phrase_with_hours(tokens))
}

/// Время в форме «в/к» + число + [«час»] + [суффикс]:
/// «в 13», «в 13 часов», «к 13», «в час дня», «в два часа дня»,
/// «в 9 утра», «в 9 вечера», «в 21 час».
fn time_phrase_with_hours(tokens: &[&str]) -> Option<(u32, u32)> {
    for (i, token) in tokens.iter().enumerate() {
        let cleaned = token.trim_matches(|c: char| !c.is_alphanumeric());
        if cleaned != "в" && cleaned != "к" {
            continue;
        }
        let next_idx = i + 1;
        let next = tokens.get(next_idx).copied().unwrap_or("");
        let next_cleaned = next.trim_matches(|c: char| !c.is_alphanumeric());
        // «в час …» / «в часа …» / «в часов …» — час = 1 («в час дня»).
        let hour_is_word_hour = next_cleaned.starts_with("час");
        let number = if hour_is_word_hour {
            1u32
        } else {
            match word_number(next_cleaned).or_else(|| parse_u16(next_cleaned).map(u32::from)) {
                Some(n) if (1..=23).contains(&n) => n,
                _ => continue,
            }
        };
        // Правильные токены после числа: «час»/«часа»/«часов» (необязательно),
        // после которого — суффикс «утра/дня/вечера/ночи». Или «в 9 утра» —
        // суффикс сразу после числа без слова «час».
        let after_number = tokens.get(next_idx + 1).copied().unwrap_or("");
        let after_cleaned = after_number.trim_matches(|c: char| !c.is_alphanumeric());
        let has_hour_word = after_cleaned.starts_with("час");
        let (suffix, valid) = if has_hour_word {
            // Слова «час(а/ов)» — необязательный контейнер числа-часа:
            // за ним может стоять суффикс «утра/дня/вечера/ночи» — а если
            // впереди следующее слово не суффикс («позвонить в суд»), он
            // просто не используется, а время всё равно валидно.
            let suffix = tokens
                .get(next_idx + 2)
                .copied()
                .unwrap_or("")
                .trim_matches(|c: char| !c.is_alphanumeric())
                .to_owned();
            let suffix = if suffix.is_empty()
                || suffix.starts_with("утра")
                || suffix.starts_with("утро")
                || suffix.starts_with("дня")
                || suffix.starts_with("день")
                || suffix.starts_with("вечера")
                || suffix.starts_with("вечер")
                || suffix.starts_with("ночи")
                || suffix.starts_with("ночь")
            {
                suffix
            } else {
                String::new()
            };
            (suffix, true)
        } else if after_cleaned.starts_with("утра")
            || after_cleaned.starts_with("утро")
            || after_cleaned.starts_with("дня")
            || after_cleaned.starts_with("день")
            || after_cleaned.starts_with("вечера")
            || after_cleaned.starts_with("вечер")
            || after_cleaned.starts_with("ночи")
            || after_cleaned.starts_with("ночь")
        {
            (after_cleaned.to_owned(), true)
        } else {
            // После числа ничего — «в 13», «к 13» — сами по себе время.
            (String::new(), true)
        };
        if !valid {
            continue;
        }
        let hour = apply_tod_suffix(&suffix, number);
        if hour > 23 {
            continue;
        }
        return Some((hour, 0));
    }
    None
}

/// Коррекция 12-часового значения суффиксом «утра/дня/вечера/ночи».
/// «утра» — значение как есть; «дня/вечера/ночи» — при часах < 12 часы +12.
fn apply_tod_suffix(suffix: &str, hour: u32) -> u32 {
    let suffix = suffix.trim();
    match suffix {
        "утра" | "утро" => hour,
        "дня" | "день" => {
            if hour < 12 {
                hour + 12
            } else {
                hour
            }
        }
        "вечера" | "вечер" => {
            if hour < 12 {
                hour + 12
            } else {
                hour
            }
        }
        "ночи" | "ночь" => {
            if hour < 12 {
                hour + 12
            } else {
                hour
            }
        }
        _ => hour,
    }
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
    use chrono::Timelike;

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
    fn iso_date_without_time_is_local_midnight() {
        let p = parser("2026-10-11T09:00:00Z", 180);
        let parsed = p
            .parse_due_full("Купить билеты 2026-10-25")
            .expect("дата разобрана");
        assert_eq!(parsed.moment, z("2026-10-24T21:00Z"));
        assert!(!parsed.has_time, "дата без времени → due_has_time = false");
    }

    // — относительные —
    #[test]
    fn tomorrow_and_day_after() {
        let p = parser("2026-10-11T09:00:00Z", 180);
        let tomorrow = p
            .parse_due_full("Позвонить завтра")
            .expect("дата разобрана");
        assert_eq!(tomorrow.moment, z("2026-10-11T21:00Z"));
        assert!(!tomorrow.has_time, "дата без времени → has_time = false");
        let after = p
            .parse_due_full("Позвонить послезавтра")
            .expect("дата разобрана");
        assert_eq!(after.moment, z("2026-10-12T21:00Z"));
        assert!(!after.has_time);
    }

    #[test]
    fn in_n_days_and_weeks_words_and_digits() {
        let p = parser("2026-10-11T09:00:00Z", 180);
        let two_days = p
            .parse_due_full("Созвон через 2 дня")
            .expect("дата разобрана");
        assert_eq!(two_days.moment, z("2026-10-12T21:00Z"));
        assert!(!two_days.has_time);
        let two_days_word = p
            .parse_due_full("Созвон через два дня")
            .expect("дата разобрана");
        assert_eq!(two_days_word.moment, z("2026-10-12T21:00Z"));
        let one_week = p
            .parse_due_full("Сдать проект через неделю")
            .expect("дата разобрана");
        assert_eq!(one_week.moment, z("2026-10-17T21:00Z"));
        let two_weeks = p
            .parse_due_full("Сдать проект через 2 недели")
            .expect("дата разобрана");
        assert_eq!(two_weeks.moment, z("2026-10-24T21:00Z"));
    }

    #[test]
    fn nearest_future_weekday() {
        // now = 2026-10-11 (вс); «пятница» → 16.10, «понедельник» → 12.10.
        let p = parser("2026-10-11T09:00:00Z", 180);
        let friday = p
            .parse_due_full("Встреча в пятницу")
            .expect("дата разобрана");
        assert_eq!(friday.moment, z("2026-10-15T21:00Z"));
        assert!(!friday.has_time, "дата без времени → has_time = false");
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

    // — 0.3.0-1: таблица фраз из ТЗ —
    #[test]
    fn time_phrase_table_from_tz() {
        use chrono::Timelike;
        let p = parser("2026-10-11T09:00:00Z", 180);
        let cases: [(&str, u32, u32); 12] = [
            ("в 13", 13, 0),
            ("в 13 часов", 13, 0),
            ("в 13:30", 13, 30),
            ("к 13", 13, 0),
            ("к 13:30", 13, 30),
            ("в час дня", 13, 0),
            ("в два часа дня", 14, 0),
            ("в полдень", 12, 0),
            ("в полночь", 0, 0),
            ("в 9 утра", 9, 0),
            ("в 9 вечера", 21, 0),
            ("в 21 час", 21, 0),
        ];
        for (phrase, expected_hour, expected_minute) in cases {
            let parsed = p
                .parse_due_full(&format!("Позвонить {phrase}"))
                .unwrap_or_else(|| panic!("фраза {phrase:?} не разобрана"));
            let local = parsed.moment.with_timezone(&p.offset());
            assert_eq!(
                (local.hour(), local.minute()),
                (expected_hour, expected_minute),
                "фраза {phrase:?}"
            );
            assert!(parsed.has_time, "фраза {phrase:?} — явное время");
        }
    }

    #[test]
    fn no_time_phrase_means_local_midnight_without_time() {
        let p = parser("2026-10-11T09:00:00Z", 180);
        let parsed = p
            .parse_due_full("завтра позвонить в суд")
            .expect("дата разобрана");
        assert!(!parsed.has_time, "дата без времени → due_has_time = false");
        let local = parsed.moment.with_timezone(&p.offset());
        assert_eq!((local.hour(), local.minute()), (0, 0), "00:00 местного");
        // МСК: 00:00 местного = 21:00Z предыдущего дня.
        assert_eq!(parsed.moment, z("2026-10-11T21:00Z"));
    }

    #[test]
    fn msk_time_phrase_is_shifted_exactly_once() {
        // Таймзона применяется ровно один раз: «в 13:00» МСК = 10:00 UTC.
        // (apply.rs не сдвигает повторно — срок читается как есть.)
        let p = parser("2026-10-11T09:00:00Z", 180);
        let parsed = p.parse_due_full("Встреча в 13:00").expect("дата разобрана");
        assert_eq!(parsed.moment, z("2026-10-11T10:00Z"));
        assert!(parsed.has_time);
    }

    #[test]
    fn defect_phrase_has_time_true_and_10_utc_in_msk() {
        // Приёмка 0.3.0-1: «завтра в 13 часов позвонить в суд»
        // → 13:00 МСК = 10:00 UTC, due_has_time = true.
        let p = parser("2026-10-11T09:00:00Z", 180);
        let parsed = p
            .parse_due_full("Завтра в 13 часов позвонить в суд")
            .expect("дата разобрана");
        assert_eq!(parsed.moment, z("2026-10-12T10:00Z"));
        assert!(parsed.has_time, "явное время → due_has_time = true");
    }

    #[test]
    fn date_without_time_has_time_false_in_local_midnight() {
        // Приёмка 0.3.0-1: фраза без времени → local midnight + due_has_time = false.
        let p = parser("2026-10-11T09:00:00Z", 180);
        let parsed = p
            .parse_due_full("Завтра позвонить в суд")
            .expect("дата разобрана");
        assert!(!parsed.has_time);
        assert_eq!(parsed.moment, z("2026-10-11T21:00Z"), "00:00 МСК = 21:00Z");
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
        // UTC: «завтра» без времени = полночь местного = 12.10 00:00Z.
        let p = parser("2026-10-11T09:00:00Z", 0);
        let utc_tomorrow = p
            .parse_due_full("Позвонить завтра")
            .expect("дата разобрана");
        assert_eq!(utc_tomorrow.moment, z("2026-10-12T00:00Z"));
        // Аляска (−600): «сейчас» там 2026-10-10 23:00, значит «завтра» —
        // 2026-10-11 00:00 местного = 10:00Z того же дня.
        let p = parser("2026-10-11T09:00:00Z", -600);
        let alaska = p
            .parse_due_full("Позвонить завтра")
            .expect("дата разобрана");
        assert_eq!(alaska.moment, z("2026-10-11T10:00Z"));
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
        let a = msk.parse_due_full("завтра в 9").expect("дата разобрана");
        let b = plus10.parse_due_full("завтра в 9").expect("дата разобрана");
        assert_ne!(
            a.moment, b.moment,
            "сдвиг таймзоны обязан менять UTC-момент"
        );
        assert!(a.has_time && b.has_time, "«в 9» — явное время");
        // +180 (MSK): «завтра» = 12.10, 09:00 местного (слово «в 9» → 09:00) = 06:00Z.
        assert_eq!(a.moment, z("2026-10-12T06:00Z"));
        // +600 (UTC+10): «завтра» = 12.10, 09:00 местного = 23:00Z 11.10.
        assert_eq!(b.moment, z("2026-10-11T23:00Z"));
    }
}
