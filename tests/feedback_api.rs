//! 0.5.0-1 · испытания бэкенда заявок обратной связи (ТЗ §5–§7, §10).
//!
//! Поднимают настоящий роутер приложения на эфемерном порту и ходят в него
//! HTTP-клиентом с валидным Telegram `initData`: проверяются путь `POST
//! /api/v1/feedback` (multipart, ≤ 6 МБ, 10/сутки, согласие, MIME по сигнатуре,
//! S3 `feedback/<id>/<uuid>.<ext>`), `GET /api/v1/me/feedback` (пагинация),
//! `GET /api/v1/me/feedback/{id}/screenshot` (только своя, иначе 404),
//! админ-маршруты `GET/PATCH /api/v1/admin/feedback` (403 для обычных,
//! 409 на неверный переход).
//!
//! PostgreSQL нужен живой (миграции + данные); Redis — только для испытания
//! лимита 429 (без него — пропуск с причиной). Если стенда нет — испытание
//! пропускается, а `cargo test` без стенда не падает (AGENTS.md; `#[ignore]`
//! запрещён).
//!
//! ```text
//! $ DATABASE_URL='postgres:///planner?host=/var/run/postgresql&user=$USER' \
//!   REDIS_URL='redis://127.0.0.1:6379' cargo test --test feedback_api
//! ```
//!
//! Каждое испытание работает со своими `tg_user_id` (отрицательные — пространство
//! свободно от настоящих Telegram id); строки `feedback`/`users` остаются в БД,
//! как в остальных испытаниях (они ссылаются на сид-id, которых нет).

use std::error::Error;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use clap::Parser as _;
use plannir::auth::INIT_DATA_HEADER;
use plannir::auth::initdata::sign_fields;
use plannir::config::Config;
use plannir::state::AppState;
use plannir::storage::InMemoryStore;
use reqwest::Method;
use serde_json::{Value, json};
use sqlx::postgres::{PgPool, PgPoolOptions};
use tokio::net::TcpListener;
use uuid::Uuid;

/// Токен бота — фикстура-заглушка (в репозитории секретов нет).
const TOKEN: &str = "123456:TEST-FIXTURE-TOKEN";

/// Граница multipart для фикстур (не пересекается с реальными boundary).
const BOUNDARY: &str = "----feedbackTestBoundary42";

/// Redis для испытаний. Если REDIS_URL не задан, пробуем по умолчанию
/// 127.0.0.1:6379 (как в tests/ratelimit.rs); если он тоже недоступен,
/// испытания лимита пропускаются с причиной — `cargo test` без стенда не падает.
fn redis_url() -> String {
    // Пустое значение — это «не задано»: иначе Client::open("") падает
    // с InvalidClientConfig и испытание валится вместо пропуска с причиной.
    std::env::var("REDIS_URL")
        .ok()
        .map(|url| url.trim().to_owned())
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| "redis://127.0.0.1:6379".to_owned())
}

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

/// Percent-кодирование так, как это делает Telegram.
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
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Уникальный `tg_user_id` испытания (отрицательный — настоящие id положительны).
fn unique_uid() -> i64 {
    let random = Uuid::new_v4().as_u128() % 1_000_000_000;
    -((random as i64) + 1)
}

/// Уникальный админский `tg_user_id` испытания (положительный: clap не
/// принимает значение, начинающееся с '-'). Настоящие id в БД — до 910500099,
/// фикстура лежит далеко за ним и никогда не совпадает с настоящим юзером.
fn unique_admin_uid() -> i64 {
    let random = Uuid::new_v4().as_u128() % 999_999;
    9_990_000_000 + random as i64
}

/// Фикстура Telegram-юзера с валидной подписью `initData`.
fn init_data(uid: i64) -> Result<String, Box<dyn Error>> {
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

/// Часть multipart: имя поля, имя файла (если файл), content-type, байты.
type Part<'a> = (&'a str, Option<&'a str>, Option<&'a str>, &'a [u8]);

/// Собрать тело multipart/form-data из частей.
fn multipart(parts: &[Part<'_>]) -> Vec<u8> {
    let mut body = Vec::new();
    for (name, filename, content_type, bytes) in parts {
        body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
        match filename {
            Some(filename) => body.extend_from_slice(
                format!(
                    "Content-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\n"
                )
                .as_bytes(),
            ),
            None => body.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{name}\"\r\n").as_bytes(),
            ),
        }
        if let Some(content_type) = content_type {
            body.extend_from_slice(format!("Content-Type: {content_type}\r\n").as_bytes());
        }
        body.extend_from_slice(b"\r\n");
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    body
}

/// Живая фикстура: настоящий роутер на эфемерном порту, пул PG.
struct Harness {
    addr: SocketAddr,
    pool: PgPool,
    client: reqwest::Client,
    storage: Option<Arc<InMemoryStore>>,
}

impl Harness {
    /// Поднять стенд; `None` — PostgreSQL недоступен (испытание пропускается).
    async fn new(admin_ids: &[i64], with_storage: bool) -> Result<Option<Self>, Box<dyn Error>> {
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
        let mut argv: Vec<String> = vec![
            "plannir".to_owned(),
            "--database-url".to_owned(),
            url.clone(),
            "--redis-url".to_owned(),
            redis.clone(),
            "--telegram-bot-token".to_owned(),
            TOKEN.to_owned(),
        ];
        if !admin_ids.is_empty() {
            argv.push("--admin-telegram-ids".to_owned());
            argv.push(
                admin_ids
                    .iter()
                    .map(i64::to_string)
                    .collect::<Vec<_>>()
                    .join(","),
            );
        }
        let config = Config::parse_from(argv);

        let storage = if with_storage {
            Some(Arc::new(InMemoryStore::new()))
        } else {
            None
        };
        let mut state = AppState::new(config, pool.clone(), redis::Client::open(redis)?);
        if let Some(store) = &storage {
            let store_dyn: Arc<dyn plannir::storage::ObjectStore> = store.clone();
            state = state.with_storage(Some(store_dyn));
        }

        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let app = plannir::http::router(state);
        tokio::spawn(async move {
            if let Err(err) = axum::serve(listener, app).await {
                eprintln!("сервер остановлен: {err}");
            }
        });

        Ok(Some(Self {
            addr,
            pool,
            client: reqwest::Client::new(),
            storage,
        }))
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{}", self.addr, path)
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
            .header(INIT_DATA_HEADER, init_data(uid)?);
        if let Some(body) = body {
            request = request.json(&body);
        }
        Ok(request.send().await?)
    }

    async fn grant_consent(&self, uid: i64) -> Result<(), Box<dyn Error>> {
        sqlx::query(
            "INSERT INTO users (tg_user_id, consent_at) VALUES ($1, now()) \
             ON CONFLICT (tg_user_id) DO UPDATE SET consent_at = now()",
        )
        .bind(uid)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn feedback_rows_for(&self, uid: i64) -> Result<i64, Box<dyn Error>> {
        let row: (i64,) = sqlx::query_as(
            "SELECT count(*) FROM feedback f \
             JOIN users u ON u.id = f.user_id \
             WHERE u.tg_user_id = $1",
        )
        .bind(uid)
        .fetch_one(&self.pool)
        .await?;
        Ok(row.0)
    }

    async fn post_feedback(
        &self,
        uid: i64,
        parts: &[Part<'_>],
    ) -> Result<reqwest::Response, Box<dyn Error>> {
        let request = self
            .client
            .post(self.url("/api/v1/feedback"))
            .header(
                reqwest::header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={BOUNDARY}"),
            )
            .header(INIT_DATA_HEADER, init_data(uid)?)
            .body(multipart(parts));
        Ok(request.send().await?)
    }

    /// Минимальный валидный пакет без файла.
    fn valid_parts(
        kind: &'static str,
        title: &'static str,
        body: &'static str,
    ) -> [Part<'static>; 4] {
        [
            ("kind", None, None, kind.as_bytes()),
            ("screen", None, None, b"matrix"),
            ("title", None, None, title.as_bytes()),
            ("body", None, None, body.as_bytes()),
        ]
    }

    /// Валидный пакет с скриншотом (сигнатура PNG).
    fn valid_parts_with_file(
        kind: &'static str,
        title: &'static str,
        body: &'static str,
        png: &'static [u8],
    ) -> [Part<'static>; 5] {
        [
            ("kind", None, None, kind.as_bytes()),
            ("screen", None, None, b"matrix"),
            ("title", None, None, title.as_bytes()),
            ("body", None, None, body.as_bytes()),
            ("file", Some("screen.png"), Some("image/png"), png),
        ]
    }

    /// PNG-сигнатура + служебные байты (достаточно для детектора).
    fn png_bytes() -> &'static [u8] {
        b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89\x00\x00\x00\nIDAT\x08\x99\x9d\x75\x00\x01\x00\x00\x05\x00\x01\x0d\x0c\x00\x00\x00\x00IEND\xaeB`\x82"
    }
}

/// Фикстура без хранилища и без админов (обычный поток пользователя).
async fn harness() -> Result<Option<Harness>, Box<dyn Error>> {
    Harness::new(&[], false).await
}

/// Need consent before any POST.
async fn consented(harness: &Harness, uid: i64) -> Result<(), Box<dyn Error>> {
    harness.grant_consent(uid).await
}

/// Простой научный проверки наземных утверждений.
fn assert_created(body: &Value) -> Result<(String, String), Box<dyn Error>> {
    let data = body["data"].as_object().ok_or("data отсутствует")?;
    let id = data["id"].as_str().ok_or("id отсутствует")?.to_owned();
    let short = data["short"]
        .as_str()
        .ok_or("short отсутствует")?
        .to_owned();
    assert_eq!(short.len(), 8, "short — 8 hex-символов: {short}");
    Uuid::parse_str(&id)?;
    Ok((id, short))
}

#[tokio::test]
async fn create_returns_201_and_row_in_list() -> Result<(), Box<dyn Error>> {
    let Some(harness) = harness().await? else {
        eprintln!("[пропуск] PostgreSQL недоступен");
        return Ok(());
    };
    let uid = unique_uid();
    consented(&harness, uid).await?;

    let parts = Harness::valid_parts(
        "ux",
        "заголовок заявки",
        "текст заявки, достаточно длинный для проверки",
    );
    let response = harness.post_feedback(uid, &parts).await?;
    assert_eq!(
        response.status(),
        StatusCode::CREATED,
        "тело: {:?}",
        response.bytes().await?
    );

    // Строки выросли к тому же пользователю на одну.
    let rows = harness.feedback_rows_for(uid).await?;
    assert_eq!(rows, 1);

    // Список отдаёт заявку, отсортированную новыми сверху.
    let response = harness
        .call(Method::GET, "/api/v1/me/feedback", uid, None)
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = response.json().await?;
    let items = body["data"]["items"]
        .as_array()
        .ok_or("items отсутствует")?;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["kind"], "ux");
    assert_eq!(items[0]["status"], "new");
    assert_eq!(items[0]["has_screenshot"], false);
    assert!(items[0]["created_at"].is_string());
    assert_eq!(body["data"]["total"], 1);
    Ok(())
}

#[tokio::test]
async fn create_with_screenshot_uploads_to_storage_and_serves_it() -> Result<(), Box<dyn Error>> {
    let Some(harness) = Harness::new(&[], true).await? else {
        eprintln!("[пропуск] PostgreSQL недоступен");
        return Ok(());
    };
    let uid = unique_uid();
    consented(&harness, uid).await?;

    let png = Harness::png_bytes();
    let parts = Harness::valid_parts_with_file(
        "feature",
        "заголовок заявки",
        "текст заявки со скриншотом",
        png,
    );
    let response = harness.post_feedback(uid, &parts).await?;
    if response.status() != StatusCode::CREATED {
        let status = response.status();
        let text = response.text().await?;
        panic!("201 ожидался, получено {status}: {text}");
    }
    let body: Value = response.json().await?;
    let (id, _short) = assert_created(&body)?;

    // Файл записан в хранилище под ключем feedback/<id>/<uuid>.png.
    let storage = harness.storage.as_ref().ok_or("storage не подключён")?;
    let keys = storage.keys();
    let key = keys
        .iter()
        .find(|key| key.starts_with(&format!("feedback/{id}/")) && key.ends_with(".png"))
        .cloned()
        .ok_or("скриншот не записан в хранилище")?;
    assert_eq!(
        storage.bytes(&key).ok_or("объект отсутствует")?.len(),
        png.len()
    );

    // Screenshot отдаётся с правильным content-type.
    let response = harness
        .call(
            Method::GET,
            &format!("/api/v1/me/feedback/{id}/screenshot"),
            uid,
            None,
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("image/png")
    );
    Ok(())
}

#[tokio::test]
async fn foreign_screenshot_or_missing_file_returns_404() -> Result<(), Box<dyn Error>> {
    let Some(harness) = Harness::new(&[], true).await? else {
        eprintln!("[пропуск] PostgreSQL недоступен");
        return Ok(());
    };
    let owner = unique_uid();
    let foreign = unique_uid();
    consented(&harness, owner).await?;
    consented(&harness, foreign).await?;

    // Чужая заявка (файл) — владелец создаёт.
    let png = Harness::png_bytes();
    let parts = Harness::valid_parts_with_file(
        "bug",
        "заголовок заявки",
        "текст заявки с файлом для проверки",
        png,
    );
    let response = harness.post_feedback(owner, &parts).await?;
    assert_eq!(response.status(), StatusCode::CREATED);
    let body: Value = response.json().await?;
    let (id, _short) = assert_created(&body)?;

    // Владелец — 200.
    let response = harness
        .call(
            Method::GET,
            &format!("/api/v1/me/feedback/{id}/screenshot"),
            owner,
            None,
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);

    // Чужой пользователь — 404 (существование не раскрывается).
    let response = harness
        .call(
            Method::GET,
            &format!("/api/v1/me/feedback/{id}/screenshot"),
            foreign,
            None,
        )
        .await?;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // Заявка без файла — 404 (не 200/403).
    let parts = Harness::valid_parts("bug", "заголовок заявки", "текст заявки без скриншота");
    let response = harness.post_feedback(owner, &parts).await?;
    assert_eq!(response.status(), StatusCode::CREATED);
    let body: Value = response.json().await?;
    let (id2, _short) = assert_created(&body)?;
    let response = harness
        .call(
            Method::GET,
            &format!("/api/v1/me/feedback/{id2}/screenshot"),
            owner,
            None,
        )
        .await?;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test]
async fn without_consent_returns_403() -> Result<(), Box<dyn Error>> {
    let Some(harness) = harness().await? else {
        eprintln!("[пропуск] PostgreSQL недоступен");
        return Ok(());
    };
    let uid = unique_uid();

    let parts = Harness::valid_parts(
        "bug",
        "заголовок заявки",
        "текст заявки без согласия на ПДн",
    );
    let response = harness.post_feedback(uid, &parts).await?;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    // В БД строки нет.
    assert_eq!(harness.feedback_rows_for(uid).await?, 0);
    Ok(())
}

#[tokio::test]
async fn rate_limit_returns_429_after_ten_per_day() -> Result<(), Box<dyn Error>> {
    let Some(harness) = harness().await? else {
        eprintln!("[пропуск] PostgreSQL недоступен");
        return Ok(());
    };

    // Redis нужен живой: иначе лимит fail-open и 429 не получить.
    let redis = redis_url();
    let client = redis::Client::open(redis)?;
    let Ok(mut conn) = client.get_multiplexed_async_connection().await else {
        eprintln!("[пропуск] Redis недоступен — лимит 429 не проверяется");
        return Ok(());
    };
    if redis::cmd("PING")
        .query_async::<String>(&mut conn)
        .await
        .is_err()
    {
        eprintln!("[пропуск] Redis недоступен — лимит 429 не проверяется");
        return Ok(());
    }

    let uid = unique_uid();
    consented(&harness, uid).await?;

    // 10 заявок в окне 24 ч — все проходят.
    for _ in 0..10 {
        let parts = Harness::valid_parts(
            "bug",
            "заголовок заявки",
            "текст заявки для проверки лимита",
        );
        let response = harness.post_feedback(uid, &parts).await?;
        assert_eq!(
            response.status(),
            StatusCode::CREATED,
            "заявка должна пройти"
        );
    }

    // 11-я — отказ 429.
    let parts = Harness::valid_parts("bug", "заголовок заявки", "текст заявки сверх лимита");
    let response = harness.post_feedback(uid, &parts).await?;
    assert_eq!(
        response.status(),
        StatusCode::TOO_MANY_REQUESTS,
        "лимит 10/сутки — 429"
    );
    let body: Value = response.json().await?;
    assert_eq!(body["error"]["code"], "too_many_requests");

    Ok(())
}

#[tokio::test]
async fn admin_routes_deny_normal_user_403() -> Result<(), Box<dyn Error>> {
    let admin_uid = unique_admin_uid();
    let Some(harness) = Harness::new(&[admin_uid], false).await? else {
        eprintln!("[пропуск] PostgreSQL недоступен");
        return Ok(());
    };
    let uid = unique_uid();
    consented(&harness, uid).await?;

    let response = harness
        .call(Method::GET, "/api/v1/admin/feedback", uid, None)
        .await?;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    let response = harness
        .call(
            Method::PATCH,
            "/api/v1/admin/feedback/00000000-0000-0000-0000-000000000000",
            uid,
            Some(json!({"status": "triaged"})),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    Ok(())
}

#[tokio::test]
async fn admin_patch_flow_200_and_409() -> Result<(), Box<dyn Error>> {
    let admin_uid = unique_admin_uid();
    let Some(harness) = Harness::new(&[admin_uid], false).await? else {
        eprintln!("[пропуск] PostgreSQL недоступен");
        return Ok(());
    };

    // Пользователь создаёт заявку.
    let uid = unique_uid();
    consented(&harness, uid).await?;
    let parts = Harness::valid_parts(
        "ux",
        "заголовок заявки",
        "текст заявки для проверки переходов",
    );
    let response = harness.post_feedback(uid, &parts).await?;
    assert_eq!(response.status(), StatusCode::CREATED);
    let body: Value = response.json().await?;
    let (id, _short) = assert_created(&body)?;

    // Список админов — 200.
    let response = harness
        .call(Method::GET, "/api/v1/admin/feedback", admin_uid, None)
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = response.json().await?;
    assert!(body["data"]["items"].as_array().is_some());
    assert!(body["data"]["total"].as_i64().unwrap_or(0) >= 1);

    // new → triaged — 200.
    let response = harness
        .call(
            Method::PATCH,
            &format!("/api/v1/admin/feedback/{id}"),
            admin_uid,
            Some(json!({"status": "triaged", "note": "взгляд оператора"})),
        )
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "тело: {:?}",
        response.text().await?
    );
    let body: Value = response.json().await?;
    assert_eq!(body["data"]["status"], "triaged");
    assert_eq!(body["data"]["admin_note"], "взгляд оператора");

    // triaged → planned — 200.
    let response = harness
        .call(
            Method::PATCH,
            &format!("/api/v1/admin/feedback/{id}"),
            admin_uid,
            Some(json!({"status": "planned"})),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = response.json().await?;
    assert_eq!(body["data"]["status"], "planned");

    // planned → done — 200.
    let response = harness
        .call(
            Method::PATCH,
            &format!("/api/v1/admin/feedback/{id}"),
            admin_uid,
            Some(json!({"status": "done"})),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);

    // done → planned — 409 (обратный переход).
    let response = harness
        .call(
            Method::PATCH,
            &format!("/api/v1/admin/feedback/{id}"),
            admin_uid,
            Some(json!({"status": "planned"})),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body: Value = response.json().await?;
    assert_eq!(body["error"]["code"], "conflict");

    // done → new — 409.
    let response = harness
        .call(
            Method::PATCH,
            &format!("/api/v1/admin/feedback/{id}"),
            admin_uid,
            Some(json!({"status": "new"})),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::CONFLICT);

    // done → done — 409 (same-status).
    let response = harness
        .call(
            Method::PATCH,
            &format!("/api/v1/admin/feedback/{id}"),
            admin_uid,
            Some(json!({"status": "done"})),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::CONFLICT);

    // Несуществующая заявка — 404.
    let response = harness
        .call(
            Method::PATCH,
            "/api/v1/admin/feedback/00000000-0000-0000-0000-000000000000",
            admin_uid,
            Some(json!({"status": "triaged"})),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    Ok(())
}

/// 0.5.0-1 (revью 0.5.0-1): тело больше FEEDBACK_BODY_LIMIT_BYTES → 413.
/// Слой RequestBodyLimitLayer отвечает до разбора multipart: ответ plain,
/// тело не ассертируем — только статус.
#[tokio::test]
async fn oversized_body_returns_413() -> Result<(), Box<dyn Error>> {
    let Some(harness) = harness().await? else {
        eprintln!("[пропуск] PostgreSQL недоступен");
        return Ok(());
    };
    let uid = unique_uid();
    consented(&harness, uid).await?;

    let oversized = vec![0u8; plannir::feedback::MAX_BODY_BYTES + 1];
    let response = harness
        .client
        .post(harness.url("/api/v1/feedback"))
        .header(
            reqwest::header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .header(INIT_DATA_HEADER, init_data(uid)?)
        .body(oversized)
        .send()
        .await?;

    assert_eq!(
        response.status(),
        StatusCode::PAYLOAD_TOO_LARGE,
        "ответ plain (статус только)"
    );
    Ok(())
}

/// 0.5.0-1 (revью 0.5.0-1): скриншот 5–6 МБ с валидной сигнатурой → 422 с
/// текстом «скриншот превышает … байт» в `details` (ветка
/// src/http/routes/feedback.rs:374-378). 5.5 МБ — больше лимита скриншота
/// (5 МБ), но меньше лимита тела запроса (6 МБ): без 413.
#[tokio::test]
async fn oversized_screenshot_returns_422_with_details() -> Result<(), Box<dyn Error>> {
    let Some(harness) = harness().await? else {
        eprintln!("[пропуск] PostgreSQL недоступен");
        return Ok(());
    };
    let uid = unique_uid();
    consented(&harness, uid).await?;

    // PNG-сигнатура + нули, до ~5.5 МБ.
    let mut png = Harness::png_bytes().to_vec();
    png.resize(5_500_000, 0u8);
    let big_png: &'static [u8] = Box::leak(png.into_boxed_slice());

    let parts: Vec<Part<'static>> = vec![
        ("kind", None, None, b"bug".as_slice()),
        ("screen", None, None, b"matrix"),
        ("title", None, None, "заголовок заявки".as_bytes()),
        ("body", None, None, "текст заявки со скриншотом".as_bytes()),
        ("file", Some("screen.png"), Some("image/png"), big_png),
    ];
    let response = harness.post_feedback(uid, &parts).await?;
    let status = response.status();
    let body: Value = response.json().await?;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "тело: {body:?}");
    let details = body["error"]["details"]
        .as_str()
        .ok_or("details отсутствует")?;
    assert!(details.contains("скриншот превышает"), "details: {details}");
    assert!(details.contains("5242880"), "details: {details}");
    // Строки в БД не появилось — валидация перед записью.
    let rows = harness.feedback_rows_for(uid).await?;
    assert_eq!(rows, 0);
    Ok(())
}
