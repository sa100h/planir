//! P2-T1 · испытания домена задач и репозитория.
//!
//! Две части:
//! 1. **unit** — правила валидации полей, машина статусов, `remind_at` по
//!    умолчанию, сериализация. Без стенда, гоняются всегда.
//! 2. **репозиторий** — CRUD и изоляция пользователей на живом PostgreSQL.
//!
//! PostgreSQL нужен живой. Если стенда нет — испытание печатает причину и
//! пропускается: `cargo test` без стенда не должен падать (AGENTS.md;
//! `#[ignore]` в репозитории запрещён).
//!
//! Локально (см. `docs/tasks/P2-T1.md`):
//!
//! ```text
//! $ DATABASE_URL='postgres:///planner?host=/var/run/postgresql&user=$USER' cargo test --test task_domain
//! ```
//!
//! Каждое испытание работает со своим пользователем (отрицательный
//! `tg_user_id` — пространство, свободное от настоящих Telegram id), поэтому
//! прогоны параллельны и не мешают друг другу. Пользователь заводится через
//! `plannir::users::ensure_user` — так репозиторий задач проверяется вместе с
//! модулем пользователей (FK `tasks.user_id → users.id`).

use std::error::Error;
use std::time::Duration as StdDuration;

use chrono::{Duration, Utc};
use plannir::tasks::{
    DEFAULT_PRIORITY, DEFAULT_REMIND_OFFSET_MIN, DomainError, NewTask, TAG_MAX_LEN, TAGS_MAX_COUNT,
    TaskPatch, TaskRepoError, TaskStatus, default_remind_at, delete, get, insert, list_by_user,
    set_status, update,
};
use plannir::users::ensure_user;
use sqlx::postgres::{PgPool, PgPoolOptions};
use uuid::Uuid;

// --- unit: валидация полей -------------------------------------------------

fn title_of(len: usize) -> String {
    "т".repeat(len)
}

fn tags_of(count: usize, len: usize) -> Vec<String> {
    (0..count).map(|_| "т".repeat(len)).collect()
}

#[test]
fn title_length_bounds() {
    let now = Utc::now();
    for title in ["", "а", "аб"] {
        let err = NewTask::new(title)
            .validate_at(now)
            .expect_err("заголовок короче 3 символов обязан отклоняться");
        assert!(
            err.fields()
                .is_some_and(|fields| fields.contains_key("title")),
            "ожидалась ошибка поля title, получено {err:?}"
        );
    }
    for len in [3, 200, 512] {
        assert!(
            NewTask::new(title_of(len)).validate_at(now).is_ok(),
            "заголовок из {len} символов допустим"
        );
    }
    let long = NewTask::new(title_of(513)).validate_at(now);
    assert!(long.is_err(), "513 символов — длиннее предела");
    // Длина считается по символам, как `char_length` в схеме: 512 «т» — это
    // 1024 байта, и CHECK-у схемы такой заголовок соответствует.
    assert_eq!(title_of(512).chars().count(), 512);
}

#[test]
fn description_length_bounds() {
    let now = Utc::now();
    let mut task = NewTask::new("Купить хлеб");
    task.description = Some("о".repeat(10_000));
    assert!(task.validate_at(now).is_ok(), "10000 символов допустимо");

    task.description = Some("о".repeat(10_001));
    let err = task
        .validate_at(now)
        .expect_err("10001 символ — длиннее предела");
    assert!(
        err.fields()
            .is_some_and(|fields| fields.contains_key("description"))
    );

    task.description = None;
    assert!(task.validate_at(now).is_ok(), "описание необязательно");
}

#[test]
fn priority_bounds() {
    let now = Utc::now();
    for bad in [-1, 4, i32::MAX, i32::MIN] {
        let mut task = NewTask::new("Позвонить в банк");
        task.priority = bad;
        assert!(task.validate_at(now).is_err(), "приоритет {bad} вне 0..=3");
    }
    for good in [0, 1, 3] {
        let mut task = NewTask::new("Позвонить в банк");
        task.priority = good;
        assert!(task.validate_at(now).is_ok(), "приоритет {good} допустим");
    }
    assert_eq!(NewTask::new("Позвонить в банк").priority, DEFAULT_PRIORITY);
}

#[test]
fn tags_bounds() {
    let now = Utc::now();
    let mut task = NewTask::new("Разобрать почту");
    task.tags = tags_of(TAGS_MAX_COUNT, TAG_MAX_LEN);
    assert!(task.validate_at(now).is_ok(), "20 тегов по 50 символов");

    task.tags = tags_of(TAGS_MAX_COUNT + 1, 3);
    assert!(task.validate_at(now).is_err(), "21 тег — больше предела");

    task.tags = vec![title_of(TAG_MAX_LEN + 1)];
    assert!(task.validate_at(now).is_err(), "тег из 51 символа");

    task.tags = vec![String::new()];
    assert!(task.validate_at(now).is_err(), "пустой тег");

    task.tags = Vec::new();
    assert!(task.validate_at(now).is_ok(), "теги необязательны");
}

#[test]
fn due_at_window() {
    let now = Utc::now();

    let mut task = NewTask::new("Сдать отчёт");
    task.due_at = Some(now - Duration::days(1));
    assert!(
        task.validate_at(now).is_ok(),
        "ровно сутки назад — допустимо"
    );

    task.due_at = Some(now - Duration::days(1) - Duration::minutes(1));
    let err = task
        .validate_at(now)
        .expect_err("раньше, чем now − 1 сутки");
    assert!(
        err.fields()
            .is_some_and(|fields| fields.contains_key("due_at")),
        "ожидалась ошибка поля due_at"
    );

    task.due_at = Some(now + Duration::days(3_650));
    assert!(task.validate_at(now).is_ok(), "ровно +10 лет — допустимо");

    task.due_at = Some(now + Duration::days(3_651));
    assert!(task.validate_at(now).is_err(), "позже +10 лет");

    task.due_at = Some(now + Duration::days(4_015));
    assert!(task.validate_at(now).is_err(), "+11 лет — отказ");

    task.due_at = None;
    assert!(task.validate_at(now).is_ok(), "срок необязателен");
}

#[test]
fn several_fields_fail_at_once() {
    let now = Utc::now();
    let mut task = NewTask::new("аб");
    task.priority = 9;
    task.tags = vec![String::new()];
    let err = task.validate_at(now).expect_err("три поля неверны");
    let fields = err.fields().expect("ошибка валидации полей");
    assert!(fields.contains_key("title"));
    assert!(fields.contains_key("priority"));
    assert!(fields.contains_key("tags"));
    assert_eq!(fields.len(), 3, "лишние поля в отчёте: {fields:?}");
}

// --- unit: машина статусов -------------------------------------------------

#[test]
fn status_machine_allows_forward_chain_and_jumps() {
    use TaskStatus::{Backlog, Doing, Done, Todo};

    for (from, to) in [
        (Backlog, Todo),
        (Todo, Doing),
        (Doing, Done),
        (Backlog, Doing),
        (Todo, Done),
        (Backlog, Done),
    ] {
        assert!(from.can_move_to(to), "{from} → {to} должен быть разрешён");
    }
    for status in [Backlog, Todo, Doing, Done, TaskStatus::Canceled] {
        assert!(status.can_move_to(status), "{status} → {status} — no-op");
    }
}

#[test]
fn status_machine_allows_cancel_and_repairs() {
    use TaskStatus::{Backlog, Canceled, Doing, Done, Todo};

    for from in [Backlog, Todo, Doing] {
        assert!(from.can_move_to(Canceled), "{from} → canceled разрешён");
    }
    assert!(Canceled.can_move_to(Backlog), "возврат отменённой в работу");
    assert!(Done.can_move_to(Todo), "переоткрытие завершённой");
    assert!(
        !Done.can_move_to(Canceled),
        "завершённую задачу не «отменяют»"
    );
}

#[test]
fn status_machine_rejects_backward_and_unknown() {
    use TaskStatus::{Backlog, Canceled, Doing, Done, Todo};

    for (from, to) in [
        (Doing, Backlog),
        (Done, Doing),
        (Done, Backlog),
        (Canceled, Todo),
        (Canceled, Doing),
        (Canceled, Done),
    ] {
        assert!(!from.can_move_to(to), "{from} → {to} обязан быть отклонён");
    }
    assert!(Backlog.can_move_to(Todo), "вперёд по цепочке можно");
}

#[test]
fn status_round_trips_through_db_strings() {
    for status in [
        TaskStatus::Backlog,
        TaskStatus::Todo,
        TaskStatus::Doing,
        TaskStatus::Done,
        TaskStatus::Canceled,
    ] {
        assert_eq!(
            status
                .as_str()
                .parse::<TaskStatus>()
                .expect("известный статус"),
            status
        );
        assert_eq!(status.to_string(), status.as_str());
    }
    assert!(matches!(
        "banana".parse::<TaskStatus>(),
        Err(DomainError::UnknownStatus(value)) if value == "banana"
    ));
}

// --- unit: remind_at по умолчанию -----------------------------------------

#[test]
fn default_remind_at_uses_offset() {
    let now = Utc::now();

    assert_eq!(default_remind_at(None, DEFAULT_REMIND_OFFSET_MIN), None);

    assert_eq!(
        default_remind_at(Some(now), DEFAULT_REMIND_OFFSET_MIN),
        Some(now - Duration::minutes(60)),
        "дефолт — за 60 минут до срока"
    );
    assert_eq!(
        default_remind_at(Some(now), 0),
        Some(now),
        "нулевое смещение — напоминание в срок"
    );
    assert_eq!(
        default_remind_at(Some(now), 7 * 24 * 60),
        Some(now - Duration::days(7)),
        "неделя до срока"
    );
}

#[test]
fn task_json_uses_camel_case() {
    let now = Utc::now();
    let task = plannir::tasks::Task {
        id: Uuid::nil(),
        user_id: Uuid::nil(),
        title: "Позвонить в банк".to_owned(),
        description: None,
        due_at: Some(now),
        due_has_time: true,
        start_at: None,
        start_has_time: false,
        recurrence_rule: None,
        recurrence_mode: plannir::tasks::domain::RecurrenceMode::default(),
        series_id: None,
        recurrence_spawned_id: None,
        subtask_counts: None,
        remind_at: Some(now - Duration::minutes(60)),
        status: TaskStatus::Backlog,
        priority: DEFAULT_PRIORITY,
        tags: vec!["дом".to_owned()],
        priorities: Vec::new(),
        created_at: now,
        updated_at: now,
    };
    let json = serde_json::to_value(&task).expect("задача сериализуется");
    for key in [
        "id",
        "userId",
        "title",
        "description",
        "dueAt",
        "remindAt",
        "status",
        "priority",
        "tags",
        "createdAt",
        "updatedAt",
    ] {
        assert!(json.get(key).is_some(), "в JSON нет поля {key}: {json}");
    }
    assert_eq!(json["status"], "backlog");
}

#[test]
fn patch_validates_only_present_fields() {
    let now = Utc::now();

    let empty = TaskPatch::default();
    assert!(empty.is_empty());
    assert!(empty.validate_at(now).is_ok());

    let ok = TaskPatch {
        title: Some("Новый заголовок".to_owned()),
        priority: Some(3),
        tags: Some(vec!["работа".to_owned()]),
        ..TaskPatch::default()
    };
    assert!(ok.validate_at(now).is_ok());

    let bad = TaskPatch {
        title: Some("аб".to_owned()),
        priority: Some(7),
        ..TaskPatch::default()
    };
    let err = bad.validate_at(now).expect_err("поля неверны");
    let fields = err.fields().expect("ошибка полей");
    assert!(fields.contains_key("title") && fields.contains_key("priority"));

    let due = TaskPatch {
        due_at: Some(now - Duration::days(3)),
        ..TaskPatch::default()
    };
    assert!(due.validate_at(now).is_err(), "срок вне окна отклоняется");
}

// --- репозиторий: живой PostgreSQL ----------------------------------------

/// Строка подключения из `DATABASE_URL`, с фоллбеком на локальный `planner`
/// (как в `tests/db_schema.rs` и `tests/users_api.rs`).
fn database_url() -> String {
    if let Ok(url) = std::env::var("DATABASE_URL") {
        return url;
    }
    let user = std::env::var("PG_USER")
        .unwrap_or_else(|_| std::env::var("USER").unwrap_or_else(|_| "postgres".to_string()));
    let password = std::env::var("PG_PASSWORD").unwrap_or_default();
    format!("postgres://{user}:{password}@127.0.0.1:5432/planner")
}

/// Пул к живому PostgreSQL; `None` — стенда нет, испытание пропускается.
async fn live_pool() -> Result<Option<PgPool>, Box<dyn Error>> {
    let url = database_url();
    let pool = match PgPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(StdDuration::from_secs(3))
        .connect(&url)
        .await
    {
        Ok(pool) => pool,
        Err(err) => {
            eprintln!("[пропуск] PostgreSQL недоступен: {err}");
            eprintln!(
                "[пропуск] поднять стенд: podman-compose -f deploy/compose.yaml up -d; \
                 строку подключения задать через DATABASE_URL"
            );
            return Ok(None);
        }
    };
    plannir::db::run_migrations(&pool).await?;
    Ok(Some(pool))
}

/// Завести отдельного пользователя для испытания (FK `tasks.user_id`).
async fn user(pool: &PgPool) -> Result<Uuid, Box<dyn Error>> {
    let random = Uuid::new_v4().as_u128() % 1_000_000_000;
    let tg_user_id = -((random as i64) + 1);
    Ok(ensure_user(pool, tg_user_id).await?.id)
}

fn task_with(title: &str) -> NewTask {
    NewTask::new(title)
}

/// Привести метку времени к точности `timestamptz` (микросекунды).
///
/// PostgreSQL хранит микросекунды, `DateTime<Utc>` — наносекунды, поэтому
/// ожидание в испытании сравнивается с записанным значением на микросекундной
/// сетке (`repo::to_db` делает то же самое перед записью).
fn micros(ts: chrono::DateTime<Utc>) -> chrono::DateTime<Utc> {
    chrono::DateTime::from_timestamp_micros(ts.timestamp_micros()).expect("корректная метка")
}

#[tokio::test]
async fn insert_persists_task_and_computes_remind_at() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let user_id = user(&pool).await?;
    let due = Utc::now() + Duration::days(2);

    let mut new = task_with("Сдать отчёт");
    new.description = Some("с графиками".to_owned());
    new.due_at = Some(due);
    new.priority = 0;
    new.tags = vec!["работа".to_owned(), "отчёт".to_owned()];

    let created = insert(&pool, user_id, &new, DEFAULT_REMIND_OFFSET_MIN).await?;

    assert_eq!(created.user_id, user_id);
    assert_eq!(created.title, "Сдать отчёт");
    assert_eq!(created.description.as_deref(), Some("с графиками"));
    assert_eq!(created.status, TaskStatus::Backlog);
    assert_eq!(created.priority, 0);
    assert_eq!(created.tags, vec!["работа", "отчёт"]);
    assert_eq!(created.due_at, Some(micros(due)));
    assert_eq!(
        created.remind_at,
        Some(micros(due) - Duration::minutes(i64::from(DEFAULT_REMIND_OFFSET_MIN))),
        "напоминание считается от срока и смещения профиля"
    );

    let loaded = get(&pool, user_id, created.id)
        .await?
        .expect("задача читается по id");
    assert_eq!(loaded.id, created.id);
    assert_eq!(loaded.remind_at, created.remind_at);
    assert_eq!(loaded.tags, created.tags);
    assert_eq!(loaded.created_at, created.created_at);
    Ok(())
}

#[tokio::test]
async fn insert_without_due_at_has_no_reminder() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let user_id = user(&pool).await?;

    let created = insert(
        &pool,
        user_id,
        &task_with("Разобрать беклог"),
        DEFAULT_REMIND_OFFSET_MIN,
    )
    .await?;

    assert_eq!(created.due_at, None);
    assert_eq!(created.remind_at, None, "без срока напоминания нет");
    assert_eq!(created.priority, DEFAULT_PRIORITY);
    assert!(created.tags.is_empty());
    Ok(())
}

#[tokio::test]
async fn explicit_remind_at_wins_over_default() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let user_id = user(&pool).await?;
    let due = Utc::now() + Duration::days(1);
    let explicit = due - Duration::minutes(15);

    let mut new = task_with("Позвонить в банк");
    new.due_at = Some(due);
    new.remind_at = Some(explicit);

    let created = insert(&pool, user_id, &new, DEFAULT_REMIND_OFFSET_MIN).await?;
    assert_eq!(created.remind_at, Some(micros(explicit)));
    Ok(())
}

#[tokio::test]
async fn tasks_are_isolated_between_users() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let owner = user(&pool).await?;
    let stranger = user(&pool).await?;

    let task = insert(&pool, owner, &task_with("Личная задача"), 60).await?;

    assert!(
        get(&pool, stranger, task.id).await?.is_none(),
        "чужая задача не читается"
    );
    assert!(
        list_by_user(&pool, stranger).await?.is_empty(),
        "в списке постороннего её нет"
    );
    assert!(
        update(&pool, stranger, task.id, &TaskPatch::default(), 60)
            .await?
            .is_none(),
        "чужую задачу нельзя обновить"
    );
    assert!(
        set_status(&pool, stranger, task.id, TaskStatus::Todo)
            .await?
            .is_none(),
        "чужую задачу нельзя перевести в другой статус"
    );
    assert!(
        !delete(&pool, stranger, task.id).await?,
        "чужую задачу нельзя удалить"
    );

    // Владелец при этом видит и может всё.
    assert!(get(&pool, owner, task.id).await?.is_some());
    assert_eq!(
        set_status(&pool, owner, task.id, TaskStatus::Todo)
            .await?
            .map(|task| task.status),
        Some(TaskStatus::Todo)
    );
    Ok(())
}

#[tokio::test]
async fn list_orders_by_status_due_priority() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let user_id = user(&pool).await?;
    let now = Utc::now();

    // Заводим в «неправильном» порядке, чтобы проверялся именно ORDER BY.
    let _later_todo = {
        let mut new = task_with("todo со сроком позже");
        new.due_at = Some(now + Duration::days(5));
        new.status = TaskStatus::Todo;
        new.priority = 1;
        insert(&pool, user_id, &new, 60).await?
    };
    let _doing = {
        let mut new = task_with("в работе");
        new.status = TaskStatus::Doing;
        insert(&pool, user_id, &new, 60).await?
    };
    let _canceled = {
        let mut new = task_with("отменённая");
        new.status = TaskStatus::Canceled;
        insert(&pool, user_id, &new, 60).await?
    };
    let backlog_no_due = insert(&pool, user_id, &task_with("беклог без срока"), 60).await?;
    let backlog_soon = {
        let mut new = task_with("беклог со сроком скоро");
        new.due_at = Some(now + Duration::days(1));
        new.priority = 3;
        insert(&pool, user_id, &new, 60).await?
    };
    let backlog_high_priority = {
        let mut new = task_with("беклог приоритетный");
        new.due_at = Some(now + Duration::days(1));
        new.priority = 0;
        insert(&pool, user_id, &new, 60).await?
    };

    let listed = list_by_user(&pool, user_id).await?;
    let titles: Vec<String> = listed.iter().map(|task| task.title.clone()).collect();

    assert_eq!(
        titles,
        vec![
            "беклог приоритетный".to_owned(),
            "беклог со сроком скоро".to_owned(),
            "беклог без срока".to_owned(),
            "todo со сроком позже".to_owned(),
            "в работе".to_owned(),
            "отменённая".to_owned(),
        ],
        "порядок: статус по цепочке → срок (без срока в конце) → приоритет"
    );
    assert_eq!(plannir::tasks::count_by_user(&pool, user_id).await?, 6);
    let ids: Vec<Uuid> = listed.iter().map(|task| task.id).collect();
    let unique: std::collections::BTreeSet<Uuid> = ids.iter().copied().collect();
    assert_eq!(unique.len(), ids.len(), "в выдаче нет дублей");
    assert_eq!(backlog_no_due.priority, DEFAULT_PRIORITY);
    assert_eq!(backlog_soon.priority, 3);
    assert_eq!(backlog_high_priority.priority, 0);
    Ok(())
}

#[tokio::test]
async fn update_changes_only_given_fields() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let user_id = user(&pool).await?;
    let due = Utc::now() + Duration::days(3);

    let mut new = task_with("Черновик");
    new.description = Some("описание".to_owned());
    new.due_at = Some(due);
    new.priority = 2;
    new.tags = vec!["черновик".to_owned()];
    let created = insert(&pool, user_id, &new, DEFAULT_REMIND_OFFSET_MIN).await?;

    // Патч одного поля: всё остальное на месте.
    let patched = update(
        &pool,
        user_id,
        created.id,
        &TaskPatch {
            title: Some("Финальный заголовок".to_owned()),
            ..TaskPatch::default()
        },
        DEFAULT_REMIND_OFFSET_MIN,
    )
    .await?
    .expect("задача обновлена");

    assert_eq!(patched.title, "Финальный заголовок");
    assert_eq!(patched.description, created.description);
    assert_eq!(patched.due_at, created.due_at);
    assert_eq!(patched.priority, created.priority);
    assert_eq!(patched.tags, created.tags);
    assert!(
        patched.updated_at >= created.updated_at,
        "updated_at пишет приложение"
    );

    // Новый срок пересчитывает напоминание (ТЗ §10: create/update with due_at).
    let moved = due + Duration::days(1);
    let rescheduled = update(
        &pool,
        user_id,
        created.id,
        &TaskPatch {
            due_at: Some(moved),
            ..TaskPatch::default()
        },
        30,
    )
    .await?
    .expect("срок обновлён");
    assert_eq!(rescheduled.due_at, Some(micros(moved)));
    assert_eq!(
        rescheduled.remind_at,
        Some(micros(moved) - Duration::minutes(30))
    );

    // Явное напоминание из патча важнее расчётного.
    let explicit = moved - Duration::minutes(5);
    let explicit_patch = update(
        &pool,
        user_id,
        created.id,
        &TaskPatch {
            remind_at: Some(explicit),
            ..TaskPatch::default()
        },
        30,
    )
    .await?
    .expect("напоминание обновлено");
    assert_eq!(explicit_patch.remind_at, Some(micros(explicit)));

    // Пустой патч — no-op, задача та же.
    let untouched = update(&pool, user_id, created.id, &TaskPatch::default(), 30)
        .await?
        .expect("задача на месте");
    assert_eq!(untouched.remind_at, explicit_patch.remind_at);
    Ok(())
}

#[tokio::test]
async fn status_transitions_are_enforced_by_repo() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let user_id = user(&pool).await?;
    let task = insert(&pool, user_id, &task_with("Двигаем статусы"), 60).await?;

    // backlog → todo → done (с пропуском doing).
    let todo = set_status(&pool, user_id, task.id, TaskStatus::Todo)
        .await?
        .expect("переход разрешён");
    assert_eq!(todo.status, TaskStatus::Todo);
    let done = set_status(&pool, user_id, task.id, TaskStatus::Done)
        .await?
        .expect("прыжок через шаг разрешён");
    assert_eq!(done.status, TaskStatus::Done);

    // done → canceled запрещён машиной.
    let err = set_status(&pool, user_id, task.id, TaskStatus::Canceled)
        .await
        .expect_err("завершённую задачу нельзя «отменить»");
    assert!(
        matches!(
            err,
            TaskRepoError::Domain(DomainError::BadTransition { .. })
        ),
        "ожидался отказ машины статусов, получено {err:?}"
    );

    // Состояние в БД не изменилось после отказа.
    assert_eq!(
        get(&pool, user_id, task.id).await?.map(|task| task.status),
        Some(TaskStatus::Done)
    );

    // Переоткрытие и отмена незавершённой — разрешены.
    assert_eq!(
        set_status(&pool, user_id, task.id, TaskStatus::Todo)
            .await?
            .map(|task| task.status),
        Some(TaskStatus::Todo)
    );
    assert_eq!(
        set_status(&pool, user_id, task.id, TaskStatus::Canceled)
            .await?
            .map(|task| task.status),
        Some(TaskStatus::Canceled)
    );
    assert_eq!(
        set_status(&pool, user_id, task.id, TaskStatus::Backlog)
            .await?
            .map(|task| task.status),
        Some(TaskStatus::Backlog),
        "отменённую можно вернуть в работу"
    );

    // Частичное обновление тоже уважает машину: backlog → canceled можно,
    // а повторный переход в doing из backlog — нет, если статус уже canceled.
    let _ = set_status(&pool, user_id, task.id, TaskStatus::Canceled).await?;
    let err = update(
        &pool,
        user_id,
        task.id,
        &TaskPatch {
            status: Some(TaskStatus::Doing),
            ..TaskPatch::default()
        },
        60,
    )
    .await
    .expect_err("canceled → doing запрещён");
    assert!(matches!(
        err,
        TaskRepoError::Domain(DomainError::BadTransition { .. })
    ));
    Ok(())
}

#[tokio::test]
async fn delete_removes_task_once() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let user_id = user(&pool).await?;
    let task = insert(&pool, user_id, &task_with("Удалить меня"), 60).await?;

    assert!(delete(&pool, user_id, task.id).await?);
    assert!(
        !delete(&pool, user_id, task.id).await?,
        "повторное удаление — false"
    );
    assert!(get(&pool, user_id, task.id).await?.is_none());
    Ok(())
}

#[tokio::test]
async fn schema_check_backstops_are_visible() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let user_id = user(&pool).await?;

    // Обход домена напрямую в SQL: CHECK схемы обязан отклонить короткий
    // заголовок — это страховка на случай ошибки в валидации приложения.
    let direct = sqlx::query("INSERT INTO tasks (user_id, title) VALUES ($1, $2)")
        .bind(user_id)
        .bind("аб")
        .execute(&pool)
        .await;
    assert!(direct.is_err(), "CHECK (char_length(title) >= 3) работает");

    // И теги в схеме — TEXT[], а не строка: пустой массив пишется и читается.
    let empty_tags = insert(&pool, user_id, &task_with("Без тегов"), 60).await?;
    assert!(empty_tags.tags.is_empty());
    Ok(())
}
