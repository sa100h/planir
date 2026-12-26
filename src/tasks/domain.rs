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
    /// Снять старт (`startAt: null`).
    pub start_at: bool,
}

impl TaskClear {
    /// Нечего обнулять.
    pub fn is_empty(&self) -> bool {
        !self.description && !self.due_at && !self.start_at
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
