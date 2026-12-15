//! 0.4.1 · испытания справочника категорий на живом PostgreSQL.
//!
//! Поднимают настоящий роутер приложения (`plannir::http::router`) на эфемерном
//! порту и ходят в него HTTP-клиентом с валидным Telegram `initData` —
//! проверяется весь путь: extractor `AuthUser` (P1-T1) → маршрут
//! `categories.rs` → SQLx → PostgreSQL.
//!
//! PostgreSQL нужен живой. Если стенда нет — каждое испытание печатает причину и
//! пропускается: `cargo test` без стенда не должен падать (AGENTS.md).
//!
//! Каждое испытание работает со своим `tg_user_id` (отрицательные — пространство
//! свободное от настоящих Telegram id), поэтому прогоны параллельны.

use std::error::Error;
use std::net::SocketAddr;
use std::time::Duration;

use axum::http::StatusCode;
use clap::Parser as _;
use plannir::auth::INIT_DATA_HEADER;
use plannir::auth::initdata::sign_fields;
use plannir::config::Config;
use plannir::state::AppState;
use reqwest::Method;
use serde_json::{Value, json};
use sqlx::postgres::{PgPool, PgPoolOptions};
use tokio::net::TcpListener;
use uuid::Uuid;

/// Токен бота — фикстура-заглушка (в репозитории секретов нет, §12 ТЗ).
const TOKEN: &str = "123456:TEST-FIXTURE-TOKEN";

/// Redis не нужен: клиент создаётся, соединение не берётся.
const UNREACHABLE_REDIS: &str = "redis://127.0.0.1:1";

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

/// Стенд испытания: адрес поднятого приложения, пул и HTTP-клиент.
struct Harness {
    addr: SocketAddr,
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

    let config = Config::parse_from([
        "plannir",
        "--database-url",
        &url,
        "--redis-url",
        UNREACHABLE_REDIS,
        "--telegram-bot-token",
        TOKEN,
    ]);
    let state = AppState::new(
        config,
        pool.clone(),
        redis::Client::open(UNREACHABLE_REDIS)?,
    );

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
        let hash = sign_fields(
            &[("auth_date", auth_date.as_str()), ("user", user.as_str())],
            TOKEN,
        )?;
        Ok(format!(
            "auth_date={}&user={}&hash={hash}",
            enc(&auth_date),
            enc(&user)
        ))
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        uid: i64,
        body: Option<Value>,
    ) -> Result<reqwest::Response, Box<dyn Error>> {
        let mut request = self
            .client
            .request(method, self.url(path))
            .header(INIT_DATA_HEADER, self.init_data(uid)?);
        if let Some(body) = body {
            request = request.json(&body);
        }
        Ok(request.send().await?)
    }

    async fn call_anonymous(
        &self,
        method: Method,
        path: &str,
    ) -> Result<reqwest::Response, Box<dyn Error>> {
        let is_write = method != Method::GET && method != Method::DELETE;
        let mut request = self.client.request(method, self.url(path));
        if is_write {
            request = request.json(&json!({}));
        }
        Ok(request.send().await?)
    }

    async fn user_row(&self, uid: i64, consent: bool) -> Result<Uuid, Box<dyn Error>> {
        let id: Uuid = sqlx::query_scalar(
            "INSERT INTO users (tg_user_id, consent_at) VALUES ($1, CASE WHEN $2 THEN now() END) \
             ON CONFLICT (tg_user_id) DO UPDATE SET \
             consent_at = COALESCE(users.consent_at, CASE WHEN $2 THEN now() END) \
             RETURNING id",
        )
        .bind(uid)
        .bind(consent)
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }

    async fn create_with_tags(
        &self,
        uid: i64,
        title: &str,
        tags: Value,
    ) -> Result<Value, Box<dyn Error>> {
        let body = json!({ "title": title, "tags": tags });
        let response = self
            .call(Method::POST, "/api/v1/tasks", uid, Some(body))
            .await?;
        assert_eq!(
            response.status(),
            StatusCode::CREATED,
            "создание задачи обязано отдавать 201: {}",
            response.text().await?
        );
        Ok(response.json().await?)
    }
}

/// Список категорий с сервера.
async fn categories(app: &Harness, uid: i64) -> Result<Vec<String>, Box<dyn Error>> {
    let response = app
        .call(Method::GET, "/api/v1/categories", uid, None)
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "список категорий обязан отдавать 200: {}",
        response.text().await?
    );
    let body: Value = response.json().await?;
    let mut names: Vec<String> = body["categories"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|c| c["name"].as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    Ok(names)
}

#[tokio::test]
async fn categories_seed_from_existing_tags_and_are_isolated() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let other_uid = unique_uid();
    app.user_row(uid, true).await?;
    app.user_row(other_uid, true).await?;

    app.create_with_tags(uid, "Задача с тегами", json!(["дом", "работа", "работа"]))
        .await?;
    app.create_with_tags(uid, "Вторая с тегом", json!(["дом"]))
        .await?;
    app.create_with_tags(other_uid, "Чужая", json!(["чужая категория"]))
        .await?;

    let names = categories(&app, uid).await?;
    assert_eq!(
        names,
        vec!["дом".to_owned(), "работа".to_owned()],
        "категории — уникальные теги задач пользователя: {names:?}"
    );

    let names = categories(&app, other_uid).await?;
    assert_eq!(
        names,
        vec!["чужая категория".to_owned()],
        "чужой набор целиком: {names:?}"
    );

    let response = app
        .call_anonymous(Method::GET, "/api/v1/categories")
        .await?;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    Ok(())
}

#[tokio::test]
async fn categories_are_empty_until_tags_exist() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.user_row(uid, true).await?;

    let names = categories(&app, uid).await?;
    assert!(
        names.is_empty(),
        "без задач и тегов — пустой справочник: {names:?}"
    );

    Ok(())
}

#[tokio::test]
async fn categories_require_consent() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.user_row(uid, false).await?;

    let response = app
        .call(Method::GET, "/api/v1/categories", uid, None)
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::FORBIDDEN,
        "без согласия на обработку ПДн — 403: {}",
        response.text().await?
    );

    Ok(())
}
