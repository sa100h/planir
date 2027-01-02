//! Домен задач (P2-T1): модель, валидация полей, машина статусов.
//!
//! Источник требований: `docs/telegram-planner-tz.md` §5 (DDL `tasks`) и §6
//! (структура полей задачи). Здесь нет ни HTTP, ни SQL — только правила
//! предметной области и чистые функции, чтобы их можно было проверять
//! unit-тестами без стенда; доступ к данным — в [`crate::tasks::repo`].
//!
//! Решения, зафиксированные здесь (подробности — `docs/tasks/P2-T1.md`):
//!
//! 1. **Границы полей** повторяют CHECK-и схемы, но считаются по символам, а не
//!    по байтам (`char_length` в Postgres): `title` 3..=512, `description`
//!    ≤10000, `priority` 0..=3, тегов ≤20 по 1..=50 символов, `due_at` в окне
//!    «не раньше суток назад, не позже 10 лет вперёд».
//! 2. **Машина статусов** — движение только вперёд по цепочке
//!    `backlog → todo → doing → done` (с пропуском шагов допустимо), отмена
//!    `→ canceled` из незавершённых состояний, две обратные кнопки-исправления
//!    (`canceled → backlog`, `done → todo`) и `same → same` как no-op.
//! 3. **`remind_at` по умолчанию** — `due_at − offset_min` профиля пользователя;
//!    без `due_at` напоминания нет (`None`).

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use validator::{Validate, ValidationError};

/// Минимальная длина заголовка (символы) — как `CHECK (char_length(title) >= 3)`.
pub const TITLE_MIN_LEN: usize = 3;

/// Максимальная длина заголовка (символы).
pub const TITLE_MAX_LEN: usize = 512;

/// Максимальная длина описания (символы), проверяется приложением (ТЗ §6).
pub const DESCRIPTION_MAX_LEN: usize = 10_000;

/// Максимум тегов на задачу.
pub const TAGS_MAX_COUNT: usize = 20;

/// Максимальная длина одного тега.
pub const TAG_MAX_LEN: usize = 50;

/// Минимальный приоритет (`0` — наивысший).
pub const PRIORITY_MIN: i32 = 0;

/// Максимальный приоритет (`3` — наинизший).
pub const PRIORITY_MAX: i32 = 3;

/// Приоритет по умолчанию (ТЗ §6: `default 1`).
pub const DEFAULT_PRIORITY: i32 = 1;

/// Смещение напоминания по умолчанию, минуты (ТЗ §6: `due_at-60min`).
pub const DEFAULT_REMIND_OFFSET_MIN: i32 = 60;

/// Максимальная длина `recurrence_rule`, символов — как CHECK в миграции 0.8.0-2.
pub const RECURRENCE_RULE_MAX_LEN: usize = 64;

/// Максимум подзадач на задачу (§3.3 v0.8.0).
pub const SUBTASKS_MAX_COUNT: i64 = 30;

/// Максимальная длина заголовка подзадачи (после trim), символов (§3.3).
pub const SUBTASK_TITLE_MAX_LEN: usize = 256;

/// Насколько в прошлое может уходить срок (`now − 1 сутки`).
pub const DUE_AT_PAST_WINDOW: Duration = Duration::days(1);

/// Насколько в будущее может уходить срок (10 лет = 3650 дней, ТЗ §6).
pub const DUE_AT_FUTURE_WINDOW: Duration = Duration::days(3_650);

/// Статус задачи — домен значений из CHECK-а схемы.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskStatus {
    /// В беклоге, срок не назначен или ещё не пришёл.
    Backlog,
    /// Запланирована.
    Todo,
    /// В работе.
    Doing,
    /// Завершена.
    Done,
    /// Отменена.
    Canceled,
}

impl TaskStatus {
    /// Все значения перечисления (для перебора в испытаниях и клавиатурах бота).
    pub const ALL: [Self; 5] = [
        Self::Backlog,
        Self::Todo,
        Self::Doing,
        Self::Done,
        Self::Canceled,
    ];

    /// Строка для БД и JSON (значения CHECK-а в схеме).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Backlog => "backlog",
            Self::Todo => "todo",
            Self::Doing => "doing",
            Self::Done => "done",
            Self::Canceled => "canceled",
        }
    }

    /// Следующий статус по цепочке `backlog → todo → doing → done`.
    ///
    /// Кнопка бота «что дальше» (P3-T2): у `done` и `canceled` шага вперёд нет —
    /// предлагать нечего, пользователь меняет статус из Mini App.
    pub fn next(self) -> Option<Self> {
        match self {
            Self::Backlog => Some(Self::Todo),
            Self::Todo => Some(Self::Doing),
            Self::Doing => Some(Self::Done),
            Self::Done | Self::Canceled => None,
        }
    }

    /// Позиция в цепочке `backlog → todo → doing → done`; у `canceled` её нет.
    fn rank(self) -> Option<u8> {
        match self {
            Self::Backlog => Some(0),
            Self::Todo => Some(1),
            Self::Doing => Some(2),
            Self::Done => Some(3),
            Self::Canceled => None,
        }
    }

    /// Разрешён ли переход `self → next`.
    ///
    /// Правила:
    /// - тот же статус — no-op (повторный тап по текущей кнопке не ошибка);
    /// - вперёд по цепочке, в том числе с пропуском шага (`backlog → done`);
    /// - отмена `→ canceled` из `backlog|todo|doing` (`done → canceled` — нет:
    ///   завершённую задачу отменяют не «отменой», а переоткрытием);
    /// - две обратные кнопки-исправления: `canceled → backlog`, `done → todo`
    ///   (в Mini App есть кнопки статусов, ошибочный тап должен отменяться);
    /// - всё остальное (например `doing → backlog`, `canceled → todo`) — отказ.
    pub fn can_move_to(self, next: Self) -> bool {
        if self == next {
            return true;
        }
        match (self, next) {
            (Self::Backlog | Self::Todo | Self::Doing, Self::Canceled) => true,
            (Self::Canceled, Self::Backlog) => true,
            (Self::Done, Self::Todo) => true,
            _ => match (self.rank(), next.rank()) {
                (Some(from), Some(to)) => to > from,
                _ => false,
            },
        }
    }
}

impl fmt::Display for TaskStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TaskStatus {
    type Err = DomainError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "backlog" => Ok(Self::Backlog),
            "todo" => Ok(Self::Todo),
            "doing" => Ok(Self::Doing),
            "done" => Ok(Self::Done),
            "canceled" => Ok(Self::Canceled),
            other => Err(DomainError::UnknownStatus(other.to_owned())),
        }
    }
}
/// Правило повтора задачи (§3.2 v0.8.0).
///
/// Строки правила — allowlist; [`RecurrenceRule::parse`] разбирает текст в
/// enum, всё остальное (опечатки, выдуманные юниты, `weekly` с дублями дней) —
/// ошибка. Сериализация правила наружу — текст (`as_str`), в БД — тоже текст.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecurrenceRule {
    /// Каждый день.
    Daily,
    /// По будням (Пн–Пт).
    Weekdays,
    /// Еженедельно, дни по умолчанию (Пн).
    Weekly,
    /// Еженедельно в указанные дни ISO (`weekly:MO,WE,FR`), ≥1 день без дублей.
    WeeklyDays(Vec<Weekday>),
    /// Числовой день месяца (`monthly:1..=31`); короткий месяц прижимается.
    MonthlyDay(u32),
    /// Последний день месяца (`monthly:last`).
    MonthlyLast,
    /// Ежегодно в ту же дату (29.02 прижимается к 28.02 в невисокосных).
    Yearly,
    /// Каждые N дней (`every:<1..=365>:days`).
    EveryNDays(u32),
    /// Каждые N недель (`every:<1..=365>:weeks`).
    EveryNWeeks(u32),
}

/// День недели ISO 8601 для правила `weekly:MO,WE,FR`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weekday {
    /// Понедельник.
    Mon,
    /// Вторник.
    Tue,
    /// Среда.
    Wed,
    /// Четверг.
    Thu,
    /// Пятница.
    Fri,
    /// Суббота.
    Sat,
    /// Воскресенье.
    Sun,
}

impl Weekday {
    /// Текст дня для разбора/сериализации (`"MO"` и т.п.).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mon => "MO",
            Self::Tue => "TU",
            Self::Wed => "WE",
            Self::Thu => "TH",
            Self::Fri => "FR",
            Self::Sat => "SA",
            Self::Sun => "SU",
        }
    }

    /// Номер дня ISO (Пн = 1 … Вс = 7).
    fn iso_num(self) -> u32 {
        match self {
            Self::Mon => 1,
            Self::Tue => 2,
            Self::Wed => 3,
            Self::Thu => 4,
            Self::Fri => 5,
            Self::Sat => 6,
            Self::Sun => 7,
        }
    }
}

impl RecurrenceRule {
    /// Разобрать текст правила (§3.2 allowlist). Ошибка — описание для 422.
    ///
    /// Правила: `daily`, `weekdays`, `weekly`, `weekly:<дн>[,…]`,
    /// `monthly:<1..=31>`, `monthly:last`, `yearly`, `every:<N>:days`,
    /// `every:<N>:weeks` (`N` 1..=365). Пробелы вокруг токенов не допускаются;
    /// дубли дней в `weekly:` — ошибка.
    pub fn parse(text: &str) -> Result<Self, String> {
        let invalid = || format!("недопустимое правило повтора {text:?}");
        match text {
            "daily" => return Ok(Self::Daily),
            "weekdays" => return Ok(Self::Weekdays),
            "weekly" => return Ok(Self::Weekly),
            "monthly:last" => return Ok(Self::MonthlyLast),
            "yearly" => return Ok(Self::Yearly),
            _ => {}
        }
        if let Some(rest) = text.strip_prefix("weekly:") {
            let mut days = Vec::new();
            if rest.is_empty() {
                return Err(invalid());
            }
            for token in rest.split(',') {
                let day = match token {
                    "MO" => Weekday::Mon,
                    "TU" => Weekday::Tue,
                    "WE" => Weekday::Wed,
                    "TH" => Weekday::Thu,
                    "FR" => Weekday::Fri,
                    "SA" => Weekday::Sat,
                    "SU" => Weekday::Sun,
                    _ => return Err(invalid()),
                };
                if days.contains(&day) {
                    return Err(format!("дубли дней в правиле {text:?}"));
                }
                days.push(day);
            }
            return Ok(Self::WeeklyDays(days));
        }
        if let Some(rest) = text.strip_prefix("monthly:") {
            if rest == "last" {
                return Ok(Self::MonthlyLast);
            }
            let day = rest.parse::<u32>().map_err(|_| invalid()).and_then(|day| {
                if (1..=31).contains(&day) {
                    Ok(day)
                } else {
                    Err(invalid())
                }
            })?;
            return Ok(Self::MonthlyDay(day));
        }
        if let Some(rest) = text.strip_prefix("every:") {
            let (n_str, unit) = rest.rsplit_once(':').ok_or_else(invalid)?;
            let n: u32 = n_str.parse().map_err(|_| invalid()).and_then(|n| {
                if (1..=365).contains(&n) {
                    Ok(n)
                } else {
                    Err(invalid())
                }
            })?;
            return match unit {
                "days" => Ok(Self::EveryNDays(n)),
                "weeks" => Ok(Self::EveryNWeeks(n)),
                _ => Err(invalid()),
            };
        }
        Err(invalid())
    }

    /// Текст правила для БД и JSON (валидные значения [`Self::parse`]).
    pub fn as_str(&self) -> String {
        match self {
            Self::Daily => "daily".to_owned(),
            Self::Weekdays => "weekdays".to_owned(),
            Self::Weekly => "weekly".to_owned(),
            Self::WeeklyDays(days) => {
                let names = days
                    .iter()
                    .map(|day| day.as_str())
                    .collect::<Vec<_>>()
                    .join(",");
                format!("weekly:{names}")
            }
            Self::MonthlyDay(day) => format!("monthly:{day}"),
            Self::MonthlyLast => "monthly:last".to_owned(),
            Self::Yearly => "yearly".to_owned(),
            Self::EveryNDays(n) => format!("every:{n}:days"),
            Self::EveryNWeeks(n) => format!("every:{n}:weeks"),
        }
    }
}

/// Режим порождения следующего повтора (§3.2 v0.8.0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecurrenceMode {
    /// От исходного срока: следующий экземпляр берётся от `due_at`, сдвинутый
    /// до первого шага строго в будущем (просрочка не плодит пачку копий).
    #[default]
    OnDue,
    /// От момента закрытия: следующий экземпляр берётся от `now`, с сохранением
    /// локального времени суток.
    OnComplete,
}

impl RecurrenceMode {
    /// Строка для БД и JSON.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OnDue => "on_due",
            Self::OnComplete => "on_complete",
        }
    }
}

impl fmt::Display for RecurrenceMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for RecurrenceMode {
    type Err = DomainError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "on_due" => Ok(Self::OnDue),
            "on_complete" => Ok(Self::OnComplete),
            other => Err(DomainError::UnknownStatus(format!(
                "неизвестный режим повтора: {other}"
            ))),
        }
    }
}

/// Число дней в месяце (високосность по правилам Gregorian).
fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
            if leap { 29 } else { 28 }
        }
        _ => 0,
    }
}

/// День месяца с прижиманием к последнему дню (`monthly:31` в апреле → 30).
fn clamp_day_of_month(year: i32, month: u32, day: u32) -> u32 {
    let last = days_in_month(year, month);
    day.min(last)
}

/// Следующий срок повторяющейся задачи (§3.2): первая точка строго в будущем
/// относительно `now`, в локальном времени (смещение `tz_offset_minutes`).
///
/// Параметры:
/// - `rule` — правило повтора;
/// - `base` — исходный `due_at` (для `on_due`) или `None`;
/// - `mode` — [`RecurrenceMode::OnDue`] (шаг от `base`) или
///   [`RecurrenceMode::OnComplete`] (шаг от `now`);
/// - `now` — текущее время;
/// - `tz_offset_minutes` — смещение времени пользователя;
/// - `due_has_time` — был ли в `base` явный час (`false` — время суток
///   сохраняется как «полночь», шаг по дням без часов).
///
/// Поведение (ТЗ §3.2):
/// - `on_due`: от `base` (нет — от `now`), сдвинуть до первого шага строго
///   в будущем после `now` — просрочка на несколько дней не даёт пачку копий;
/// - `on_complete`: шаг от `now` с сохранением локального времени суток;
/// - `monthly:31`/`last` прижимаются к последнему дню короткого месяца;
/// - `yearly` для 29.02 прижимается к 28.02 в невисокосных годах.
pub fn next_occurrence(
    rule: &RecurrenceRule,
    base: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
    tz_offset_minutes: i32,
    due_has_time: bool,
) -> DateTime<Utc> {
    let fixed = chrono::FixedOffset::east_opt(tz_offset_minutes)
        .expect("смещение профиля ограничено диапазоном ±26 ч");
    // Работаем в «локальных» наивных датах: UTC → локальные компоненты.
    use chrono::Timelike;
    let now_local = now.with_timezone(&fixed).naive_local();
    // База первого шага: исходный срок (on_due) либо текущий момент.
    let base_local = match base {
        Some(moment) => moment.with_timezone(&fixed).naive_local(),
        None => now_local,
    };
    let (time, date) = if due_has_time {
        (
            chrono::NaiveTime::from_hms_opt(base_local.hour(), base_local.minute(), 0)
                .unwrap_or_default(),
            base_local.date(),
        )
    } else {
        (
            chrono::NaiveTime::from_hms_opt(0, 0, 0).expect("полночь валидна"),
            base_local.date(),
        )
    };
    let mut candidate = advance_once(rule, date, time, &fixed);
    // Шагаем, пока не окажется строго в будущем; guard против бесконечного
    // цикла (месячные/годовые правила при удачно выбранных датах всё равно
    // сходятся, но страховка дешевле отладки).
    let mut guard = 0u32;
    while candidate <= now_local && guard < 800 {
        candidate = advance_once(rule, candidate.date(), candidate.time(), &fixed);
        guard += 1;
    }
    // Обратный переход в UTC: локальный наивный момент + смещение.
    use chrono::TimeZone;
    fixed
        .from_local_datetime(&candidate)
        .single()
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or(now)
}

/// Один шаг правила вперёд от локальной даты `date` с временем `time`.
///
/// Месячные правила считаются от первого числа следующего месяца (день
/// прижимается к его последнему), годовые — от той же даты следующего года.
fn advance_once(
    rule: &RecurrenceRule,
    date: chrono::NaiveDate,
    time: chrono::NaiveTime,
    _fixed: &chrono::FixedOffset,
) -> chrono::NaiveDateTime {
    use chrono::Datelike;
    match rule {
        RecurrenceRule::Daily => date
            .succ_opt()
            .map(|d| d.and_time(time))
            .unwrap_or_else(|| date.and_time(time)),
        RecurrenceRule::Weekly => date
            .checked_add_days(chrono::Days::new(7))
            .map(|d| d.and_time(time))
            .unwrap_or_else(|| date.and_time(time)),
        RecurrenceRule::WeeklyDays(days) => {
            // Ближайший указанный день недели строго после `date`.
            let current = date.weekday().num_days_from_monday() as u32; // 0..=6 (Пн..Вс)
            let mut delta = 7usize;
            for step in 1..=7usize {
                let candidate = (current as usize + step) % 7;
                // candidate: 0=Пн … 6=Вс; iso_num: Пн=1 … Вс=7
                let iso = if candidate == 0 { 7 } else { candidate as u32 };
                if days.iter().any(|d| d.iso_num() == iso) {
                    delta = step;
                    break;
                }
            }
            date.checked_add_days(chrono::Days::new(delta as u64))
                .map(|d| d.and_time(time))
                .unwrap_or_else(|| date.and_time(time))
        }
        RecurrenceRule::Weekdays => {
            // Следующий будний день: с Пт — Пн (через выходные).
            let current = date.weekday().num_days_from_monday(); // 0=Пн … 6=Вс
            let delta = if current < 4 { 1 } else { 8 - current };
            date.checked_add_days(chrono::Days::new(delta as u64))
                .map(|d| d.and_time(time))
                .unwrap_or_else(|| date.and_time(time))
        }
        RecurrenceRule::MonthlyDay(target) => {
            let (y, m) = next_month(date.year(), date.month());
            let day = clamp_day_of_month(y, m, *target);
            let d = chrono::NaiveDate::from_ymd_opt(y, m, day).unwrap_or(date);
            d.and_time(time)
        }
        RecurrenceRule::MonthlyLast => {
            let (y, m) = next_month(date.year(), date.month());
            let last_day = days_in_month(y, m);
            let d = chrono::NaiveDate::from_ymd_opt(y, m, last_day).unwrap_or(date);
            d.and_time(time)
        }
        RecurrenceRule::Yearly => {
            let next_year = date.year() + 1;
            let day = clamp_day_of_month(next_year, date.month(), date.day());
            let d = chrono::NaiveDate::from_ymd_opt(next_year, date.month(), day).unwrap_or(date);
            d.and_time(time)
        }
        RecurrenceRule::EveryNDays(n) => date
            .checked_add_days(chrono::Days::new(u64::from(*n)))
            .map(|d| d.and_time(time))
            .unwrap_or_else(|| date.and_time(time)),
        RecurrenceRule::EveryNWeeks(n) => date
            .checked_add_days(chrono::Days::new(u64::from(*n) * 7))
            .map(|d| d.and_time(time))
            .unwrap_or_else(|| date.and_time(time)),
    }
}

/// Первый день следующего месяца (год переносится при декабре).
fn next_month(year: i32, month: u32) -> (i32, u32) {
    if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    }
}

/// Значение задачи по одной категории (ось) приоритетов.
///
/// Привязана к стабильному `category_id`, а не к имени/порядку: переименование
/// категории ничего не меняет. `is_set = false` — «не отмечено» (значение по
/// умолчанию); отсутствие строки в `task_priority_values` читается как `false`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskPriorityValue {
    /// Стабильный идентификатор категории (user_priorities.id).
    pub category_id: Uuid,
    /// Отметка «значение отмечено» (true) или «не отмечено» (false).
    pub is_set: bool,
}

/// Сериализуемый вид множества значений осей задачи для контракта API
/// (`priorities: [{categoryId, isSet}, …]`, по одной строке на категорию).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskPriorities(pub Vec<TaskPriorityValue>);

/// Задача, как она лежит в БД и уходит в JSON Mini App.
///
/// Поля сериализуются в camelCase (`userId`, `dueAt`, `remindAt`, `createdAt`,
/// `updatedAt`); статус — строкой из [`TaskStatus::as_str`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    /// UUID задачи.
    pub id: Uuid,
    /// Владелец задачи.
    pub user_id: Uuid,
    /// Заголовок (3..=512 символов).
    pub title: String,
    /// Описание (≤10000 символов).
    pub description: Option<String>,
    /// Срок.
    pub due_at: Option<DateTime<Utc>>,
    /// Есть ли в `due_at` время (`false` — только дата, полночь).
    pub due_has_time: bool,
    /// Старт («когда начнём»); `None` — не задан.
    pub start_at: Option<DateTime<Utc>>,
    /// Задан ли у старта явный час (`false` — только дата, §3.6 v0.8.0).
    #[serde(default)]
    pub start_has_time: bool,
    /// Правило повтора (§3.2 v0.8.0); `None` — не повторяется.
    #[serde(default)]
    pub recurrence_rule: Option<String>,
    /// Режим порождения повтора (§3.2 v0.8.0).
    #[serde(default = "default_recurrence_mode")]
    pub recurrence_mode: RecurrenceMode,
    /// Идентификатор серии повтора (§3.2): у первого экземпляра серии равен
    /// `NULL`, у порождённых — id первого экземпляра.
    #[serde(default)]
    pub series_id: Option<Uuid>,
    /// Id порождённого следующего экземпляра (§3.2); заполняется при закрытии
    /// задачи с повтором — гарантия идемпотентности порождения.
    #[serde(default)]
    pub recurrence_spawned_id: Option<Uuid>,
    /// Счётчики подзадач (done, total); заполняется маршрутами одним запросом.
    /// В ответе API отдаётся как `subtaskCounts: {done, total}` (см.
    /// `http::routes::tasks::task_json`).
    #[serde(skip)]
    pub subtask_counts: Option<(i64, i64)>,
    /// Когда напомнить (`due_at − offset` по умолчанию).
    pub remind_at: Option<DateTime<Utc>>,
    /// Статус.
    pub status: TaskStatus,
    /// Приоритет 0..=3 (deprecated заглушка, см. §2.4 модели данных).
    pub priority: i32,
    /// Значения по пользовательским осям (по одной строке на категорию).
    #[serde(default)]
    pub priorities: Vec<TaskPriorityValue>,
    /// Теги.
    pub tags: Vec<String>,
    /// Создана.
    pub created_at: DateTime<Utc>,
    /// Изменена (пишет приложение при каждом UPDATE).
    pub updated_at: DateTime<Utc>,
}

/// Дефолт флага времени срока — `true` (явное время по умолчанию).
fn default_due_has_time() -> bool {
    true
}

/// Дефолт режима повтора — `on_due` (§3.2: от исходного срока).
fn default_recurrence_mode() -> RecurrenceMode {
    RecurrenceMode::OnDue
}

/// Данные новой задачи (то, что приходит из HTTP-слоя).
#[derive(Debug, Clone, Validate, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewTask {
    /// Заголовок.
    #[validate(custom(function = validate_title))]
    pub title: String,
    /// Описание.
    #[validate(custom(function = validate_optional_description))]
    pub description: Option<String>,
    /// Срок.
    #[serde(default)]
    pub due_at: Option<DateTime<Utc>>,
    /// Есть ли в `due_at` время (`false` — только дата). Сырцу/флагу доверия нет:
    /// значение валидируется `taskrepo` договорами до БД. Флаг применяется
    /// только когда срок есть.
    #[serde(default = "default_due_has_time")]
    pub due_has_time: bool,
    /// Старт («когда начнём»).
    #[serde(default)]
    pub start_at: Option<DateTime<Utc>>,
    /// Задан ли у старта явный час (§3.6): `true` требует `start_at`.
    #[serde(default)]
    pub start_has_time: bool,
    /// Правило повтора (§3.2); текст проходит [`RecurrenceRule::parse`].
    #[serde(default)]
    pub recurrence_rule: Option<String>,
    /// Режим порождения повтора (§3.2).
    #[serde(default = "default_recurrence_mode")]
    pub recurrence_mode: RecurrenceMode,
    /// Явное напоминание; `None` — посчитать от `due_at` и offset профиля.
    #[serde(default)]
    pub remind_at: Option<DateTime<Utc>>,
    /// Приоритет.
    #[validate(custom(function = validate_priority))]
    pub priority: i32,
    /// Значения по пользовательским осям (по одной строке на категорию).
    /// Пустой вектор — значения не заданы (читаются как `false`).
    #[serde(default)]
    pub priorities: Vec<TaskPriorityValue>,
    /// Теги.
    #[validate(custom(function = validate_tags))]
    pub tags: Vec<String>,
    /// Статус новой задачи.
    pub status: TaskStatus,
}

impl NewTask {
    /// Задача с дефолтами из ТЗ §6: `priority = 1`, `status = backlog`,
    /// без описания/срока/тегов.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            description: None,
            due_at: None,
            due_has_time: true,
            start_at: None,
            start_has_time: false,
            recurrence_rule: None,
            recurrence_mode: RecurrenceMode::OnDue,
            remind_at: None,
            priority: DEFAULT_PRIORITY,
            priorities: Vec::new(),
            tags: Vec::new(),
            status: TaskStatus::Backlog,
        }
    }

    /// Проверить поля и окно срока относительно `now`.
    ///
    /// # Ошибки
    /// [`DomainError::Invalid`] — список полей с причинами (его отдаёт 422 в P2-T2).
    pub fn validate_at(&self, now: DateTime<Utc>) -> Result<(), DomainError> {
        let mut fields = collect_field_errors(self.validate().err());
        if let Some(message) = check_due_at(self.due_at, now) {
            fields.insert("due_at".to_owned(), message);
        }
        if let Some(message) = check_start_at(self.start_at, self.due_at) {
            fields.insert("start_at".to_owned(), message);
        }
        if let Some(message) = check_start_has_time(self.start_has_time, self.start_at) {
            fields.insert("start_at".to_owned(), message);
        }
        if let Some(message) = check_recurrence_rule(self.recurrence_rule.as_deref()) {
            fields.insert("recurrence_rule".to_owned(), message);
        }
        finish(fields)
    }
}

/// Частичное обновление задачи: `None` — поле не трогаем.
///
/// Ограничение (зафиксировано в отчёте): полем нельзя выставить `NULL`
/// (`UPDATE … COALESCE($n, column)`); если P2-T2 понадобится «снять срок» —
/// это отдельный флаг, а не пустое значение.
#[derive(Debug, Clone, Default, Validate, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskPatch {
    /// Новый заголовок.
    #[validate(custom(function = validate_optional_title))]
    pub title: Option<String>,
    /// Новое описание.
    #[validate(custom(function = validate_optional_description))]
    pub description: Option<String>,
    /// Новый срок.
    #[serde(default)]
    pub due_at: Option<DateTime<Utc>>,
    /// Есть ли в сроке время. `None` — не менять; `Some(bool)` — установить флаг.
    #[serde(default)]
    pub due_has_time: Option<bool>,
    /// Новый старт.
    #[serde(default)]
    pub start_at: Option<DateTime<Utc>>,
    /// Задан ли у старта явный час (§3.6). `None` — не менять. Снятие `start_at`
    /// сбрасывает флаг в `false` (проверяется в репозитории по Effect-значениям).
    #[serde(default)]
    pub start_has_time: Option<bool>,
    /// Новое правило повтора (§3.2). `Some(None)` — снять повтор (через
    /// `TaskClear::recurrence_rule`), `Some(Some(text))` — установить.
    #[serde(default)]
    pub recurrence_rule: Option<Option<String>>,
    /// Новый режим повтора (§3.2). `None` — не менять.
    #[serde(default)]
    pub recurrence_mode: Option<RecurrenceMode>,
    /// Новое напоминание.
    #[serde(default)]
    pub remind_at: Option<DateTime<Utc>>,
    /// Новый приоритет.
    #[validate(custom(function = validate_optional_priority))]
    pub priority: Option<i32>,
    /// Новые значения осей (полная замена набора; `None` — не трогать).
    #[serde(default)]
    pub priorities: Option<Vec<TaskPriorityValue>>,
    /// Новые теги (полная замена списка).
    #[validate(custom(function = validate_optional_tags))]
    pub tags: Option<Vec<String>>,
    /// Новый статус — проверяется машиной [`TaskStatus::can_move_to`] в репозитории.
    pub status: Option<TaskStatus>,
}

impl TaskPatch {
    /// Есть ли что обновлять.
    pub fn is_empty(&self) -> bool {
        self.title.is_none()
            && self.description.is_none()
            && self.due_at.is_none()
            && self.due_has_time.is_none()
            && self.start_at.is_none()
            && self.start_has_time.is_none()
            && self.recurrence_rule.is_none()
            && self.recurrence_mode.is_none()
            && self.remind_at.is_none()
            && self.priority.is_none()
            && self.priorities.is_none()
            && self.tags.is_none()
            && self.status.is_none()
    }

    /// Проверить только переданные поля.
    ///
    /// # Ошибки
    /// [`DomainError::Invalid`] — список полей с причинами.
    pub fn validate_at(&self, now: DateTime<Utc>) -> Result<(), DomainError> {
        let mut fields = collect_field_errors(self.validate().err());
        if let Some(message) = check_due_at(self.due_at, now) {
            fields.insert("due_at".to_owned(), message);
        }
        if let Some(message) = check_start_at(self.start_at, self.due_at) {
            fields.insert("start_at".to_owned(), message);
        }
        if let Some(message) =
            check_recurrence_rule(self.recurrence_rule.as_ref().and_then(|r| r.as_deref()))
        {
            fields.insert("recurrence_rule".to_owned(), message);
        }
        finish(fields)
    }
}

/// Что частичное обновление должно обнулить (P2-T2).
///
/// В JSON «поле не передано» и «передано `null`» — разные вещи: первое означает
/// «не трогать», второе — «снять значение». `TaskPatch` хранит только значения
/// (`COALESCE` в SQL не умеет записывать NULL), поэтому решение «обнулить»
/// приезжает отдельным флагом из DTO.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TaskClear {
    /// Снять описание (`description: null`).
    pub description: bool,
    /// Снять срок (`dueAt: null`); напоминание снимается вместе с ним —
    /// без срока напоминания нет (ТЗ §6.1).
    pub due_at: bool,
    /// Снять старт (`startAt: null`); флаг `start_has_time` сбрасывается в `false`.
    pub start_at: bool,
    /// Снять правило повтора (`recurrenceRule: null`, §3.2).
    pub recurrence_rule: bool,
}

impl TaskClear {
    /// Нечего обнулять.
    pub fn is_empty(&self) -> bool {
        !self.description && !self.due_at && !self.start_at && !self.recurrence_rule
    }
}

/// Напоминание по умолчанию: `due_at − offset_min`; без срока — `None`.
pub fn default_remind_at(due_at: Option<DateTime<Utc>>, offset_min: i32) -> Option<DateTime<Utc>> {
    due_at.map(|due| due - Duration::minutes(i64::from(offset_min)))
}

/// Ошибки предметной области задач.
#[derive(Debug, thiserror::Error)]
pub enum DomainError {
    /// Поля не прошли валидацию: имя поля → причина (для 422 с деталями полей).
    #[error("некорректные поля задачи: {}", format_fields(fields))]
    Invalid {
        /// Поля с причинами отказа.
        fields: BTreeMap<String, String>,
    },
    /// Переход статуса запрещён машиной.
    #[error("недопустимый переход статуса: {from} → {to}")]
    BadTransition {
        /// Текущий статус.
        from: TaskStatus,
        /// Запрошенный.
        to: TaskStatus,
    },
    /// В БД лежит статус, которого нет в домене (рассинхрон схемы и кода).
    #[error("неизвестный статус задачи: {0}")]
    UnknownStatus(String),
}

impl DomainError {
    /// Поля с причинами отказа — для тела 422 в HTTP-слое.
    pub fn fields(&self) -> Option<&BTreeMap<String, String>> {
        match self {
            Self::Invalid { fields } => Some(fields),
            _ => None,
        }
    }
}

/// Собрать ошибки валидации `validator` в карту «поле → причина».
///
/// Ключи берём из `field_errors()` как `&str` с временем жизни ошибки, поэтому
/// карта хранит `String`: `DomainError` не несёт заимствований.
fn collect_field_errors(errors: Option<validator::ValidationErrors>) -> BTreeMap<String, String> {
    let mut fields = BTreeMap::new();
    let Some(errors) = errors else {
        return fields;
    };
    for (field, list) in errors.field_errors() {
        if let Some(first) = list.first() {
            let message = first
                .message
                .as_ref()
                .map_or_else(|| first.code.to_string(), std::string::ToString::to_string);
            fields.insert(field.to_string(), message);
        }
    }
    fields
}

/// Превратить карту полей в результат (пустая карта — успех).
fn finish(fields: BTreeMap<String, String>) -> Result<(), DomainError> {
    if fields.is_empty() {
        Ok(())
    } else {
        Err(DomainError::Invalid { fields })
    }
}

/// Ошибка валидации с сообщением.
fn field_error(message: String) -> ValidationError {
    let mut error = ValidationError::new("invalid");
    error.message = Some(message.into());
    error
}

/// Проверка заголовка.
fn check_title(title: &str) -> Option<String> {
    let len = title.chars().count();
    if (TITLE_MIN_LEN..=TITLE_MAX_LEN).contains(&len) {
        return None;
    }
    Some(format!(
        "длина заголовка — {TITLE_MIN_LEN}..={TITLE_MAX_LEN} символов, получено {len}"
    ))
}

/// Проверка описания.
fn check_description(description: &str) -> Option<String> {
    let len = description.chars().count();
    if len <= DESCRIPTION_MAX_LEN {
        return None;
    }
    Some(format!(
        "описание длиннее {DESCRIPTION_MAX_LEN} символов: {len}"
    ))
}

/// Проверка приоритета.
fn check_priority(priority: i32) -> Option<String> {
    if (PRIORITY_MIN..=PRIORITY_MAX).contains(&priority) {
        return None;
    }
    Some(format!(
        "приоритет — {PRIORITY_MIN}..={PRIORITY_MAX}, получено {priority}"
    ))
}

/// Проверка списка тегов.
fn check_tags(tags: &[String]) -> Option<String> {
    if tags.len() > TAGS_MAX_COUNT {
        return Some(format!(
            "тегов не больше {TAGS_MAX_COUNT}, получено {}",
            tags.len()
        ));
    }
    for tag in tags {
        let len = tag.chars().count();
        if len == 0 || len > TAG_MAX_LEN {
            return Some(format!(
                "длина тега — 1..={TAG_MAX_LEN} символов, получено {len} ({tag:?})"
            ));
        }
    }
    None
}

/// Проверка окна срока; `None` — срок допустим (в т.ч. когда его нет).
fn check_due_at(due_at: Option<DateTime<Utc>>, now: DateTime<Utc>) -> Option<String> {
    let due = due_at?;
    if due < now - DUE_AT_PAST_WINDOW {
        return Some(format!("срок раньше now − 1 сутки: {due}"));
    }
    if due > now + DUE_AT_FUTURE_WINDOW {
        return Some(format!("срок позже now + 10 лет: {due}"));
    }
    None
}

/// Проверка порядка `start_at <= due_at`; `None` — допустимо (в т.ч. когда
/// срока или старта нет).
///
/// Используется и проверкой домена, и проверкой эффекта частичного обновления
/// в репозитории (эффективные значения через `current`).
pub fn check_start_at(
    start_at: Option<DateTime<Utc>>,
    due_at: Option<DateTime<Utc>>,
) -> Option<String> {
    let (start, due) = (start_at?, due_at?);
    if start <= due {
        None
    } else {
        Some(format!("старт позже срока: {start} > {due}"))
    }
}

/// Проверка флага «старт с явным часом» (§3.6 v0.8.0): `start_has_time = true`
/// требует `start_at`; без старта флаг недопустим.
pub fn check_start_has_time(
    start_has_time: bool,
    start_at: Option<DateTime<Utc>>,
) -> Option<String> {
    if start_has_time && start_at.is_none() {
        return Some(
            "startHasTime: true требует startAt (время начала задаётся вместе со стартом)"
                .to_owned(),
        );
    }
    None
}

/// Проверка правила повтора (§3.2): текст проходит [`RecurrenceRule::parse`].
pub fn check_recurrence_rule(rule: Option<&str>) -> Option<String> {
    let text = rule?;
    if text.chars().count() > RECURRENCE_RULE_MAX_LEN {
        return Some(format!(
            "recurrence_rule длиннее {RECURRENCE_RULE_MAX_LEN} символов"
        ));
    }
    RecurrenceRule::parse(text).err()
}

fn validate_title(title: &str) -> Result<(), ValidationError> {
    match check_title(title) {
        Some(message) => Err(field_error(message)),
        None => Ok(()),
    }
}

/// `validator` для полей `Option<T>` передаёт ссылку на развёрнутое значение
/// (`&&String`), а для `Option<i32>` — копию (`i32`); сигнатуры подогнаны под
/// это (проверено компиляцией, см. `docs/tasks/P2-T1.md`).
fn validate_optional_title(title: &&String) -> Result<(), ValidationError> {
    validate_title(title)
}

fn validate_optional_description(description: &&String) -> Result<(), ValidationError> {
    match check_description(description.as_str()) {
        Some(message) => Err(field_error(message)),
        None => Ok(()),
    }
}

fn validate_priority(priority: i32) -> Result<(), ValidationError> {
    match check_priority(priority) {
        Some(message) => Err(field_error(message)),
        None => Ok(()),
    }
}

fn validate_optional_priority(priority: i32) -> Result<(), ValidationError> {
    validate_priority(priority)
}

fn validate_tags(tags: &[String]) -> Result<(), ValidationError> {
    match check_tags(tags) {
        Some(message) => Err(field_error(message)),
        None => Ok(()),
    }
}

fn validate_optional_tags(tags: &&Vec<String>) -> Result<(), ValidationError> {
    validate_tags(tags)
}

/// Текст для `Display` ошибки валидации: `поле: причина; …`.
fn format_fields(fields: &BTreeMap<String, String>) -> String {
    fields
        .iter()
        .map(|(field, message)| format!("{field}: {message}"))
        .collect::<Vec<_>>()
        .join("; ")
}

/// Приоритет по значениям двух осей (позиция 0 = A, позиция 1 = B):
/// A+B → 0, ¬A+B → 1, A+¬B → 2, ¬A+¬B → 3. Совпадает с legacy-маппингом 0.7.3.
pub fn priority_from_axis_values(a: bool, b: bool) -> i32 {
    match (a, b) {
        (true, true) => 0,
        (false, true) => 1,
        (true, false) => 2,
        (false, false) => 3,
    }
}

/// Значения осей по приоритету 0..=3. Неизвестное значение — `None`.
pub fn axis_values_from_priority(priority: i32) -> Option<(bool, bool)> {
    match priority {
        0 => Some((true, true)),
        1 => Some((false, true)),
        2 => Some((true, false)),
        3 => Some((false, false)),
        _ => None,
    }
}

/// Подзадача (§3.3 v0.8.0): чек-лист внутри задачи.
///
/// Хранится в `task_subtasks`, привязана к [`Task`] через `task_id`; при
/// удалении задачи удаляется каскадом (FK `ON DELETE CASCADE`).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Subtask {
    /// UUID подзадачи.
    pub id: Uuid,
    /// Задача-владелец.
    pub task_id: Uuid,
    /// Владелец (изоляция по `user_id`).
    pub user_id: Uuid,
    /// Заголовок (1..=256 символов после trim).
    pub title: String,
    /// Отмечена ли выполненной.
    pub is_done: bool,
    /// Позиция в списке (сортировка `position, created_at`).
    pub position: i32,
    /// Создана.
    pub created_at: DateTime<Utc>,
    /// Изменена.
    pub updated_at: DateTime<Utc>,
}

/// Данные новой подзадачи (HTTP-слой).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewSubtask {
    /// Заголовок (обязателен, 1..=256 после trim).
    pub title: String,
    /// Позиция в списке; `None` — в конец (`max(position) + 1`).
    #[serde(default)]
    pub position: Option<i32>,
}

/// Частичное обновление подзадачи: `None` — поле не трогаем.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtaskPatch {
    /// Новый заголовок.
    #[serde(default)]
    pub title: Option<String>,
    /// Новый флаг выполнения.
    #[serde(default)]
    pub is_done: Option<bool>,
    /// Новая позиция.
    #[serde(default)]
    pub position: Option<i32>,
}

impl SubtaskPatch {
    /// Есть ли что обновлять.
    pub fn is_empty(&self) -> bool {
        self.title.is_none() && self.is_done.is_none() && self.position.is_none()
    }
}

/// Проверка заголовка подзадачи (§3.3: 1..=256 символов после trim).
pub fn check_subtask_title(title: &str) -> Option<String> {
    let trimmed = title.trim();
    let len = trimmed.chars().count();
    if len == 0 {
        return Some("заголовок подзадачи не может быть пустым".to_owned());
    }
    if len > SUBTASK_TITLE_MAX_LEN {
        return Some(format!(
            "заголовок подзадачи длиннее {SUBTASK_TITLE_MAX_LEN} символов: {len}"
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn priority_from_axis_values_maps_all_combinations() {
        assert_eq!(priority_from_axis_values(true, true), 0);
        assert_eq!(priority_from_axis_values(false, true), 1);
        assert_eq!(priority_from_axis_values(true, false), 2);
        assert_eq!(priority_from_axis_values(false, false), 3);
    }

    #[test]
    fn axis_values_from_priority_maps_all_combinations() {
        assert_eq!(axis_values_from_priority(0), Some((true, true)));
        assert_eq!(axis_values_from_priority(1), Some((false, true)));
        assert_eq!(axis_values_from_priority(2), Some((true, false)));
        assert_eq!(axis_values_from_priority(3), Some((false, false)));
    }

    #[test]
    fn axis_values_from_priority_unknown_returns_none() {
        assert_eq!(axis_values_from_priority(-1), None);
        assert_eq!(axis_values_from_priority(4), None);
        assert_eq!(axis_values_from_priority(100), None);
    }

    #[test]
    fn roundtrip_priority_axis() {
        for p in 0..=3 {
            let (a, b) = axis_values_from_priority(p).unwrap();
            assert_eq!(priority_from_axis_values(a, b), p);
        }
    }
}
