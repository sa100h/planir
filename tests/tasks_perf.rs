//! P2-T2 · нагрузочное испытание списка задач: p95 < 50 мс на 10k задач.
//!
//! Критерий приёмки карты: `GET /api/v1/tasks` на пользователе с 10 000 задач
//! отвечает за 95-й процентиль быстрее 50 мс. Здесь измеряется настоящий путь
//! запроса (axum → extractor `AuthUser` → `tasks::repo::list` → PostgreSQL),
//! поэтому в цифру входят и bootstrap пользователя, и запрос страницы, и
//! JSON-сериализация.
//!
//! Как читать результат: испытание печатает p50/p95/max и число запросов —
//! цифры нужны для отчёта, а не только для «зелёного» вердикта. Порог 50 мс
//! проверяется на прогретом кеше после прогревочных запросов: холодный первый
//! заход измеряет не запрос, а прогрев страниц.
//!
//! ```text
//! $ DATABASE_URL='postgres:///planner?host=/var/run/postgresql&user=$USER' \
//!   cargo test --test tasks_perf -- --nocapture
//! ```
//!
//! Без живого PostgreSQL испытание пропускается (AGENTS.md: `#[ignore]` нельзя).

use std::error::Error;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use clap::Parser as _;
use plannir::auth::INIT_DATA_HEADER;
use plannir::auth::initdata::sign_fields;
use plannir::config::Config;
use plannir::state::AppState;
use sqlx::postgres::PgPoolOptions;
use tokio::net::TcpListener;
use uuid::Uuid;

/// Токен бота — фикстура-заглушка (секретов в репозитории нет).
const TOKEN: &str = "123456:TEST-FIXTURE-TOKEN";

/// Сколько задач заводим пользователю (критерий приёмки карты).
const SEEDED_TASKS: i64 = 10_000;

/// Размер страницы в измеряемом запросе.
const PAGE_LIMIT: i64 = 100;

/// Сколько запросов измеряем после прогрева.
const MEASURED_REQUESTS: usize = 30;

/// Прогревочных запросов (прогревают страницы и план запроса).
const WARMUP_REQUESTS: usize = 3;

/// Порог p95 из критериев приёмки, миллисекунды.
const P95_BUDGET_MS: f64 = 50.0;

fn redis_url() -> String {
    // Пустое значение — это «не задано»: иначе Client::open("") падает
    // с InvalidClientConfig и испытание валится вместо пропуска с причиной.
    std::env::var("REDIS_URL")
        .ok()
        .map(|url| url.trim().to_owned())
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| "redis://127.0.0.1:1".to_owned())
}

fn database_url() -> String {
    if let Ok(url) = std::env::var("DATABASE_URL") {
        return url;
    }
    let user = std::env::var("PG_USER")
        .unwrap_or_else(|_| std::env::var("USER").unwrap_or_else(|_| "postgres".to_string()));
    let password = std::env::var("PG_PASSWORD").unwrap_or_default();
    format!("postgres://{user}:{password}@127.0.0.1:5432/planner")
}

fn enc(value: &str) -> String {
    let mut out = String::new();
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')' => out.push(*byte as char),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// Уникальный `tg_user_id` испытания.
fn unique_uid() -> i64 {
    let random = Uuid::new_v4().as_u128() % 1_000_000_000;
    -((random as i64) + 1)
}

/// 95-й процентиль выборки (метод ближайшего ранга — без интерполяции).
fn percentile(samples: &mut [Duration], quantile: f64) -> Duration {
    samples.sort_unstable();
    if samples.is_empty() {
        return Duration::ZERO;
    }
    let rank = ((samples.len() as f64) * quantile).ceil() as usize;
    samples[rank.saturating_sub(1).min(samples.len() - 1)]
}

#[tokio::test]
async fn list_p95_on_ten_thousand_tasks_is_under_budget() -> Result<(), Box<dyn Error>> {
    let url = database_url();
    let pool = match PgPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(Duration::from_secs(3))
        .connect(&url)
        .await
    {
        Ok(pool) => pool,
        Err(err) => {
            eprintln!("[пропуск] PostgreSQL недоступен: {err}");
            return Ok(());
        }
    };
    plannir::db::run_migrations(&pool).await?;

    let uid = unique_uid();
    let user_id: Uuid = sqlx::query_scalar(
        "INSERT INTO users (tg_user_id, consent_at) VALUES ($1, now()) \
         ON CONFLICT (tg_user_id) DO UPDATE SET consent_at = now() RETURNING id",
    )
    .bind(uid)
    .fetch_one(&pool)
    .await?;

    // Задачи заводятся одним запросом: 10k строк с разными статусами,
    // приоритетами и сроками — нагрузка на выборку, а не на вставку.
    let seeded = sqlx::query(
        "INSERT INTO tasks (user_id, title, description, due_at, remind_at, status, priority, tags) \
         SELECT $1, \
                'Нагрузочная задача ' || g, \
                CASE WHEN g % 3 = 0 THEN 'Описание задачи ' || g END, \
                CASE WHEN g % 4 = 0 THEN NULL ELSE now() + (g % 720) * interval '1 hour' END, \
                NULL, \
                (ARRAY['backlog','todo','doing','done','canceled'])[(1 + (g % 5))::int], \
                (g % 4)::int, \
                CASE WHEN g % 7 = 0 THEN ARRAY['нагрузка','тест'] ELSE ARRAY['нагрузка'] END \
         FROM generate_series(1, $2) AS g",
    )
    .bind(user_id)
    .bind(SEEDED_TASKS)
    .execute(&pool)
    .await?
    .rows_affected();
    assert_eq!(seeded as i64, SEEDED_TASKS, "сид неполный");

    // Сервер поднимается после сида: измерения не платят за вставку.
    let redis = redis_url();
    let config = Config::parse_from([
        "plannir",
        "--database-url",
        &url,
        "--redis-url",
        &redis,
        "--telegram-bot-token",
        TOKEN,
    ]);
    let state = AppState::new(config, pool.clone(), redis::Client::open(redis)?);
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr: SocketAddr = listener.local_addr()?;
    let app = plannir::http::router(state);
    tokio::spawn(async move {
        if let Err(err) = axum::serve(listener, app).await {
            eprintln!("сервер остановлен: {err}");
        }
    });

    let auth = {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs()
            .to_string();
        let user = format!(r#"{{"id":{uid},"first_name":"Ильдар"}}"#);
        let hash = sign_fields(
            &[("auth_date", now.as_str()), ("user", user.as_str())],
            TOKEN,
        )?;
        format!("auth_date={}&user={}&hash={hash}", enc(&now), enc(&user))
    };

    let client = reqwest::Client::new();
    let path = format!("http://{addr}/api/v1/tasks?limit={PAGE_LIMIT}");
    let request = || {
        client
            .get(&path)
            .header(INIT_DATA_HEADER, auth.clone())
            .send()
    };

    for _ in 0..WARMUP_REQUESTS {
        let response = request().await?;
        assert_eq!(
            response.status(),
            StatusCode::OK,
            "прогрев обязан отвечать 200"
        );
        // Тело обязательно вычитывается: иначе измеряем не сериализацию.
        let page: serde_json::Value = response.json().await?;
        assert_eq!(
            page["tasks"].as_array().map(Vec::len),
            Some(PAGE_LIMIT as usize),
            "страница должна быть полной"
        );
        assert_eq!(
            page["hasMore"], true,
            "10k задач не влезают в одну страницу"
        );
    }

    let mut samples = Vec::with_capacity(MEASURED_REQUESTS);
    let mut total_bytes = 0_usize;
    for _ in 0..MEASURED_REQUESTS {
        let started = Instant::now();
        let response = request().await?;
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.text().await?;
        samples.push(started.elapsed());
        total_bytes += body.len();
        assert!(
            body.contains("\"hasMore\":true"),
            "страница обязана быть полной: {} байт",
            body.len()
        );
    }

    // Уборка: пользователь удаляется каскадом вместе с задачами.
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(&pool)
        .await?;

    let p50 = percentile(&mut samples.clone(), 0.50);
    let p95 = percentile(&mut samples.clone(), 0.95);
    let max = samples.iter().max().copied().unwrap_or_default();
    println!(
        "tasks_perf: {SEEDED_TASKS} задач, limit={PAGE_LIMIT}, запросов {MEASURED_REQUESTS}, \
         ответ ~{} КБ, p50 {} мс, p95 {} мс, max {} мс",
        total_bytes / MEASURED_REQUESTS / 1024,
        p50.as_secs_f64() * 1000.0,
        p95.as_secs_f64() * 1000.0,
        max.as_secs_f64() * 1000.0,
    );

    let p95_ms = p95.as_secs_f64() * 1000.0;
    assert!(
        p95_ms < P95_BUDGET_MS,
        "p95 {p95_ms:.1} мс выше бюджета {P95_BUDGET_MS} мс на {SEEDED_TASKS} задачах"
    );
    Ok(())
}
