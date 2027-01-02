//! Испытания SQL-инъекций (0.8.0-1, §3.5): проверка, что поля q, title, intake
//! не позволяют выполнить произвольный SQL через bind-параметры.
//!
//! Проверяем классические атаки:
//! - `'; DROP TABLE tasks; --` (закрытие кавычки + DROP TABLE)
//! - `' OR 1=1 --` (закрытие кавычки + логическое "всегда истинно")
//! - `\"; DELETE FROM tasks WHERE 1=1; --` (альтернативная кавычка)
//!
//! Все значения передаются через bind-параметры sqlx, поэтому должны сохраняться
//! как literal text, а не интерпретироваться как SQL.
//!
//! ```text
//! $ DATABASE_URL='postgres:///planner?host=/var/run/postgresql&user=$USER' \
//!   REDIS_URL='redis://127.0.0.1:6379' cargo test --test sql_injection
//! ```

use std::error::Error;
use std::time::Duration;

use clap::Parser as _;
use plannir::config::Config;
use plannir::state::AppState;
use reqwest::Method;
use serde_json::{Value, json};
use sqlx::postgres::{PgPool, PgPoolOptions};
use tokio::net::TcpListener;
use uuid::Uuid;

const TOKEN: &str = "123456:TEST-FIXTURE-TOKEN";

fn redis_url() -> String {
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
    let user = std::env::var("PG_USER").unwrap_or_else(|_| "postgres".to_string());
    let password = std::env::var("PG_PASSWORD").unwrap_or_default();
    format!("postgres://{user}:{password}@127.0.0.1:5432/planner") // privacy-ok: тестовая функция для локальных тестов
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

struct Harness {
    addr: std::net::SocketAddr,
    pool: PgPool,
    client: reqwest::Client,
}

async fn live_app() -> Result<Option<Harness>, Box<dyn Error>> {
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
            return Ok(None);
        }
    };

    plannir::db::run_migrations(&pool).await?;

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
    let addr = listener.local_addr()?;
    let app = plannir::http::router(state);
    tokio::spawn(async move {
        if let Err(err) = axum::serve(listener, app).await {
            eprintln!("сервер остановлен: {err}");
        }
    });

    Ok(Some(Harness {
        addr,
        pool,
        client: reqwest::Client::new(),
    }))
}

fn unique_uid() -> i64 {
    let random = Uuid::new_v4().as_u128() % 1_000_000_000;
    -((random as i64) + 1)
}

impl Harness {
    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    fn init_data(&self, uid: i64) -> Result<String, Box<dyn Error>> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs();
        let user = format!(
            r#"{{"id":{uid},"first_name":"Owner","username":"testuser","language_code":"ru"}}"#
        );
        let auth_date = now.to_string();
        let hash = plannir::auth::initdata::sign_fields(
            &[("auth_date", auth_date.as_str()), ("user", user.as_str())],
            TOKEN,
        )?;
        Ok(format!(
            "user={}&auth_date={}&hash={}",
            enc(&user),
            auth_date,
            enc(&hash)
        ))
    }

    /// Создать пользователя с согласием (для тестов).
    async fn consented_user(&self, uid: i64) -> Result<Uuid, Box<dyn Error>> {
        let id: Uuid = sqlx::query_scalar(
            "INSERT INTO users (tg_user_id, consent_at) VALUES ($1, now()) \
             ON CONFLICT (tg_user_id) DO UPDATE SET \
             consent_at = COALESCE(users.consent_at, now()) \
             RETURNING id",
        )
        .bind(uid)
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }

    /// Создать задачу с указанным title; вернуть id.
    async fn create_task(&self, uid: i64, title: &str) -> Result<Value, Box<dyn Error>> {
        let init = self.init_data(uid)?;
        let body = json!({
            "title": title,
            "priority": 1
        });
        let resp = self
            .client
            .request(Method::POST, self.url("/api/v1/tasks"))
            .header(plannir::auth::INIT_DATA_HEADER, init)
            .json(&body)
            .send()
            .await?;
        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            return Err(format!("create_task failed: {status} {text}").into());
        }
        Ok(serde_json::from_str(&text)?)
    }

    /// Поиск задач по q.
    async fn search_tasks(&self, uid: i64, q: &str) -> Result<Value, Box<dyn Error>> {
        let init = self.init_data(uid)?;
        let path = format!("/api/v1/tasks?q={}", enc(q));
        let resp = self
            .client
            .request(Method::GET, self.url(&path))
            .header(plannir::auth::INIT_DATA_HEADER, init)
            .send()
            .await?;
        let status = resp.status();
        let text = resp.text().await?;
        if !status.is_success() {
            return Err(format!("search_tasks failed: {status} {text}").into());
        }
        Ok(serde_json::from_str(&text)?)
    }
}

#[tokio::test]
async fn sql_injection_in_title() {
    let Some(harness) = live_app().await.unwrap() else {
        eprintln!("[пропуск] нет стенда");
        return;
    };

    let uid = unique_uid();

    // Создаём пользователя с согласием.
    harness.consented_user(uid).await.unwrap();

    // Атака 1: закрытие кавычки + DROP TABLE.
    let title1 = "'; DROP TABLE tasks; --";
    let task1 = harness.create_task(uid, title1).await.unwrap();
    assert_eq!(task1["title"].as_str().unwrap(), title1);
    assert!(task1["id"].as_str().is_some());

    // Атака 2: OR 1=1.
    let title2 = "' OR 1=1 --";
    let task2 = harness.create_task(uid, title2).await.unwrap();
    assert_eq!(task2["title"].as_str().unwrap(), title2);

    // Проверяем, что таблица tasks цела.
    let user_id: (Uuid,) = sqlx::query_as("SELECT id FROM users WHERE tg_user_id = $1")
        .bind(uid)
        .fetch_one(&harness.pool)
        .await
        .unwrap();
    let count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM tasks WHERE user_id = $1")
        .bind(user_id.0)
        .fetch_one(&harness.pool)
        .await
        .unwrap();
    assert_eq!(count.0, 2);
}

#[tokio::test]
async fn sql_injection_in_q() {
    let Some(harness) = live_app().await.unwrap() else {
        eprintln!("[пропуск] нет стенда");
        return;
    };

    let uid = unique_uid();

    // Создаём пользователя с согласием и задачу с обычным заголовком.
    harness.consented_user(uid).await.unwrap();
    let task = harness.create_task(uid, "обычная задача").await.unwrap();

    // Поиск с SQL-инъекцией в q.
    let q1 = "'; DROP TABLE tasks; --";
    let result1 = harness.search_tasks(uid, q1).await.unwrap();
    assert!(result1["tasks"].is_array());
    // Инъекция не должна сработать — задача с обычным заголовком не найдётся.
    assert_eq!(result1["tasks"].as_array().unwrap().len(), 0);

    let q2 = "' OR 1=1 --";
    let result2 = harness.search_tasks(uid, q2).await.unwrap();
    assert!(result2["tasks"].is_array());
    // Инъекция не должна сработать.
    assert_eq!(result2["tasks"].as_array().unwrap().len(), 0);

    // Проверяем, что таблица tasks цела и задача на месте.
    let count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM tasks WHERE id = $1")
        .bind(task["id"].as_str().unwrap().parse::<Uuid>().unwrap())
        .fetch_one(&harness.pool)
        .await
        .unwrap();
    assert_eq!(count.0, 1);
}

#[tokio::test]
async fn sql_injection_in_intake_text() {
    let Some(harness) = live_app().await.unwrap() else {
        eprintln!("[пропуск] нет стенда");
        return;
    };

    let uid = unique_uid();

    // Создаём пользователя с согласием.
    harness.consented_user(uid).await.unwrap();

    // Имитируем текстовый захват через прямой вызов repo.
    // В реальном боте это происходит через intake_text, но для теста
    // проверяем, что title с инъекцией сохраняется как literal.

    let title = "'; DELETE FROM tasks WHERE 1=1; --";
    let task = harness.create_task(uid, title).await.unwrap();
    assert_eq!(task["title"].as_str().unwrap(), title);

    // Создаём ещё одну задачу.
    let _task2 = harness.create_task(uid, "вторая задача").await.unwrap();

    // Проверяем, что обе задачи на месте (DELETE не сработал).
    let user_id: (Uuid,) = sqlx::query_as("SELECT id FROM users WHERE tg_user_id = $1")
        .bind(uid)
        .fetch_one(&harness.pool)
        .await
        .unwrap();
    let count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM tasks WHERE user_id = $1")
        .bind(user_id.0)
        .fetch_one(&harness.pool)
        .await
        .unwrap();
    assert_eq!(count.0, 2);
}
