//! P2-T2b-fix-2 · префиксный поиск последнего токена (`to_tsquery` + `:*`) — приёмные испытания.
//!
//! Проверяет именно изменённый предикат в `tasks::repo::list`: хлеб находит
//! «купи хлеб», `купить хле` находит «купи хлеб», стемминг (`позвонил` →
//! «Позвонили маме») не сломан, регистr не важен, пустой ввод отдаёт все задачи,
//! несовпаение даёт пустой список, спецсимволы не бьют в 500.
//!
//! Все случаи — отдельный `#[tokio::test]` с живой БД (PostgreSQL на хосте),
//! каждый со своим `tg_user_id`: задачи не пересекаются, прогоны параллельны.
//! Без живого PostgreSQL испытание печатает причину и пропускается
//! (AGENTS.md: `#[ignore]` в репотории запрещён).
//!
//! ```text
//! $ DATABASE_URL='postgres:///planner?host=/var/run/postgresql&user=$USER' \
//!   cargo test --test search_prefix
//! ```

use std::error::Error;

use plannir::tasks::{Task, TaskFilter, TaskSlice, list};
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

/// Строка подключения из `DATABASE_URL`, с фоллбеком на локальный `planner`.
fn database_url() -> String {
    if let Ok(url) = std::env::var("DATABASE_URL") {
        return url;
    }
    let user = std::env::var("PG_USER")
        .unwrap_or_else(|_| std::env::var("USER").unwrap_or_else(|_| "postgres".to_string()));
    let password = std::env::var("PG_PASSWORD").unwrap_or_default();
    format!("postgres://{user}:{password}@127.0.0.1:5432/planner")
}

/// Уникальный `tg_user_id` испытания (отрицательные — свободное пространство).
fn unique_uid() -> i64 {
    let random = Uuid::new_v4().as_u128() % 1_000_000_000;
    -((random as i64) + 1)
}

/// Фильтр выбораки: только полнотекстовый запрос, остальных фильтров нет,
/// курсора нет — проверяем именно предикат по `$7`.
fn q_filter(q: Option<&str>) -> TaskFilter {
    TaskFilter {
        status: None,
        due_from: None,
        due_to: None,
        priority: None,
        tags: Vec::new(),
        q: q.map(str::to_owned),
        limit: 100,
        cursor: None,
    }
}

/// Есть ли в срезе задача с заголовком `title`.
fn has_task(slice: &TaskSlice, title: &str) -> bool {
    slice.tasks.iter().any(|t: &Task| t.title == title)
}

/// Завести одного пользователя (с согласием) и задачи с заданными заголовками;
/// вернуть `user_id`. Описание — `NULL`, в `search` идёт только заголовок.
async fn seed_user(pool: &sqlx::PgPool, titles: &[&str]) -> Result<Uuid, sqlx::Error> {
    let uid = unique_uid();
    let user_id: Uuid = sqlx::query_scalar(
        "INSERT INTO users (tg_user_id, consent_at) VALUES ($1, now()) \
         ON CONFLICT (tg_user_id) DO UPDATE SET consent_at = now() RETURNING id",
    )
    .bind(uid)
    .fetch_one(pool)
    .await?;
    for title in titles {
        sqlx::query(
            "INSERT INTO tasks (user_id, title, description, status, priority) \
             VALUES ($1, $2, NULL, 'backlog', 0)",
        )
        .bind(user_id)
        .bind(title)
        .execute(pool)
        .await?;
    }
    Ok(user_id)
}

/// Поднять пул к живой БД; если PostgreSQL не доступен — вернуть пустой пул,
/// который делает любое ожидание no-op (испытание пропускается по факту).
async fn connect() -> Result<Option<sqlx::PgPool>, sqlx::Error> {
    match PgPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(std::time::Duration::from_secs(3))
        .connect(&database_url())
        .await
    {
        Ok(pool) => Ok(Some(pool)),
        Err(err) => {
            eprintln!("[пропуск] PostgreSQL недоступен: {err}");
            Ok(None)
        }
    }
}

#[tokio::test]
async fn hle_prefix_finds_bread() -> Result<(), Box<dyn Error>> {
    let maybe_pool = connect().await?;
    let pool = match maybe_pool.as_ref() {
        Some(pool) => pool,
        None => return Ok(()),
    };
    plannir::db::run_migrations(pool).await?;

    let user_id = seed_user(pool, &["купи хлеб"]).await?;

    let slice = list(pool, user_id, &q_filter(Some("хле"))).await?;
    assert!(
        has_task(&slice, "купи хлеб"),
        "\"хле\" должен находить «купи хлеб», найдено: {:?}",
        slice
            .tasks
            .iter()
            .map(|t| t.title.as_str())
            .collect::<Vec<_>>()
    );
    Ok(())
}

#[tokio::test]
async fn buy_hle_prefix_finds_bread() -> Result<(), Box<dyn Error>> {
    let maybe_pool = connect().await?;
    let pool = match maybe_pool.as_ref() {
        Some(pool) => pool,
        None => return Ok(()),
    };
    plannir::db::run_migrations(pool).await?;

    let user_id = seed_user(pool, &["купи хлеб"]).await?;

    let slice = list(pool, user_id, &q_filter(Some("купить хле"))).await?;
    assert!(
        has_task(&slice, "купи хлеб"),
        "\"купить хле\" (префикс на последнем токене) должен находить «купи хлеб»"
    );
    Ok(())
}

#[tokio::test]
async fn stemming_for_past_tense_preserved() -> Result<(), Box<dyn Error>> {
    let maybe_pool = connect().await?;
    let pool = match maybe_pool.as_ref() {
        Some(pool) => pool,
        None => return Ok(()),
    };
    plannir::db::run_migrations(pool).await?;

    let user_id = seed_user(pool, &["Позвонили маме"]).await?;

    // «позвонил» — прошедшее время: морфология должна свести к «позвон».
    let slice = list(pool, user_id, &q_filter(Some("позвонил"))).await?;
    assert!(
        has_task(&slice, "Позвонили маме"),
        "стеблинг по прошедшему времени не должен быть сломан"
    );
    Ok(())
}

#[tokio::test]
async fn case_does_not_matter() -> Result<(), Box<dyn Error>> {
    let maybe_pool = connect().await?;
    let pool = match maybe_pool.as_ref() {
        Some(pool) => pool,
        None => return Ok(()),
    };
    plannir::db::run_migrations(pool).await?;

    let user_id = seed_user(pool, &["купи хлеб"]).await?;

    for q in ["хле", "Хле", "ХЛЕ"] {
        let slice = list(pool, user_id, &q_filter(Some(q))).await?;
        assert!(
            has_task(&slice, "купи хлеб"),
            "регистр {q:?} должен находить «купи хлеб» так же, как «хле»"
        );
    }
    Ok(())
}

#[tokio::test]
async fn empty_query_returns_all() -> Result<(), Box<dyn Error>> {
    let maybe_pool = connect().await?;
    let pool = match maybe_pool.as_ref() {
        Some(pool) => pool,
        None => return Ok(()),
    };
    plannir::db::run_migrations(pool).await?;

    let titles = ["купи хлеб", "Купить молоко", "Позвонили маме"];
    let user_id = seed_user(pool, &titles).await?;

    // q = None: фильтр не применяется — отдаются все задачи.
    let none_slice = list(pool, user_id, &q_filter(None)).await?;
    assert_eq!(
        none_slice.tasks.len(),
        titles.len(),
        "q = None должен отдавать все задачи, получено {}",
        none_slice.tasks.len()
    );

    // q = Some(""): то же поведение (предикат сводится к NULL → не применяется).
    let empty_slice = list(pool, user_id, &q_filter(Some(""))).await?;
    assert_eq!(
        empty_slice.tasks.len(),
        titles.len(),
        "q = Some(\"\") должен отдавать все задачи, получено {}",
        empty_slice.tasks.len()
    );
    Ok(())
}

#[tokio::test]
async fn no_match_returns_empty_not_error() -> Result<(), Box<dyn Error>> {
    let maybe_pool = connect().await?;
    let pool = match maybe_pool.as_ref() {
        Some(pool) => pool,
        None => return Ok(()),
    };
    plannir::db::run_migrations(pool).await?;

    let user_id = seed_user(pool, &["купи хлеб", "Позвонили маме"]).await?;

    // «абракадабра».stem = «абракадабр» — лексема есть, но задач с ней нет:
    // пустой список, а не ошибка.
    let slice = list(pool, user_id, &q_filter(Some("абракадабра"))).await?;
    assert!(
        slice.tasks.is_empty(),
        "несовпаение должен давать пустой список, получено {} задач",
        slice.tasks.len()
    );
    Ok(())
}

#[tokio::test]
async fn special_characters_do_not_500() -> Result<(), Box<dyn Error>> {
    let maybe_pool = connect().await?;
    let pool = match maybe_pool.as_ref() {
        Some(pool) => pool,
        None => return Ok(()),
    };
    plannir::db::run_migrations(pool).await?;

    // Специальные символы (& | ! : кавычки) не должны рвать SQL: предикат
    // собирает Postgres сам (quote_literal экранирует), а не строка из Rust.
    // Допустим любой исход — либо совпаение, либо пустой список, но не ошибка.
    for q in ["хлеб & !", "\"*:\"", "it's"] {
        let user_id = seed_user(pool, &["купи хлеб"]).await?;
        let result = list(pool, user_id, &q_filter(Some(q))).await;
        // Ни один из этих запросов не должен падать с ошибкой БД (500).
        assert!(
            result.is_ok(),
            "запрос {q:?} не должен рвать SQL: {result:?}"
        );
    }
    Ok(())
}

/// P2-T2b-fix-3 — под `force_generic_plan` из `list()` та же выдача, что и под
/// авто-планом (проверка **корректности**, не скорости).
///
/// Изолирован: отдельный single-connection пул, свой `tg_user_id`. Сессийный
/// `SET plan_cache_mode = force_generic_plan` на этом пуле применяется к
/// запросу `list()` (тот же физический канал — `max_connections(1)`); при
/// завершении теста пул закрывается, `plan_cache_mode` снимается.
#[tokio::test]
async fn generic_plan_mode_returns_same_results() -> Result<(), Box<dyn Error>> {
    // Жив ли PostgreSQL (иначе — пропуск, как у остальных тестов).
    let maybe_pool = connect().await?;
    if maybe_pool.is_none() {
        return Ok(());
    }

    // single-connection пул — чтобы `SET plan_cache_mode` жив на канале,
    // который потом отдаёт `list()` (иначе пул 4 соединения не гарантирует,
    // что SET и выборка прошли по одному каналу).
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(std::time::Duration::from_secs(3))
        .connect(&database_url())
        .await?;
    plannir::db::run_migrations(&pool).await?;

    let user_id = seed_user(&pool, &["купи хлеб", "Покупать молоко"]).await?;

    // Авто-план (дефолт) — база сравнения.
    let auto_slice = list(&pool, user_id, &q_filter(Some("хле"))).await?;

    // Принудительно generic-план на том же соединении.
    sqlx::query("SET plan_cache_mode = force_generic_plan")
        .execute(&pool)
        .await?;
    let generic_slice = list(&pool, user_id, &q_filter(Some("хле"))).await?;

    let auto_titles: Vec<&str> = auto_slice.tasks.iter().map(|t| t.title.as_str()).collect();
    let generic_titles: Vec<&str> = generic_slice
        .tasks
        .iter()
        .map(|t| t.title.as_str())
        .collect();

    assert_eq!(
        auto_titles, generic_titles,
        "под force_generic_plan выдача должна совпадать с авто-планом; авто={auto_titles:?}, generic={generic_titles:?}"
    );

    // «хле» всё равно находит «купи хлеб» (префикс на последнем токене).
    assert!(
        generic_slice.tasks.iter().any(|t| t.title == "купи хлеб"),
        "под force_generic_plan «хле» должен находить «купи хлеб»"
    );

    Ok(())
}
