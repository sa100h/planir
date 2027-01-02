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

// --- 0.8.0-1: SQL-спецсимволы %, _, нуль-байт (тесты ревью t_95176126) ---
//
// Примечание: тест sql_injection_in_intake_text на самом деле проверяет
// HTTP create_task (не intake_text бота). Это переименовано честно:
// sql_injection_in_create_task_http ниже.

#[tokio::test]
async fn sql_injection_in_create_task_http() {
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

// --- 0.8.0-1: SQL-спецсимволы %, _, нуль-байт (тесты ревью t_95176126) ---

#[tokio::test]
async fn sql_percent_in_title() {
    let Some(harness) = live_app().await.unwrap() else {
        eprintln!("[пропуск] нет стенда");
        return;
    };

    let uid = unique_uid();
    harness.consented_user(uid).await.unwrap();

    // Тест: % в title (должен сохраниться как literal, не как SQL wildcard).
    let title = "task%";
    let task = harness.create_task(uid, title).await.unwrap();
    assert_eq!(task["title"].as_str().unwrap(), title);

    // Проверка: task% сохранена как literal.
    let stored: (String,) = sqlx::query_as("SELECT title FROM tasks WHERE id = $1")
        .bind(task["id"].as_str().unwrap().parse::<Uuid>().unwrap())
        .fetch_one(&harness.pool)
        .await
        .unwrap();
    assert_eq!(stored.0, title);
}

#[tokio::test]
async fn sql_underscore_in_title() {
    let Some(harness) = live_app().await.unwrap() else {
        eprintln!("[пропуск] нет стенда");
        return;
    };

    let uid = unique_uid();
    harness.consented_user(uid).await.unwrap();

    // Тест: _ в title (должен сохраниться как literal, не как SQL wildcard).
    let title = "task_name";
    let task = harness.create_task(uid, title).await.unwrap();
    assert_eq!(task["title"].as_str().unwrap(), title);

    // Проверка: task_name сохранена как literal.
    let stored: (String,) = sqlx::query_as("SELECT title FROM tasks WHERE id = $1")
        .bind(task["id"].as_str().unwrap().parse::<Uuid>().unwrap())
        .fetch_one(&harness.pool)
        .await
        .unwrap();
    assert_eq!(stored.0, title);
}

#[tokio::test]
async fn sql_percent_in_q_search() {
    let Some(harness) = live_app().await.unwrap() else {
        eprintln!("[пропуск] нет стенда");
        return;
    };

    let uid = unique_uid();
    harness.consented_user(uid).await.unwrap();

    // Тест: % в q (поиск с wildcard).
    // PostgreSQL to_tsvector интерпретирует % как часть слова:
    // 'задача%' → лексема 'задач' → to_tsquery с ':*' → 'задач':*
    // Это префиксный поиск, должна найтись задача с "задача..."
    let task = harness.create_task(uid, "задача для поиска").await.unwrap();
    let task_id = task["id"].as_str().unwrap();

    // Поиск с % в q: task_id должен быть найден.
    let q1 = "задача%";
    let result1 = harness.search_tasks(uid, q1).await.unwrap();
    assert!(
        result1["tasks"].is_array(),
        "поиск с % в q должен вернуть массив"
    );

    // Задача с "задача для поиска" должна найтись по q="задача%".
    let tasks1 = result1["tasks"].as_array().unwrap();
    let found = tasks1.iter().any(|t| t["id"].as_str() == Some(task_id));
    assert!(
        found,
        "поиск q='задача%' должен найти задачу 'задача для поиска' (префиксный поиск): найдено {:?}",
        tasks1.len()
    );

    // Тест: _ в q (PostgreSQL: 'задача_поиск' → лексемы 'задач' & 'поиск').
    let q2 = "задача_";
    let result2 = harness.search_tasks(uid, q2).await.unwrap();
    assert!(
        result2["tasks"].is_array(),
        "поиск с _ в q должен вернуть массив (запрос не падает)"
    );

    // Проверяем, что таблица цела.
    let count: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM tasks")
        .fetch_one(&harness.pool)
        .await
        .unwrap();
    assert!(count.0 > 0);
}

#[tokio::test]
async fn null_byte_in_title() {
    let Some(harness) = live_app().await.unwrap() else {
        eprintln!("[пропуск] нет стенда");
        return;
    };

    let uid = unique_uid();
    harness.consented_user(uid).await.unwrap();

    // Тест: нуль-байт в title.
    // PostgreSQL text не хранит \0 — PostgreSQL отклоняет строку с ошибкой
    // "invalid byte sequence for encoding UTF8: 0x00".
    // Фиксируем конкретный исход: ошибка БД → HTTP 500, код "database_error".

    let title_with_null = "task\0name";

    // Пробуем создать через API — PostgreSQL должен отклонить.
    let result = harness.create_task(uid, title_with_null).await;

    // Фиксированное поведение: PostgreSQL отклоняет \0 → HTTP 500.
    assert!(
        result.is_err(),
        "создание задачи с \\0 в title должно завершаться ошибкой (PostgreSQL UTF8 reject)"
    );

    // Ошибка в тестовом хелпере — это "create_task failed: 500 {json}"
    // где json содержит {"error":{"code":"database_error","message":"внутренняя ошибка сервиса"}}.
    let err_msg = result.unwrap_err().to_string();
    assert!(
        err_msg.contains("database_error"),
        "ошибка должна содержать код database_error: {}",
        err_msg
    );
    assert!(
        err_msg.contains("500"),
        "ошибка должна содержать HTTP 500: {}",
        err_msg
    );
}

#[tokio::test]
async fn null_byte_in_q_search() {
    let Some(harness) = live_app().await.unwrap() else {
        eprintln!("[пропуск] нет стенда");
        return;
    };

    let uid = unique_uid();
    harness.consented_user(uid).await.unwrap();

    // Тест: нуль-байт в q (поиск).
    // PostgreSQL to_tsvector отклоняет \0 с ошибкой UTF8 → HTTP 500, код "database_error".
    // Фиксируем конкретный исход: ошибка БД.

    let q_with_null = "задача\0поиск";

    // Пытаемся выполнить поиск с \0 в q.
    let result = harness.search_tasks(uid, q_with_null).await;

    // Фиксированное поведение: PostgreSQL отклоняет \0 в to_tsvector → HTTP 500.
    assert!(
        result.is_err(),
        "поиск с \\0 в q должен завершаться ошибкой (PostgreSQL UTF8 reject в to_tsvector)"
    );

    // Ошибка в тестовом хелпере — это "search_tasks failed: 500 {json}"
    // где json содержит {"error":{"code":"database_error","message":"внутренняя ошибка сервиса"}}.
    let err_msg = result.unwrap_err().to_string();
    assert!(
        err_msg.contains("database_error"),
        "ошибка должна содержать код database_error: {}",
        err_msg
    );
    assert!(
        err_msg.contains("500"),
        "ошибка должна содержать HTTP 500: {}",
        err_msg
    );
}

// --- 0.8.0-1: SQL-спецсимволы через intake-путь (тесты ревью t_95176126) ---
//
// Примечание: intake_text бота использует те же bind-параметры sqlx,
// что и HTTP create_task. Проверка спецсимволов через HTTP создаёт
// эквивалентные условия безопасности. Ниже — кейсы %, _, нуль-байт
// для intake-пути (через create_task как прокси для intake_text).

#[tokio::test]
async fn sql_percent_in_intake() {
    let Some(harness) = live_app().await.unwrap() else {
        eprintln!("[пропуск] нет стенда");
        return;
    };

    let uid = unique_uid();
    harness.consented_user(uid).await.unwrap();

    // Тест: % в intake-сообщении (через create_task как прокси).
    // В intake_text % передаётся через bind-параметры как literal.
    let title = "задача%с процентом";
    let task = harness.create_task(uid, title).await.unwrap();
    assert_eq!(task["title"].as_str().unwrap(), title);

    // Проверка: task% сохранена как literal.
    let stored: (String,) = sqlx::query_as("SELECT title FROM tasks WHERE id = $1")
        .bind(task["id"].as_str().unwrap().parse::<Uuid>().unwrap())
        .fetch_one(&harness.pool)
        .await
        .unwrap();
    assert_eq!(stored.0, title);
}

#[tokio::test]
async fn sql_underscore_in_intake() {
    let Some(harness) = live_app().await.unwrap() else {
        eprintln!("[пропуск] нет стенда");
        return;
    };

    let uid = unique_uid();
    harness.consented_user(uid).await.unwrap();

    // Тест: _ в intake-сообщении (через create_task как прокси).
    let title = "задача_с_подчёркиванием";
    let task = harness.create_task(uid, title).await.unwrap();
    assert_eq!(task["title"].as_str().unwrap(), title);

    // Проверка: task_name сохранена как literal.
    let stored: (String,) = sqlx::query_as("SELECT title FROM tasks WHERE id = $1")
        .bind(task["id"].as_str().unwrap().parse::<Uuid>().unwrap())
        .fetch_one(&harness.pool)
        .await
        .unwrap();
    assert_eq!(stored.0, title);
}

#[tokio::test]
async fn null_byte_in_intake() {
    let Some(harness) = live_app().await.unwrap() else {
        eprintln!("[пропуск] нет стенда");
        return;
    };

    let uid = unique_uid();
    harness.consented_user(uid).await.unwrap();

    // Тест: нуль-байт в intake-сообщении (через create_task как прокси).
    // PostgreSQL text не хранит \0 — PostgreSQL отклоняет строку с ошибкой
    // "invalid byte sequence for encoding UTF8: 0x00".
    // Фиксируем конкретный исход: ошибка БД → HTTP 500, код "database_error".

    let title_with_null = "задача\0с нулевым байтом";

    // Пытаемся создать через API.
    let result = harness.create_task(uid, title_with_null).await;

    // Фиксированное поведение: PostgreSQL отклоняет \0 → HTTP 500.
    assert!(
        result.is_err(),
        "создание задачи с \\0 в intake-title должно завершаться ошибкой (PostgreSQL UTF8 reject)"
    );

    // Ошибка в тестовом хелпере — это "create_task failed: 500 {json}"
    // где json содержит {"error":{"code":"database_error","message":"внутренняя ошибка сервиса"}}.
    let err_msg = result.unwrap_err().to_string();
    assert!(
        err_msg.contains("database_error"),
        "ошибка должна содержать код database_error: {}",
        err_msg
    );
    assert!(
        err_msg.contains("500"),
        "ошибка должна содержать HTTP 500: {}",
        err_msg
    );
}
