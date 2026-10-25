//! P2-T2b-fix-3 · sargable-предикат под `force_generic_plan` — проверка корректности.
//!
//! Именованные подготовленные запросы (`PREPARE`, только они подчиняются
//! `plan_cache_mode`) с новым предикатом `search @@ $N::tsquery`
//! выполняются под `SET plan_cache_mode = force_generic_plan`; испытания
//! утверждают, что выдача та же, что у приложения (`tasks::list`), и
//! совпадает по каждому кейсу поведенческого контракта
//! (`tests/search_prefix.rs`). Скорость generic-плана здесь не
//! проверяется — для него есть бенч на ≥100k задач в отчёте
//! `docs/tasks/t_2fb01ece.md`.
//!
//! Все испытания требуют живую БД (PostgreSQL на хосте) и пользуются
//! уникальным `tg_user_id`. При отсутствии живой PostgreSQL испытания
//! сообщают о причине и пропускаются (`#[ignore]` запрещён AGENTS.md).

use std::collections::BTreeSet;
use std::error::Error;

use plannir::tasks::{Task, TaskFilter, TaskSlice, list};
use sqlx::postgres::PgPoolOptions;
use sqlx::Row as _;
use uuid::Uuid;

fn database_url() -> String {
    std::env::var("DATABASE_URL").unwrap_or_else(|_| "postgres:///planner".into())
}

/// Уникальный `tg_user_id` на каждый ран: `tg_user_id` UNIQUE, повторный
/// запуск в одну и ту же базу не должен падать на конфликте.
fn unique_uid() -> i64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let start = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as u64)
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    (start % 1_000_000_000 + n) as i64
}

fn q_filter(q: Option<&str>) -> TaskFilter {
    TaskFilter {
        q: q.map(str::to_string),
        ..TaskFilter::default()
    }
}

fn title_set(tasks: &[Task]) -> BTreeSet<String> {
    tasks.iter().map(|t| t.title.clone()).collect()
}

/// Пользователь + его задачи; возвращает `user_id`.
async fn seed_user(pool: &sqlx::PgPool, titles: &[&str]) -> Result<Uuid, sqlx::Error> {
    let uid = unique_uid();
    let user_id: Uuid = sqlx::query_scalar(
        "INSERT INTO users (tg_user_id) VALUES ($1) RETURNING id",
    )
    .bind(uid)
    .fetch_one(pool)
    .await?;

    for (i, title) in titles.iter().enumerate() {
        sqlx::query("INSERT INTO tasks (user_id, title, due_at) VALUES ($1, $2, $3)")
            .bind(user_id)
            .bind(*title)
            .bind(chrono::Utc::now() + chrono::Duration::hours((i as i64) + 1))
            .execute(pool)
            .await?;
    }
    Ok(user_id)
}

/// Та же формула конвейера tsquery, что в `tasks::repo::search_tsquery`
/// (P2-T2b-fix-3): `to_tsvector` → лексемы → `to_tsquery` с префиксом на
/// последней лексеме. `None` — лексем нет: FTS-фильтр не применяется.
async fn pipeline_tsquery(
    pool: &sqlx::PgPool,
    q: Option<&str>,
) -> Result<Option<String>, sqlx::Error> {
    let Some(q) = q else {
        return Ok(None);
    };
    if q.trim().is_empty() {
        return Ok(None);
    }
    let row = sqlx::query(
        "SELECT (SELECT to_tsquery('russian', string_agg(quote_literal(lexeme) || \
                 CASE WHEN rn = cnt THEN ':*' ELSE '' END, ' & ' ORDER BY rn)) \
          FROM (SELECT lexeme, row_number() OVER () AS rn, \
                       count(*) OVER () AS cnt \
                FROM unnest(to_tsvector('russian', $1))) t)::text",
    )
    .bind(q)
    .fetch_one(pool)
    .await?;
    row.try_get::<Option<String>, _>(0)
}

/// Именованные `PREPARE` — единственный путь, через который
/// `plan_cache_mode` действует на планы.
const PREPARE_WITH_FTS: &str =
    "PREPARE gsearch(uuid, text) AS SELECT title FROM tasks WHERE user_id = $1 AND search @@ $2::tsquery";
const PREPARE_NO_FTS: &str =
    "PREPARE gsearch(uuid) AS SELECT title FROM tasks WHERE user_id = $1";

/// Прогон sargable-предиката под `force_generic_plan` и возврат
/// множества выданных заголовков.
async fn generic_titles(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    q: Option<&str>,
) -> Result<BTreeSet<String>, sqlx::Error> {
    let tsquery = pipeline_tsquery(pool, q).await?;

    let mut conn = pool.acquire().await?;
    sqlx::query("SET plan_cache_mode = force_generic_plan")
        .execute(&mut *conn)
        .await?;
    if tsquery.is_some() {
        sqlx::query(PREPARE_WITH_FTS).execute(&mut *conn).await?;
    } else {
        sqlx::query(PREPARE_NO_FTS).execute(&mut *conn).await?;
    }

    let rows = if let Some(tsquery) = &tsquery {
        sqlx::query("EXECUTE gsearch($1, $2)")
            .bind(user_id)
            .bind(tsquery)
            .fetch_all(&mut *conn)
            .await?
    } else {
        sqlx::query("EXECUTE gsearch($1)")
            .bind(user_id)
            .fetch_all(&mut *conn)
            .await?
    };

    // Гигиена пула: режим и подготовленный запрос не должны остаться
    // на общем соединении.
    sqlx::query("RESET plan_cache_mode").execute(&mut *conn).await?;
    sqlx::query("DEALLOCATE gsearch").execute(&mut *conn).await?;

    Ok(rows
        .iter()
        .map(|r| r.try_get::<String, _>(0))
        .collect::<Result<BTreeSet<String>, _>>()?)
}

/// Поднять пул к живой БД; если PostgreSQL не доступен — `None`
/// (испытание пропускается, `#[ignore]` запрещён AGENTS.md).
async fn connect() -> Option<sqlx::PgPool> {
    match PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(std::time::Duration::from_secs(3))
        .connect(&database_url())
        .await
    {
        Ok(pool) => Some(pool),
        Err(e) => {
            eprintln!("search_generic_plan: пропуск (нет PostgreSQL): {e}");
            None
        }
    }
}

/// Префиксный запрос: выдача generic-плана == выдача приложения ==
/// ожидаемая задача.
#[tokio::test]
async fn generic_plan_prefix_output_matches_app() -> Result<(), Box<dyn Error>> {
    let pool = match connect().await {
        Some(p) => p,
        None => return Ok(()),
    };
    let uid = seed_user(&pool, &["купи хлеб", "Позвонили маме", "Купить молоко"]).await?;

    let app: TaskSlice = list(&pool, uid, &q_filter(Some("хле"))).await?;
    let generic_t = generic_titles(&pool, uid, Some("хле")).await?;

    assert!(
        app.tasks.iter().any(|t| t.title == "купи хлеб"),
        "приложение: префикс 'хле' должен найти 'купи хлеб'"
    );
    assert_eq!(
        title_set(&app.tasks),
        generic_t,
        "generic-план (force_generic_plan) выдаёт другое множество, чем приложение"
    );
    Ok(())
}

/// Пустой запрос: и при generic-плане, и в приложении — все задачи.
#[tokio::test]
async fn generic_plan_empty_query_returns_all() -> Result<(), Box<dyn Error>> {
    let pool = match connect().await {
        Some(p) => p,
        None => return Ok(()),
    };
    let uid = seed_user(&pool, &["купить хлеб", "созвониться", "созвониться 2"]).await?;

    let app = list(&pool, uid, &q_filter(None)).await?;
    let generic_t = generic_titles(&pool, uid, None).await?;

    assert_eq!(app.tasks.len(), 3, "пустой q → все задачи пользователя");
    assert_eq!(
        title_set(&app.tasks),
        generic_t,
        "generic-план при пустом q отдаёт не все задачи"
    );
    Ok(())
}

/// Нет совпадений → пусто (и там, и там).
#[tokio::test]
async fn generic_plan_no_match_empty() -> Result<(), Box<dyn Error>> {
    let pool = match connect().await {
        Some(p) => p,
        None => return Ok(()),
    };
    let uid = seed_user(&pool, &["купить хлеб"]).await?;

    let app = list(&pool, uid, &q_filter(Some("абракадабра"))).await?;
    let generic_t = generic_titles(&pool, uid, Some("абракадабра")).await?;

    assert!(app.tasks.is_empty(), "нет совпадений → пусто");
    assert!(generic_t.is_empty(), "generic-план: нет совпадений → пусто");
    Ok(())
}

/// Спецсимволы: запрос не падает ни при generic-плане, ни в приложении.
#[tokio::test]
async fn generic_plan_special_characters_do_not_fail() -> Result<(), Box<dyn Error>> {
    let pool = match connect().await {
        Some(p) => p,
        None => return Ok(()),
    };
    let uid = seed_user(&pool, &["купи хлеб", "it's ok"]).await?;

    for q in ["хлеб & !", "\"*:", "it's"] {
        let app = list(&pool, uid, &q_filter(Some(q))).await?;
        let generic_t = generic_titles(&pool, uid, Some(q)).await?;
        assert_eq!(
            title_set(&app.tasks),
            generic_t,
            "q = {q:?}: расхождение между приложением и generic-планом"
        );
    }
    Ok(())
}
