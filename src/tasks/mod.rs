//! «Планир» — модуль домена задач (P2-T1).
//!
//! Фасад модуля: правила предметной области ([`domain`]) и доступ к данным
//! ([`repo`]). HTTP-слой задач (`src/http/routes/tasks.rs`) появится в P2-T2 и
//! будет вызывать только эти функции.
//!
//! Инварианты модуля:
//! - валидация полей — одна точка [`NewTask::validate_at`] / [`TaskPatch::validate_at`];
//! - переходы статусов — только через [`TaskStatus::can_move_to`]
//!   (репозиторий его соблюдает, в том числе при частичном обновлении);
//! - любая выборка/изменение фильтруются по `user_id` — чужая задача
//!   неотличима от несуществующей.

pub mod domain;
pub mod repo;

pub use domain::{
    DEFAULT_PRIORITY, DEFAULT_REMIND_OFFSET_MIN, DESCRIPTION_MAX_LEN, DUE_AT_FUTURE_WINDOW,
    DUE_AT_PAST_WINDOW, DomainError, NewTask, PRIORITY_MAX, PRIORITY_MIN, TAG_MAX_LEN,
    TAGS_MAX_COUNT, TITLE_MAX_LEN, TITLE_MIN_LEN, Task, TaskClear, TaskPatch, TaskStatus,
    default_remind_at,
};
pub use repo::{
    MAX_LIST_LIMIT, TaskCounts, TaskFilter, TaskRepoError, TaskSlice, count_by_user,
    counts_by_user, delete, get, insert, list, list_by_user, set_status, update, update_with_clear,
};
