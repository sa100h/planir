//! DTO задач для Mini App (P2-T2).
//!
//! Здесь только контракт JSON из ТЗ §6, §6.1: формы запросов (`POST`, `PUT`,
//! `PATCH .../status`), разбор параметров списка и форма ответа-страницы.
//! Проверки значений начинаются здесь (типы, диапазоны, ISO-8601) и
//! продолжаются доменом ([`NewTask::validate_at`], [`TaskPatch::validate_at`]) —
//! отказ в любом месте приезжает клиенту как 422 с картой «поле → причина».
//!
//! Решения, зафиксированные здесь:
//!
//! 1. **`PUT` различает «не передано» и `null`** (tri-state `Option<Option<T>>`):
//!    `null` в `description`/`dueAt` означает «снять значение», отсутствие поля —
//!    «не трогать». Без этого снять срок из интерфейса было бы невозможно:
//!    репозиторий пишет поля через `COALESCE`, который NULL не записывает
//!    (отчёт `docs/tasks/P2-T1.md` отдаёт этот вопрос сюда).
//! 2. **Параметры списка читаются строками и проверяются здесь** — иначе
//!    отвергнутый `status` или `limit` отдавал бы текстовый 400 от axum вместо
//!    общего формата ошибок `{"error": {...}}`.
//! 3. **`tags` — через запятую** (`tags=работа,дом`): Mini App формирует строку
//!    сам, повторяющиеся параметры (`tags=a&tags=b`) в axum выражаются только
//!    через дополнительную зависимость, которой нет в §4 ТЗ.
//! 4. Ответ списка — camelCase (`hasMore`), как все остальные ответы API.

use std::collections::BTreeMap;
use std::str::FromStr;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use uuid::Uuid;

use crate::error::AppError;
use crate::tasks::domain::{
    DEFAULT_PRIORITY, NewTask, PRIORITY_MAX, PRIORITY_MIN, RecurrenceMode, TAGS_MAX_COUNT, Task,
    TaskClear, TaskPatch, TaskPriorityValue, TaskStatus,
};
use crate::tasks::repo::{MAX_LIST_LIMIT, TaskCounts, TaskFilter, TaskSlice};

/// Размер страницы по умолчанию, если `limit` не передан.
pub const DEFAULT_LIST_LIMIT: i64 = 50;

/// Максимальная длина поисковой подстроки `q`.
pub const MAX_QUERY_LEN: usize = 200;

/// Тело `POST /api/v1/tasks` (ТЗ §6.1).
///
/// Отсутствующие поля берут дефолты ТЗ: `priority = 1`, `status = backlog`,
/// `tags = []`, `description`/`dueAt`/`remindAt` — пусто.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTaskRequest {
    /// Заголовок (3..=512 символов).
    pub title: String,
    /// Описание (≤10000 символов).
    #[serde(default)]
    pub description: Option<String>,
    /// Срок.
    #[serde(default)]
    pub due_at: Option<DateTime<Utc>>,
    /// Есть ли явное время в сроке (0.3.0-1). `None` — по факту: срок задал
    /// клиент, значит время есть.
    #[serde(default)]
    pub due_has_time: Option<bool>,
    /// Старт («когда начнём»).
    #[serde(default)]
    pub start_at: Option<DateTime<Utc>>,
    /// Задан ли у старта явный час (§3.6 v0.8.0). `None` — как у срока: есть
    /// `startAt` → время есть.
    #[serde(default)]
    pub start_has_time: Option<bool>,
    /// Правило повтора (§3.2 v0.8.0); `None` — не повторяется. Текст проходит
    /// [`RecurrenceRule::parse`], невалидный — 422.
    #[serde(default)]
    pub recurrence_rule: Option<String>,
    /// Режим порождения повтора (§3.2): `on_due` (дефолт) | `on_complete`.
    #[serde(default)]
    pub recurrence_mode: Option<String>,
    /// Явное напоминание; пусто — считать от срока и смещения профиля.
    #[serde(default)]
    pub remind_at: Option<DateTime<Utc>>,
    /// Приоритет 0..=3 (по умолчанию 1).
    #[serde(default = "default_priority")]
    pub priority: i32,
    /// Теги (≤20 по ≤50 символов).
    #[serde(default)]
    pub tags: Vec<String>,
    /// Начальный статус (по умолчанию `backlog`).
    #[serde(default = "default_status")]
    pub status: TaskStatus,
    /// Необязательный id задачи (идемпотентность, ТЗ §5.2): повтор с этим id —
    /// 200 без дубля. Невалидный UUID — 422 (слоёв разбора тела).
    #[serde(default)]
    pub id: Option<Uuid>,
    /// Значения по пользовательским осям (по одной строке на категорию).
    #[serde(default)]
    pub priorities: Vec<TaskPriorityValue>,
}

impl CreateTaskRequest {
    /// Проверить `recurrenceMode` (если передан); вернуть причину для 422.
    pub fn validate_recurrence_mode(&self) -> Option<String> {
        self.recurrence_mode
            .as_deref()
            .and_then(validate_recurrence_mode_text)
    }

    /// Собрать доменную задачу (дефолты уже подставлены `serde`).
    pub fn into_new_task(self) -> NewTask {
        NewTask {
            title: self.title,
            description: self.description,
            due_at: self.due_at,
            due_has_time: self.due_has_time.unwrap_or(self.due_at.is_some()),
            start_at: self.start_at,
            start_has_time: self.start_has_time.unwrap_or(self.start_at.is_some()),
            recurrence_rule: self.recurrence_rule,
            recurrence_mode: self
                .recurrence_mode
                .as_deref()
                .and_then(parse_recurrence_mode)
                .unwrap_or(RecurrenceMode::OnDue),
            remind_at: self.remind_at,
            priority: self.priority,
            priorities: self.priorities,
            tags: self.tags,
            status: self.status,
        }
    }
}

/// Разобрать текст режима повтора из DTO (`on_due`/`on_complete`); невалидный
/// текст — `None` (для `NewTask` подставляется дефолт `on_due`).
fn parse_recurrence_mode(text: &str) -> Option<RecurrenceMode> {
    match text {
        "on_due" => Some(RecurrenceMode::OnDue),
        "on_complete" => Some(RecurrenceMode::OnComplete),
        _ => None,
    }
}

/// Проверить сырой текст `recurrenceMode` из DTO; вернуть причину отказа для 422.
fn validate_recurrence_mode_text(text: &str) -> Option<String> {
    match text {
        "on_due" | "on_complete" => None,
        _ => Some(format!(
            "допустимые значения: on_due, on_complete; получено: {}",
            text
        )),
    }
}

/// Тело `PUT /api/v1/tasks/{id}` — частичное обновление (ТЗ §6.1).
///
/// `description`, `dueAt` и `startAt` — tri-state: поле не передано ↔ не трогаем,
/// `null` ↔ снимаем значение, значение ↔ записываем. Остальные поля — обычные
/// `Option`: `null` для них равнозначен «не передано».
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTaskRequest {
    /// Новый заголовок.
    #[serde(default)]
    pub title: Option<String>,
    /// Новое описание (`null` — снять).
    #[serde(default, deserialize_with = "absent_or_null")]
    pub description: Option<Option<String>>,
    /// Новый срок (`null` — снять вместе с напоминанием).
    #[serde(default, deserialize_with = "absent_or_null")]
    pub due_at: Option<Option<DateTime<Utc>>>,
    /// Есть ли в сроке время (`false` — только дата). `None` — не менять.
    #[serde(default)]
    pub due_has_time: Option<bool>,
    /// Новый старт (`null` — снять).
    #[serde(default, deserialize_with = "absent_or_null")]
    pub start_at: Option<Option<DateTime<Utc>>>,
    /// Задан ли у старта явный час (§3.6). `None` — не менять; снятие `startAt`
    /// сбрасывает флаг в `false` (обработчик).
    #[serde(default)]
    pub start_has_time: Option<bool>,
    /// Новое правило повтора (§3.2): `null` — снять повтор, текст — установить.
    #[serde(default, deserialize_with = "absent_or_null")]
    pub recurrence_rule: Option<Option<String>>,
    /// Новый режим повтора (§3.2): `on_due` | `on_complete`; `null` — не менять.
    #[serde(default)]
    pub recurrence_mode: Option<String>,
    /// Новое напоминание; пусто/`null` — пересчитать от срока и смещения профиля.
    #[serde(default)]
    pub remind_at: Option<DateTime<Utc>>,
    /// Новый приоритет.
    #[serde(default)]
    pub priority: Option<i32>,
    /// Новые теги (полная замена списка).
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    /// Новый статус (проверяется машиной переходов).
    #[serde(default)]
    pub status: Option<TaskStatus>,
    /// Новые значения осей (полная замена набора; отсутствие поля — не трогать).
    #[serde(default)]
    pub priorities: Option<Vec<TaskPriorityValue>>,
    /// База "изменена после" (ТЗ §5.2): если `task.updatedAt > base_updated_at` —
    /// 409. Приоритет над заголовком `If-Unmodified-Since` ниже обработчика (там
    /// заголовок приоритетнее).
    #[serde(default, rename = "base_updated_at")]
    pub base_updated_at: Option<DateTime<Utc>>,
}

impl UpdateTaskRequest {
    /// Проверить `recurrenceMode` (если передан); вернуть причину для 422.
    pub fn validate_recurrence_mode(&self) -> Option<String> {
        self.recurrence_mode
            .as_deref()
            .and_then(validate_recurrence_mode_text)
    }

    /// Разложить тело на патч домена и список полей к обнулению.
    pub fn into_change(self) -> (TaskPatch, TaskClear) {
        let mut clear = TaskClear::default();

        let description = match self.description {
            Some(None) => {
                clear.description = true;
                None
            }
            Some(Some(text)) => Some(text),
            None => None,
        };
        let start_at = match self.start_at {
            Some(None) => {
                clear.start_at = true;
                None
            }
            Some(Some(start)) => Some(start),
            None => None,
        };

        let due_at = match self.due_at {
            Some(None) => {
                clear.due_at = true;
                None
            }
            Some(Some(due)) => Some(due),
            None => None,
        };

        let recurrence_rule = match self.recurrence_rule {
            Some(None) => {
                clear.recurrence_rule = true;
                None
            }
            Some(Some(text)) => Some(Some(text)),
            None => None,
        };

        let patch = TaskPatch {
            title: self.title,
            description,
            due_at,
            due_has_time: self.due_has_time,
            start_at,
            start_has_time: self.start_has_time,
            recurrence_rule,
            recurrence_mode: self
                .recurrence_mode
                .as_deref()
                .and_then(parse_recurrence_mode),
            remind_at: self.remind_at,
            priority: self.priority,
            priorities: self.priorities,
            tags: self.tags,
            status: self.status,
        };
        (patch, clear)
    }
}

/// Тело `PATCH /api/v1/tasks/{id}/status`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusChangeRequest {
    /// Целевой статус.
    pub status: TaskStatus,
    /// База "изменена после" (ТЗ §5.2) — то же, что у `UpdateTaskRequest`.
    #[serde(default, rename = "base_updated_at")]
    pub base_updated_at: Option<DateTime<Utc>>,
}

/// Параметры `GET /api/v1/tasks`.
///
/// Все поля — строки: разбор и проверка выполняются в [`Self::parse`], чтобы
/// отказ приходил в общем формате ошибок, а не отказом десериализации axum.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskListQuery {
    /// Точный статус.
    pub status: Option<String>,
    /// Нижняя граница срока (ISO-8601).
    pub due_from: Option<String>,
    /// Верхняя граница срока (ISO-8601).
    pub due_to: Option<String>,
    /// Точный приоритет.
    pub priority: Option<String>,
    /// Теги через запятую.
    pub tags: Option<String>,
    /// Полнотекстовый запрос по заголовку и описанию (морфология русского).
    pub q: Option<String>,
    /// Размер страницы (1..=100).
    pub limit: Option<String>,
    /// Курсор — id последней задачи предыдущей страницы.
    pub cursor: Option<String>,
}

impl TaskListQuery {
    /// Разобрать и проверить параметры списка.
    ///
    /// Пустая строка считается отсутствующим параметром (`?status=&limit=`),
    /// все найденные причины отказа собираются сразу — клиент видит их вместе.
    ///
    /// # Ошибки
    /// `AppError::Validation` — 422, карта «параметр → причина».
    pub fn parse(self) -> Result<TaskFilter, AppError> {
        let mut errors = BTreeMap::new();
        let mut filter = TaskFilter {
            limit: DEFAULT_LIST_LIMIT,
            ..TaskFilter::default()
        };

        if let Some(raw) = non_empty(self.status.as_deref()) {
            match TaskStatus::from_str(raw) {
                Ok(status) => filter.status = Some(status),
                Err(_) => insert_error(
                    &mut errors,
                    "status",
                    format!(
                        "ожидается одно из backlog, todo, doing, done, canceled; получено {raw:?}"
                    ),
                ),
            }
        }

        if let Some(raw) = non_empty(self.due_from.as_deref()) {
            match parse_timestamp(raw) {
                Ok(at) => filter.due_from = Some(at),
                Err(reason) => insert_error(&mut errors, "dueFrom", reason),
            }
        }
        if let Some(raw) = non_empty(self.due_to.as_deref()) {
            match parse_timestamp(raw) {
                Ok(at) => filter.due_to = Some(at),
                Err(reason) => insert_error(&mut errors, "dueTo", reason),
            }
        }
        if let (Some(from), Some(to)) = (filter.due_from, filter.due_to)
            && from > to
        {
            insert_error(
                &mut errors,
                "dueTo",
                format!("верхняя граница срока раньше нижней: {from} > {to}"),
            );
        }

        if let Some(raw) = non_empty(self.priority.as_deref()) {
            match raw.parse::<i32>() {
                Ok(priority) if (PRIORITY_MIN..=PRIORITY_MAX).contains(&priority) => {
                    filter.priority = Some(priority);
                }
                _ => insert_error(
                    &mut errors,
                    "priority",
                    format!("ожидается целое в {PRIORITY_MIN}..={PRIORITY_MAX}, получено {raw:?}"),
                ),
            }
        }

        if let Some(raw) = non_empty(self.tags.as_deref()) {
            let tags: Vec<String> = raw
                .split(',')
                .map(str::trim)
                .filter(|tag| !tag.is_empty())
                .map(str::to_owned)
                .collect();
            if tags.len() > TAGS_MAX_COUNT {
                insert_error(
                    &mut errors,
                    "tags",
                    format!(
                        "тегов для фильтра не больше {TAGS_MAX_COUNT}, получено {}",
                        tags.len()
                    ),
                );
            } else {
                filter.tags = tags;
            }
        }

        if let Some(raw) = non_empty(self.q.as_deref()) {
            if raw.chars().count() > MAX_QUERY_LEN {
                insert_error(
                    &mut errors,
                    "q",
                    format!("поисковый запрос длиннее {MAX_QUERY_LEN} символов"),
                );
            } else {
                filter.q = Some(raw.to_owned());
            }
        }

        if let Some(raw) = non_empty(self.limit.as_deref()) {
            match raw.parse::<i64>() {
                Ok(limit) if (1..=MAX_LIST_LIMIT).contains(&limit) => filter.limit = limit,
                _ => insert_error(
                    &mut errors,
                    "limit",
                    format!("ожидается целое в 1..={MAX_LIST_LIMIT}, получено {raw:?}"),
                ),
            }
        }

        if let Some(raw) = non_empty(self.cursor.as_deref()) {
            match Uuid::parse_str(raw) {
                Ok(id) => filter.cursor = Some(id),
                Err(_) => insert_error(
                    &mut errors,
                    "cursor",
                    format!("ожидается UUID задачи, получено {raw:?}"),
                ),
            }
        }

        if errors.is_empty() {
            Ok(filter)
        } else {
            Err(AppError::Validation { fields: errors })
        }
    }
}

/// Ответ `GET /api/v1/tasks`: страница задач и курсор следующей (ТЗ §6).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskListResponse {
    /// Задачи страницы.
    pub tasks: Vec<Task>,
    /// Курсор следующей страницы — id последней задачи; `None` — страниц больше нет.
    pub cursor: Option<Uuid>,
    /// Есть ли задачи после этой страницы.
    pub has_more: bool,
}

impl TaskListResponse {
    /// Собрать ответ по странице выборки.
    pub fn new(slice: TaskSlice) -> Self {
        let cursor = if slice.has_more {
            slice.tasks.last().map(|task| task.id)
        } else {
            None
        };
        Self {
            tasks: slice.tasks,
            cursor,
            has_more: slice.has_more,
        }
    }
}

/// Ответ `GET /api/v1/tasks/counts` — агрегат по всем задачам пользователя
/// (0.3.0-2).
///
/// `all` = все задачи; `done` = выполненные; `p0..p3` = **невыполненные**
/// задачи с приоритетом 0..=3. Инвариант: `p0 + p1 + p2 + p3 + done == all` —
/// каждая задача либо выполнена, либо попадает в один из бакетов приоритетов.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskCountsResponse {
    /// Все задачи пользователя (включая выполненные).
    pub all: i64,
    /// Выполненные.
    pub done: i64,
    /// Невыполненные с приоритетом 0.
    pub p0: i64,
    /// Невыполненные с приоритетом 1.
    pub p1: i64,
    /// Невыполненные с приоритетом 2.
    pub p2: i64,
    /// Невыполненные с приоритетом 3.
    pub p3: i64,
}

impl TaskCountsResponse {
    /// Собрать ответ по репозиторному агрегату.
    pub fn new(counts: TaskCounts) -> Self {
        Self {
            all: counts.all,
            done: counts.done,
            p0: counts.p0,
            p1: counts.p1,
            p2: counts.p2,
            p3: counts.p3,
        }
    }
}

/// Дефолт приоритета (§6.1: `default 1`).
fn default_priority() -> i32 {
    DEFAULT_PRIORITY
}

/// Дефолт статуса новой задачи (§6.1: `default 'backlog'`).
fn default_status() -> TaskStatus {
    TaskStatus::Backlog
}

/// Различить «поле не передано» (`None`) и явный `null` (`Some(None)`).
fn absent_or_null<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// Значение параметра, если он задан и непустой.
fn non_empty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

/// Разобрать ISO-8601 со смещением (ТЗ §6.1: `string ISO-8601 with offset`).
fn parse_timestamp(raw: &str) -> Result<DateTime<Utc>, String> {
    DateTime::parse_from_rfc3339(raw)
        .map(|value| value.with_timezone(&Utc))
        .map_err(|err| format!("ожидается ISO-8601 со смещением ({err}); получено {raw:?}"))
}

/// Записать причину отказа по параметру.
fn insert_error(errors: &mut BTreeMap<String, String>, field: &str, reason: String) {
    errors.insert(field.to_owned(), reason);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(pairs: &[(&str, &str)]) -> TaskListQuery {
        let mut query = TaskListQuery::default();
        for (name, value) in pairs {
            match *name {
                "status" => query.status = Some((*value).to_owned()),
                "dueFrom" => query.due_from = Some((*value).to_owned()),
                "dueTo" => query.due_to = Some((*value).to_owned()),
                "priority" => query.priority = Some((*value).to_owned()),
                "tags" => query.tags = Some((*value).to_owned()),
                "q" => query.q = Some((*value).to_owned()),
                "limit" => query.limit = Some((*value).to_owned()),
                "cursor" => query.cursor = Some((*value).to_owned()),
                other => panic!("неизвестный параметр в стенде теста: {other}"),
            }
        }
        query
    }

    #[test]
    fn empty_query_uses_default_page_size() {
        let filter = TaskListQuery::default()
            .parse()
            .expect("пустой запрос допустим");
        assert_eq!(filter.limit, DEFAULT_LIST_LIMIT);
        assert!(filter.status.is_none());
        assert!(filter.tags.is_empty());
        assert!(filter.q.is_none());
        assert!(filter.cursor.is_none());
    }

    #[test]
    fn blank_parameters_are_treated_as_absent() {
        let filter = query(&[("status", "  "), ("limit", ""), ("tags", " , "), ("q", "")])
            .parse()
            .expect("пустые значения — не ошибка");
        assert!(filter.status.is_none());
        assert_eq!(filter.limit, DEFAULT_LIST_LIMIT);
        assert!(filter.tags.is_empty());
        assert!(filter.q.is_none());
    }

    #[test]
    fn filters_are_parsed_with_bounds() {
        let filter = query(&[
            ("status", "doing"),
            ("priority", "3"),
            ("tags", "работа, дом ,"),
            ("q", "отчёт"),
            ("limit", "100"),
            ("dueFrom", "2026-10-09T00:00:00+00:00"),
            ("dueTo", "2026-10-10T00:00:00+00:00"),
        ])
        .parse()
        .expect("корректные параметры принимаются");
        assert_eq!(filter.status, Some(TaskStatus::Doing));
        assert_eq!(filter.priority, Some(3));
        assert_eq!(filter.tags, vec!["работа".to_owned(), "дом".to_owned()]);
        assert_eq!(filter.q.as_deref(), Some("отчёт"));
        assert_eq!(filter.limit, MAX_LIST_LIMIT);
        assert!(filter.due_from.is_some() && filter.due_to.is_some());
    }

    #[test]
    fn all_bad_parameters_are_reported_at_once() {
        let error = query(&[
            ("status", "archived"),
            ("priority", "9"),
            ("limit", "101"),
            ("cursor", "не-uuid"),
            ("dueFrom", "вчера"),
        ])
        .parse()
        .expect_err("параметры вне контракта обязаны отклоняться");

        assert_eq!(error.status(), axum::http::StatusCode::UNPROCESSABLE_ENTITY);
        let AppError::Validation { fields } = &error else {
            panic!("ожидался Validation, получено {error:?}");
        };
        for field in ["status", "priority", "limit", "cursor", "dueFrom"] {
            assert!(
                fields.contains_key(field),
                "нет причины для {field}: {fields:?}"
            );
        }
    }

    #[test]
    fn due_window_order_is_checked() {
        let error = query(&[
            ("dueFrom", "2026-10-10T00:00:00+00:00"),
            ("dueTo", "2026-10-09T00:00:00+00:00"),
        ])
        .parse()
        .expect_err("перевёрнутое окно обязано отклоняться");
        let AppError::Validation { fields } = &error else {
            panic!("ожидался Validation, получено {error:?}");
        };
        assert!(fields.contains_key("dueTo"), "{fields:?}");
    }

    #[test]
    fn limit_bounds_are_inclusive() {
        for ok in ["1", "50", "100"] {
            let filter = query(&[("limit", ok)]).parse().expect("граница допустима");
            assert_eq!(filter.limit, ok.parse::<i64>().unwrap_or_default());
        }
        for bad in ["0", "-1", "1000", "десять"] {
            assert!(
                query(&[("limit", bad)]).parse().is_err(),
                "limit={bad} обязан отклоняться"
            );
        }
    }

    #[test]
    fn create_uses_spec_defaults() {
        let request: CreateTaskRequest =
            serde_json::from_str(r#"{"title":"Купить хлеб"}"#).expect("тело разбирается");
        let task = request.into_new_task();
        assert_eq!(task.priority, DEFAULT_PRIORITY);
        assert_eq!(task.status, TaskStatus::Backlog);
        assert!(task.tags.is_empty());
        assert!(task.due_at.is_none() && task.remind_at.is_none());
    }

    #[test]
    fn update_distinguishes_absent_and_null() {
        let body: UpdateTaskRequest = serde_json::from_str(
            r#"{"title":"Новый","description":null,"dueAt":null,"startAt":null,"priority":2}"#,
        )
        .expect("тело разбирается");
        let (patch, clear) = body.into_change();
        assert_eq!(patch.title.as_deref(), Some("Новый"));
        assert_eq!(patch.priority, Some(2));
        assert!(
            clear.description && clear.due_at && clear.start_at,
            "null — это обнуление"
        );
        assert!(!clear.is_empty());

        let untouched = UpdateTaskRequest::default();
        let (patch, clear) = untouched.into_change();
        assert!(patch.is_empty());
        assert!(clear.is_empty(), "пустое тело ничего не обнуляет");
    }

    #[test]
    fn update_value_and_null_are_not_confused() {
        let body: UpdateTaskRequest = serde_json::from_str(
            r#"{"description":"описание","dueAt":"2026-10-10T10:00:00+00:00"}"#,
        )
        .expect("тело разбирается");
        let (patch, clear) = body.into_change();
        assert_eq!(patch.description.as_deref(), Some("описание"));
        assert!(patch.due_at.is_some());
        assert!(clear.is_empty(), "значения — не обнуление");
    }

    #[test]
    fn task_response_serializes_due_has_time_as_camel_case() {
        let with_time = Task {
            id: Uuid::new_v4(),
            user_id: Uuid::nil(),
            title: "Срок с временем".to_owned(),
            description: None,
            due_at: Some(
                DateTime::parse_from_rfc3339("2026-10-10T10:00:00+00:00")
                    .expect("дата разбирается")
                    .with_timezone(&Utc),
            ),
            due_has_time: true,
            start_at: None,
            start_has_time: false,
            recurrence_rule: None,
            recurrence_mode: crate::tasks::domain::RecurrenceMode::default(),
            series_id: None,
            recurrence_spawned_id: None,
            subtask_counts: None,
            remind_at: None,
            status: TaskStatus::Backlog,
            priority: DEFAULT_PRIORITY,
            tags: Vec::new(),
            priorities: Vec::new(),
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };
        let json = serde_json::to_value(&with_time).expect("задача сериализуется");
        assert_eq!(json["dueHasTime"], serde_json::json!(true));
        assert_eq!(json["dueAt"], serde_json::json!("2026-10-10T10:00:00Z"));

        let mut date_only = with_time.clone();
        date_only.due_has_time = false;
        let json = serde_json::to_value(&date_only).expect("задача сериализуется");
        assert_eq!(json["dueHasTime"], serde_json::json!(false));
        assert!(
            json["dueAt"].is_string(),
            "дата без времени остаётся в сроке"
        );
    }

    #[test]
    fn create_request_defaults_due_has_time_to_timed_when_due_at_set() {
        // Явного флага нет — срок задан, время есть (как раньше).
        let request: CreateTaskRequest =
            serde_json::from_str(r#"{"title":"Тест","dueAt":"2026-10-10T10:00:00+00:00"}"#)
                .expect("тело разбирается");
        assert!(request.into_new_task().due_has_time);
        // Явный флаг "false" (дата без времени) не перезаписывается.
        let request: CreateTaskRequest = serde_json::from_str(
            r#"{"title":"Тест","dueAt":"2026-10-10T00:00:00+00:00","dueHasTime":false}"#,
        )
        .expect("тело разбирается");
        assert!(!request.into_new_task().due_has_time);
    }

    #[test]
    fn list_response_exposes_cursor_only_when_more_pages() {
        let task = |title: &str| Task {
            id: Uuid::new_v4(),
            user_id: Uuid::nil(),
            title: title.to_owned(),
            description: None,
            due_at: None,
            due_has_time: false,
            start_at: None,
            start_has_time: false,
            recurrence_rule: None,
            recurrence_mode: crate::tasks::domain::RecurrenceMode::default(),
            series_id: None,
            recurrence_spawned_id: None,
            subtask_counts: None,
            remind_at: None,
            status: TaskStatus::Backlog,
            priority: DEFAULT_PRIORITY,
            tags: Vec::new(),
            priorities: Vec::new(),
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };

        let last = task("последняя");
        let response = TaskListResponse::new(TaskSlice {
            tasks: vec![task("первая"), last.clone()],
            has_more: true,
        });
        assert_eq!(response.cursor, Some(last.id));
        assert!(response.has_more);

        let response = TaskListResponse::new(TaskSlice {
            tasks: vec![last],
            has_more: false,
        });
        assert_eq!(response.cursor, None, "последняя страница курсора не даёт");
        assert!(!response.has_more);
    }
}
