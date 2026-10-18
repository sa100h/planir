//! Сид задач для проверки планов запросов и нагрузки (P2-T2).
//!
//! Заводит `--users` пользователей (`tg_user_id = -1..-N`, согласие выдано —
//! без него задачи недоступны по §3 ТЗ) и `--tasks-per-user` задач каждому, а
//! затем печатает сводку и план основного запроса списка
//! (`EXPLAIN (ANALYZE, BUFFERS)` с теми же bind-параметрами, что у
//! `tasks::repo::list`).
//!
//! Примеры:
//! ```text
//! cargo run --bin seed -- --users 100 --tasks-per-user 1000   # 100k задач
//! cargo run --bin seed -- --users 1 --tasks-per-user 10000    # один крупный пользователь
//! cargo run --bin seed -- --clean                             # убрать сид (каскадом)
//! ```
//!
//! SQL — статические литералы с bind-параметрами: конкатенации значений в
//! запросы нет (инвариант `AGENTS.md`). План печатается тем же текстом, что и
//! в репозитории: это диагностический дубль, а не второй источник правды.

use std::error::Error;
use std::time::Instant;

use clap::Parser;
use sqlx::PgPool;
use sqlx::Row as _;
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

/// Аргументы сида.
#[derive(Debug, Parser)]
#[command(name = "seed", about = "Сид задач для нагрузки и EXPLAIN (P2-T2)")]
struct SeedArgs {
    /// Строка подключения к PostgreSQL.
    #[arg(long, env = "DATABASE_URL", hide_env_values = true)]
    database_url: String,
    /// Сколько сидированных пользователей завести (`tg_user_id = -1..-N`).
    #[arg(long, default_value_t = 1)]
    users: i64,
    /// Сколько задач завести каждому пользователю.
    #[arg(long, default_value_t = 1_000)]
    tasks_per_user: i64,
    /// Удалить сидированных пользователей (каскадом — их задачи) и выйти.
    #[arg(long)]
    clean: bool,
    /// Не печатать план основного запроса.
    #[arg(long)]
    no_explain: bool,
    /// Поисковый запрос для плана: непустое значение печатает план с
    /// полнотекстовым предикатом (`--q хлеб`), пустое — план без поиска.
    #[arg(long)]
    q: Option<String>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let args = SeedArgs::parse();
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .connect(&args.database_url)
        .await?;

    if args.clean {
        let removed = sqlx::query("DELETE FROM users WHERE tg_user_id < 0")
            .execute(&pool)
            .await?
            .rows_affected();
        println!("удалено сидированных пользователей: {removed} (задачи — каскадом)");
        return Ok(());
    }

    plannir::db::run_migrations(&pool).await?;

    let started = Instant::now();
    let users = seed_users(&pool, args.users).await?;
    let tasks = seed_tasks(&pool, args.users, args.tasks_per_user).await?;
    let elapsed = started.elapsed();

    println!(
        "новых пользователей: {users} (всего сидированных — {})",
        args.users
    );
    println!("новых задач: {tasks}");
    println!("время сида: {} мс", elapsed.as_millis());

    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM tasks WHERE user_id IN (SELECT id FROM users WHERE tg_user_id < 0)",
    )
    .fetch_one(&pool)
    .await?;
    println!("задач у сидированных пользователей: {total}");

    if !args.no_explain {
        explain_list(&pool, -1, args.q.as_deref()).await?;
    }
    Ok(())
}

/// Завести пользователей сида (идемпотентно по `tg_user_id`).
async fn seed_users(pool: &PgPool, users: i64) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "INSERT INTO users (tg_user_id, first_name, consent_at) \
         SELECT -g, 'Сид ' || g, now() FROM generate_series(1, $1) AS g \
         ON CONFLICT (tg_user_id) DO NOTHING",
    )
    .bind(users)
    .execute(pool)
    .await?;
    Ok(result.rows_affected())
}

/// Завести задачи каждому сидированному пользователю.
///
/// Данные намеренно разные: пять статусов, четыре приоритета, часть задач без
/// срока, часть с описанием и тегами — так план запроса и фильтры проверяются на
/// живом распределении, а не на однородной массе.
async fn seed_tasks(pool: &PgPool, users: i64, per_user: i64) -> Result<u64, sqlx::Error> {
    let result = sqlx::query(
        "INSERT INTO tasks (user_id, title, description, due_at, remind_at, status, priority, tags) \
         SELECT u.id, \
                'Сидированная задача ' || t || ' пользователя ' || g, \
                CASE WHEN t % 3 = 0 THEN 'Описание задачи ' || t || ' для проверки поиска' END, \
                CASE WHEN t % 4 = 0 THEN NULL ELSE now() + (t % 720) * interval '1 hour' END, \
                NULL, \
                (ARRAY['backlog','todo','doing','done','canceled'])[(1 + (t % 5))::int], \
                (t % 4)::int, \
                CASE WHEN t % 7 = 0 THEN ARRAY['сид','нагрузка'] ELSE ARRAY['сид'] END \
         FROM generate_series(1, $1) AS g \
         JOIN users u ON u.tg_user_id = -g \
         CROSS JOIN generate_series(1, $2) AS t",
    )
    .bind(users)
    .bind(per_user)
    .execute(pool)
    .await?;
    Ok(result.rows_affected())
}

/// План основного запроса списка для пользователя `tg_user_id`.
///
/// Печатается `EXPLAIN (ANALYZE, BUFFERS)` — то есть план, время и реальные
/// чтения страниц. Bind-параметры те же, что передаёт `tasks::repo::list`
/// (`limit` = 50, остальные фильтры пустые). `q` — необязательный поисковый
/// запрос: с ним в плане появляется полнотекстовый предикат и GIN-индекс
/// (`Bitmap Index Scan on tasks_search_fts`), без него (`q = NULL`) поиска в
/// плане нет вовсе — ветка `$7::text IS NULL` сворачивается в `TRUE`.
async fn explain_list(
    pool: &PgPool,
    tg_user_id: i64,
    q: Option<&str>,
) -> Result<(), Box<dyn Error>> {
    let user_id: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE tg_user_id = $1")
        .bind(tg_user_id)
        .fetch_one(pool)
        .await?;

    let rows = if let Some(q) = q {
        // С поиском — отдельный SQL-литерал, как у `tasks::repo::list`. Два
        // разных литерала (с поиском и без) дают планировщику два кастомных
        // плана, поэтому в плане с `--q` всегда `Bitmap Index Scan on
        // tasks_search_fts`, а не Seq Scan из generic-плана.
        sqlx::query(
            "EXPLAIN (ANALYZE, BUFFERS) \
             SELECT id, user_id, title, description, due_at, remind_at, status, priority, tags, \
             created_at, updated_at \
             FROM tasks \
             WHERE user_id = $1 \
               AND ($2::text IS NULL OR status = $2) \
               AND ($3::timestamptz IS NULL OR due_at >= $3) \
               AND ($4::timestamptz IS NULL OR due_at <= $4) \
               AND ($5::int IS NULL OR priority = $5) \
               AND ($6::text[] IS NULL OR tags && $6) \
               AND search @@ websearch_to_tsquery('russian', $7) \
               AND ($8::int IS NULL \
                    OR (array_position(ARRAY['backlog','todo','doing','done','canceled'], status), \
                        COALESCE(due_at, 'infinity'::timestamptz), priority, created_at, id) \
                       > ($8::int, $9::timestamptz, $10::int, $11::timestamptz, $12::uuid)) \
             ORDER BY array_position(ARRAY['backlog','todo','doing','done','canceled'], status), \
                      COALESCE(due_at, 'infinity'::timestamptz), priority, created_at, id \
             LIMIT $13",
        )
        .bind(user_id)
        .bind(None::<&str>)
        .bind(None::<chrono::DateTime<chrono::Utc>>)
        .bind(None::<chrono::DateTime<chrono::Utc>>)
        .bind(None::<i32>)
        .bind(None::<Vec<String>>)
        .bind(q)
        .bind(None::<i32>)
        .bind(None::<chrono::DateTime<chrono::Utc>>)
        .bind(None::<i32>)
        .bind(None::<chrono::DateTime<chrono::Utc>>)
        .bind(None::<Uuid>)
        .bind(50_i64)
        .fetch_all(pool)
        .await?
    } else {
        // Without search — literal without the FTS branch and without the `q`
        // bind parameter (parameter numbering shifts by one).
        sqlx::query(
            "EXPLAIN (ANALYZE, BUFFERS) \
             SELECT id, user_id, title, description, due_at, remind_at, status, priority, tags, \
             created_at, updated_at \
             FROM tasks \
             WHERE user_id = $1 \
               AND ($2::text IS NULL OR status = $2) \
               AND ($3::timestamptz IS NULL OR due_at >= $3) \
               AND ($4::timestamptz IS NULL OR due_at <= $4) \
               AND ($5::int IS NULL OR priority = $5) \
               AND ($6::text[] IS NULL OR tags && $6) \
               AND ($7::int IS NULL \
                    OR (array_position(ARRAY['backlog','todo','doing','done','canceled'], status), \
                        COALESCE(due_at, 'infinity'::timestamptz), priority, created_at, id) \
                       > ($7::int, $8::timestamptz, $9::int, $10::timestamptz, $11::uuid)) \
             ORDER BY array_position(ARRAY['backlog','todo','doing','done','canceled'], status), \
                      COALESCE(due_at, 'infinity'::timestamptz), priority, created_at, id \
             LIMIT $12",
        )
        .bind(user_id)
        .bind(None::<&str>)
        .bind(None::<chrono::DateTime<chrono::Utc>>)
        .bind(None::<chrono::DateTime<chrono::Utc>>)
        .bind(None::<i32>)
        .bind(None::<Vec<String>>)
        .bind(None::<i32>)
        .bind(None::<chrono::DateTime<chrono::Utc>>)
        .bind(None::<i32>)
        .bind(None::<chrono::DateTime<chrono::Utc>>)
        .bind(None::<Uuid>)
        .bind(50_i64)
        .fetch_all(pool)
        .await?
    };

    println!("--- EXPLAIN (ANALYZE, BUFFERS), tg_user_id = {tg_user_id} ---");
    for row in rows {
        println!("{}", row.try_get::<String, _>(0)?);
    }
    Ok(())
}
