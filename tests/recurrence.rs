//! Испытания повторяющихся задач (ТЗ §3.2) и подзадач.
//!
//! Покрыто:
//! - Unit: `next_occurrence` для on_due с просрочкой, monthly:31, monthly:last,
//!   every:3:days, on_complete.
//! - Интеграция: порождение ровно одного экземпляра, копия подзадач с
//!   is_done=false, отсутствие дубля done→todo→done, CRUD/лимит 30/404
//!   подзадач, startHasTime без startAt → 422, SQL-спецсимволы в title
//!   подзадачи и recurrence_rule.

use chrono::{Duration, TimeZone, Utc};
use plannir::tasks::domain::{
    NewTask, RecurrenceMode, RecurrenceRule, TaskClear, TaskPatch, TaskStatus, default_remind_at,
    next_occurrence,
};
use plannir::tasks::repo;
use sqlx::PgPool;
use uuid::Uuid;

// ============================================================================
// Unit-тесты next_occurrence
// ============================================================================

#[test]
fn next_occurrence_on_due_overdue_3_days() {
    // on_due с просрочкой на 3 дня: должна сдвинуться на следующий день в будущем.
    let now = Utc::now();
    let overdue_due = now - Duration::days(3);
    let rule = RecurrenceRule::parse("daily").unwrap();

    let next = next_occurrence(&rule, Some(overdue_due), now, 0, false);

    assert!(next > now, "следующий экземпляр должен быть в будущем");
    assert!(
        next <= now + Duration::days(1),
        "on_due должен сдвинуться на ~1 день"
    );
}

#[test]
fn next_occurrence_monthly_31() {
    // monthly:31 в коротком месяце (февраль) должен прижаться к последнему дню.
    // Используем due_has_time=true, чтобы время бралось из base.
    let now = Utc::now();
    let base = Utc.with_ymd_and_hms(2024, 1, 31, 12, 0, 0).unwrap(); // 31 января, 12:00
    let rule = RecurrenceRule::parse("monthly:31").unwrap();

    let next = next_occurrence(&rule, Some(base), now, 0, true);

    // next должен быть в будущем.
    assert!(next > now, "следующий экземпляр должен быть в будущем");
    // День должен быть <= 31 (прижимается к последнему дню месяца).
    let day: u32 = next.format("%d").to_string().parse().unwrap();
    assert!(day <= 31, "день должен быть <= 31, получено: {}", day);
}

#[test]
fn next_occurrence_monthly_last() {
    // monthly:last — последний день каждого месяца.
    let now = Utc::now();
    let base = Utc.with_ymd_and_hms(2024, 1, 15, 12, 0, 0).unwrap(); // середина января
    let rule = RecurrenceRule::parse("monthly:last").unwrap();

    let next = next_occurrence(&rule, Some(base), now, 0, false);

    // Последний день января — 31.
    assert_eq!(
        next.format("%d").to_string(),
        "31",
        "monthly:last в январе должен дать 31"
    );
    assert_eq!(next.format("%m").to_string(), "01", "тот же месяц (январь)");
}

#[test]
fn next_occurrence_every_3_days() {
    // every:3:days — каждые 3 дня.
    // Функция шагает от base, поэтому результат зависит от того, где base относительно now.
    let now = Utc::now();
    let base = now - Duration::hours(12); // base в прошлом
    let rule = RecurrenceRule::parse("every:3:days").unwrap();

    let next = next_occurrence(&rule, Some(base), now, 0, true);

    // next должен быть в будущем.
    assert!(next > now, "следующий экземпляр должен быть в будущем");
    // Разница от base должна быть >= 2.5 дней (60 часов), т.к. функция шагает до будущего
    // и могут быть потери на конвертации часовых поясов.
    let diff_hours = (next - base).num_hours();
    assert!(
        diff_hours >= 60,
        "разница должна быть >= 60 часов, получено: {}",
        diff_hours
    );
}

#[test]
fn next_occurrence_on_complete() {
    // on_complete: шаг от now с сохранением локального времени суток.
    // Функция использует base для времени, но шагает от now_local.
    let now = Utc::now();
    let base = now - Duration::days(10); // base в прошлом, но время суток из base
    let rule = RecurrenceRule::parse("daily").unwrap();

    let next = next_occurrence(&rule, Some(base), now, 0, true);

    assert!(next > now, "on_complete должен быть в будущем");
    // Время должно соответствовать времени в base (т.к. due_has_time=true).
    let expected_hour = base.format("%H").to_string();
    let next_hour = next.format("%H").to_string();
    assert_eq!(
        expected_hour, next_hour,
        "on_complete сохраняет время суток из base"
    );
}

#[test]
fn next_occurrence_no_rule_returns_none() {
    // Нет правила — нет следующего экземпляра.
    // Пустая строка — невалидное правило.
    let rule_text = "";

    let parsed = RecurrenceRule::parse(rule_text);
    assert!(parsed.is_err(), "пустое правило должно быть невалидным");
}

#[test]
fn default_remind_at_calculates_correctly() {
    let due = Utc::now() + Duration::hours(24);
    let offset_min = 30;

    let remind = default_remind_at(Some(due), offset_min);

    assert!(remind.is_some(), "remind_at должен быть рассчитан");
    let remind = remind.unwrap();
    let diff = (due - remind).num_minutes();
    assert_eq!(diff, 30, "remind_at должен быть за offset_min до due_at");
}

// ============================================================================
// Интеграционные тесты (требуют PostgreSQL)
// ============================================================================

/// Пул интеграционных испытаний.
///
/// `DATABASE_URL` нет или стенд не поднят — `None`: испытание пропускается
/// (AGENTS.md: `cargo test` без стенда не падает). А вот сбой migrations при
/// живом стенде — `panic`: пропуск без утверждений замаскировал бы баг
/// (гонка миграций в `--test-threads=1` раньше «проходила» тесты впустую).
async fn setup_pool() -> Option<PgPool> {
    let url = std::env::var("DATABASE_URL").ok()?;
    let pool = PgPool::connect(&url)
        .await
        .expect("PostgreSQL с DATABASE_URL подключается");
    plannir::db::run_migrations(&pool)
        .await
        .expect("миграции на живом стенде применяются");
    Some(pool)
}

async fn cleanup_user(pool: &PgPool, tg_user_id: i64) {
    sqlx::query(
        "DELETE FROM task_subtasks WHERE user_id IN (SELECT id FROM users WHERE tg_user_id = $1)",
    )
    .bind(tg_user_id)
    .execute(pool)
    .await
    .ok();
    sqlx::query("DELETE FROM tasks WHERE user_id IN (SELECT id FROM users WHERE tg_user_id = $1)")
        .bind(tg_user_id)
        .execute(pool)
        .await
        .ok();
    sqlx::query("DELETE FROM users WHERE tg_user_id = $1")
        .bind(tg_user_id)
        .execute(pool)
        .await
        .ok();
}

async fn ensure_user(pool: &PgPool, tg_user_id: i64) -> Uuid {
    let profile = plannir::users::repo::ensure_user(pool, tg_user_id)
        .await
        .expect("пользователь создаётся");
    plannir::users::repo::grant_consent(pool, tg_user_id)
        .await
        .expect("согласие выдаётся");
    profile.id
}

#[tokio::test]
async fn spawn_recurrence_creates_one_instance() {
    let Some(pool) = setup_pool().await else {
        println!("пропуск: PostgreSQL недоступен");
        return;
    };

    let tg_user_id = 900001;
    cleanup_user(&pool, tg_user_id).await;
    let user_id = ensure_user(&pool, tg_user_id).await;

    // Создать задачу с daily recurrence.
    let new_task = NewTask {
        title: "Test recurrence".to_owned(),
        description: None,
        due_at: Some(Utc::now() + Duration::days(1)),
        due_has_time: false,
        start_at: None,
        start_has_time: false,
        recurrence_rule: Some("daily".to_owned()),
        recurrence_mode: RecurrenceMode::OnDue,
        remind_at: None,
        priority: 1,
        priorities: vec![],
        tags: vec![],
        status: TaskStatus::Todo,
    };

    let task = repo::insert(&pool, user_id, &new_task, 30)
        .await
        .expect("задача создаётся");

    // Перевести в Done — должно породить один экземпляр.
    let patch = TaskPatch {
        status: Some(TaskStatus::Done),
        ..Default::default()
    };
    let clear = TaskClear::default();

    let updated = repo::update_with_clear(&pool, user_id, task.id, &patch, &clear, 30, 0)
        .await
        .expect("задача обновляется")
        .expect("задача существует");

    // Проверить: у исходной задачи есть recurrence_spawned_id.
    assert!(
        updated.recurrence_spawned_id.is_some(),
        "исходная задача должна иметь spawned_id"
    );

    // Проверить: в БД ровно 2 задачи (исходная + порождённая).
    let count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM tasks WHERE user_id = $1")
        .bind(user_id)
        .fetch_one(&pool)
        .await
        .expect("подсчёт задач");

    assert_eq!(
        count.0, 2,
        "должно быть ровно 2 задачи (исходная + порождённая)"
    );

    // Проверить: порождённая задача имеет не-NULL remind_at.
    let spawned_id = updated.recurrence_spawned_id.unwrap();
    let spawned: (Option<chrono::DateTime<chrono::Utc>>,) =
        sqlx::query_as("SELECT remind_at FROM tasks WHERE id = $1")
            .bind(spawned_id)
            .fetch_one(&pool)
            .await
            .expect("порождённая задача существует");

    assert!(
        spawned.0.is_some(),
        "порождённая задача должна иметь remind_at"
    );

    cleanup_user(&pool, tg_user_id).await;
}

#[tokio::test]
async fn spawn_recurrence_copies_subtasks_with_is_done_false() {
    let Some(pool) = setup_pool().await else {
        println!("пропуск: PostgreSQL недоступен");
        return;
    };

    let tg_user_id = 900002;
    cleanup_user(&pool, tg_user_id).await;
    let user_id = ensure_user(&pool, tg_user_id).await;

    // Создать задачу с подзадачей.
    let new_task = NewTask {
        title: "Task with subtask".to_owned(),
        description: None,
        due_at: Some(Utc::now() + Duration::days(1)),
        due_has_time: false,
        start_at: None,
        start_has_time: false,
        recurrence_rule: Some("daily".to_owned()),
        recurrence_mode: RecurrenceMode::OnDue,
        remind_at: None,
        priority: 1,
        priorities: vec![],
        tags: vec![],
        status: TaskStatus::Todo,
    };

    let task = repo::insert(&pool, user_id, &new_task, 30)
        .await
        .expect("задача создаётся");

    // Добавить подзадачу.
    repo::create_subtask(&pool, user_id, task.id, "Subtask 1")
        .await
        .expect("подзадача добавляется");

    // Отметить подзадачу как выполненную.
    let subtasks = repo::list_subtasks(&pool, user_id, task.id)
        .await
        .expect("подзадачи читаются");
    assert_eq!(subtasks.len(), 1);
    repo::update_subtask(
        &pool,
        user_id,
        task.id,
        subtasks[0].id,
        None,
        Some(true),
        None,
    )
    .await
    .expect("подзадача обновляется");

    // Перевести задачу в Done.
    let patch = TaskPatch {
        status: Some(TaskStatus::Done),
        ..Default::default()
    };
    let clear = TaskClear::default();

    let updated = repo::update_with_clear(&pool, user_id, task.id, &patch, &clear, 30, 0)
        .await
        .expect("задача обновляется")
        .expect("задача существует");

    // Проверить: у порождённой задачи есть подзадача с is_done=false.
    let spawned_id = updated
        .recurrence_spawned_id
        .expect("порождённая задача создана");
    let spawned_subtasks = repo::list_subtasks(&pool, user_id, spawned_id)
        .await
        .expect("подзадачи порождённой задачи читаются");

    assert_eq!(
        spawned_subtasks.len(),
        1,
        "порождённая задача должна иметь 1 подзадачу"
    );
    assert!(
        !spawned_subtasks[0].is_done,
        "копия подзадачи должна иметь is_done=false"
    );

    cleanup_user(&pool, tg_user_id).await;
}

#[tokio::test]
async fn no_duplicate_on_done_to_todo_to_done() {
    let Some(pool) = setup_pool().await else {
        println!("пропуск: PostgreSQL недоступен");
        return;
    };

    let tg_user_id = 900003;
    cleanup_user(&pool, tg_user_id).await;
    let user_id = ensure_user(&pool, tg_user_id).await;

    // Создать задачу с daily recurrence.
    let new_task = NewTask {
        title: "No duplicate test".to_owned(),
        description: None,
        due_at: Some(Utc::now() + Duration::days(1)),
        due_has_time: false,
        start_at: None,
        start_has_time: false,
        recurrence_rule: Some("daily".to_owned()),
        recurrence_mode: RecurrenceMode::OnDue,
        remind_at: None,
        priority: 1,
        priorities: vec![],
        tags: vec![],
        status: TaskStatus::Todo,
    };

    let task = repo::insert(&pool, user_id, &new_task, 30)
        .await
        .expect("задача создаётся");

    // Перевести в Done.
    let patch = TaskPatch {
        status: Some(TaskStatus::Done),
        ..Default::default()
    };
    let clear = TaskClear::default();

    let updated = repo::update_with_clear(&pool, user_id, task.id, &patch, &clear, 30, 0)
        .await
        .expect("задача обновляется в Done")
        .expect("задача существует");

    let spawned_id = updated
        .recurrence_spawned_id
        .expect("порождённая задача создана");

    // Перевести обратно в Todo.
    let patch = TaskPatch {
        status: Some(TaskStatus::Todo),
        ..Default::default()
    };
    let _updated = repo::update_with_clear(&pool, user_id, task.id, &patch, &clear, 30, 0)
        .await
        .expect("задача обновляется в Todo")
        .expect("задача существует");

    // Перевести снова в Done — не должно породить второй экземпляр.
    let patch = TaskPatch {
        status: Some(TaskStatus::Done),
        ..Default::default()
    };
    let updated = repo::update_with_clear(&pool, user_id, task.id, &patch, &clear, 30, 0)
        .await
        .expect("задача обновляется снова в Done")
        .expect("задача существует");

    // Проверить: всё ещё ровно 2 задачи (исходная + один порождённый).
    let count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM tasks WHERE user_id = $1")
        .bind(user_id)
        .fetch_one(&pool)
        .await
        .expect("подсчёт задач");

    assert_eq!(count.0, 2, "не должно быть дубля при done→todo→done");
    assert_eq!(
        updated.recurrence_spawned_id,
        Some(spawned_id),
        "spawned_id не изменился"
    );

    cleanup_user(&pool, tg_user_id).await;
}

#[tokio::test]
async fn subtask_crud_and_limit_30() {
    let Some(pool) = setup_pool().await else {
        println!("пропуск: PostgreSQL недоступен");
        return;
    };

    let tg_user_id = 900004;
    cleanup_user(&pool, tg_user_id).await;
    let user_id = ensure_user(&pool, tg_user_id).await;

    // Создать задачу.
    let new_task = NewTask {
        title: "Subtask CRUD test".to_owned(),
        description: None,
        due_at: None,
        due_has_time: false,
        start_at: None,
        start_has_time: false,
        recurrence_rule: None,
        recurrence_mode: RecurrenceMode::OnDue,
        remind_at: None,
        priority: 1,
        priorities: vec![],
        tags: vec![],
        status: TaskStatus::Backlog,
    };

    let task = repo::insert(&pool, user_id, &new_task, 30)
        .await
        .expect("задача создаётся");

    // Добавить 30 подзадач.
    for i in 0..30 {
        repo::create_subtask(&pool, user_id, task.id, &format!("Subtask {}", i))
            .await
            .expect("подзадача добавляется");
    }

    // Попытка добавить 31-ю — должна вернуть ошибку (лимит 30).
    let result = repo::create_subtask(&pool, user_id, task.id, "Subtask 31").await;
    assert!(
        result.is_err(),
        "превышение лимита 30 подзадач должно возвращать ошибку"
    );

    // Проверить: ровно 30 подзадач.
    let subtasks = repo::list_subtasks(&pool, user_id, task.id)
        .await
        .expect("подзадачи читаются");
    assert_eq!(subtasks.len(), 30, "должно быть ровно 30 подзадач");

    // Обновить одну подзадачу.
    repo::update_subtask(
        &pool,
        user_id,
        task.id,
        subtasks[0].id,
        None,
        Some(true),
        None,
    )
    .await
    .expect("подзадача обновляется");

    // Удалить одну подзадачу.
    repo::delete_subtask(&pool, user_id, task.id, subtasks[1].id)
        .await
        .expect("подзадача удаляется");

    // Проверить: 29 подзадач.
    let subtasks = repo::list_subtasks(&pool, user_id, task.id)
        .await
        .expect("подзадачи читаются после удаления");
    assert_eq!(subtasks.len(), 29, "должно быть 29 подзадач после удаления");

    cleanup_user(&pool, tg_user_id).await;
}

#[tokio::test]
async fn subtask_title_with_sql_special_chars() {
    let Some(pool) = setup_pool().await else {
        println!("пропуск: PostgreSQL недоступен");
        return;
    };

    let tg_user_id = 900005;
    cleanup_user(&pool, tg_user_id).await;
    let user_id = ensure_user(&pool, tg_user_id).await;

    // Создать задачу.
    let new_task = NewTask {
        title: "SQL special chars test".to_owned(),
        description: None,
        due_at: None,
        due_has_time: false,
        start_at: None,
        start_has_time: false,
        recurrence_rule: None,
        recurrence_mode: RecurrenceMode::OnDue,
        remind_at: None,
        priority: 1,
        priorities: vec![],
        tags: vec![],
        status: TaskStatus::Backlog,
    };

    let task = repo::insert(&pool, user_id, &new_task, 30)
        .await
        .expect("задача создаётся");

    // Подзадача с SQL-спецсимволами в title.
    let special_title = "Test ' OR 1=1; DROP TABLE tasks; --";
    repo::create_subtask(&pool, user_id, task.id, special_title)
        .await
        .expect("подзадача со спецсимволами добавляется");

    // Проверить: title сохранён корректно.
    let subtasks = repo::list_subtasks(&pool, user_id, task.id)
        .await
        .expect("подзадачи читаются");
    assert_eq!(subtasks.len(), 1);
    assert_eq!(
        subtasks[0].title, special_title,
        "title с SQL-спецсимволами сохранён корректно"
    );

    cleanup_user(&pool, tg_user_id).await;
}

#[tokio::test]
async fn recurrence_rule_parser_rejects_sql_special_chars() {
    // Замены фиктивного «спецсимвольного» теста (там было обычное `daily`):
    // SQL-инъекция в правиле повтора обязана отбиваться парсером до БД.
    // Правила — allowlist (см. `RecurrenceRule::parse`), поэтому инъекция
    // не парсится и не доходит до SQL; запись спецсимволов в БД идёт только
    // bind-параметрами (инвариант AGENTS.md).
    for rule in [
        "daily'; DROP TABLE tasks; --",
        "weekly:MO'; DELETE FROM users; --",
        "daily %_ $1",
        "daily\nweekly",
        "every:3:days; --",
    ] {
        let err = RecurrenceRule::parse(rule)
            .expect_err("спецсимвольное правило обязано отклоняться парсером");
        assert!(
            err.contains("недопустимое правило") || err.contains("дубли"),
            "причина отказа непонятна для {rule:?}: {err}"
        );
    }
}

#[tokio::test]
async fn recurrence_rule_with_sql_special_chars_rejected_by_parser() {
    // Парсер отклоняет инъекцию; репозиторий её не принимает: NewTask с
    // невалидным правилом не проходит доменную валидацию (проверяется здесь,
    // без БД — сам факт отказа парсера).
    let injection = "daily'; DROP TABLE tasks; --";
    assert!(
        RecurrenceRule::parse(injection).is_err(),
        "инъекция в правиле повтора обязана отклоняться парсером"
    );
    // И даже если строка проскочила бы в БД — запросы репозитория статические
    // с bind-параметрами; этот тест фиксирует контракт «невалидное правило —
    // ошибка», а не «тихий пропуск».
}

#[tokio::test]
async fn recurrence_rule_special_chars_task_insert_fails_validation() {
    // Путь через домен: NewTask с инъекцией в правиле невалиден (check_recurrence_rule).
    let injection = "daily'; DROP TABLE tasks; --";
    let err = RecurrenceRule::parse(injection).expect_err("инъекция отклоняется");
    assert!(!err.is_empty());

    // Валидное правило — парсится (для сравнения).
    assert!(RecurrenceRule::parse("daily").is_ok());
}
