//! ВРЕМЕННАЯ проба ревьюера (карта t_694ea05f). В репозиторий не коммитится.
//!
//! Печатает таблицу «случай → статус + Content-Type + нормализованное тело»
//! для успешных путей, доменных ошибок и отказов разбора тела. Один и тот же
//! файл прогоняется на ревизии исполнителя и на `main` — выводы сравниваются.

use std::error::Error;
use std::net::SocketAddr;
use std::time::Duration;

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

const TOKEN: &str = "123456:TEST-FIXTURE-TOKEN";

fn database_url() -> String {
    if let Ok(url) = std::env::var("DATABASE_URL") {
        return url;
    }
    let user = std::env::var("PG_USER").unwrap_or_else(|_| "planner".to_string());
    let password = std::env::var("PG_PASSWORD").unwrap_or_default();
    format!("postgres://{user}:{password}@127.0.0.1:5432/planner")
}

fn enc(value: &str) -> String {
    let mut out = String::new();
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*'
            | b'\'' | b'(' | b')' => out.push(*byte as char),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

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
    let redis = "redis://127.0.0.1:1".to_owned();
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

    /// Сырой запрос: свой Content-Type (или его отсутствие) и своё тело.
    async fn raw(
        &self,
        method: Method,
        path: &str,
        uid: i64,
        content_type: Option<&str>,
        body: &'static str,
    ) -> Result<reqwest::Response, Box<dyn Error>> {
        let mut request = self
            .client
            .request(method, self.url(path))
            .header(INIT_DATA_HEADER, self.init_data(uid)?);
        if let Some(ct) = content_type {
            request = request.header("content-type", ct);
        }
        Ok(request.body(body).send().await?)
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

    async fn consented_user(&self, uid: i64) -> Result<Uuid, Box<dyn Error>> {
        self.user_row(uid, true).await
    }
}

/// UUID/метки времени → плейсхолдеры, чтобы выводы ревизий были сравнимы.
fn norm(value: &Value) -> Value {
    match value {
        Value::String(s) => {
            let uuid_like = s.len() == 36 && s.chars().filter(|c| *c == '-').count() == 4;
            let ts_like = s.len() >= 20 && s.contains('T') && s.ends_with('Z');
            if uuid_like {
                json!("<uuid>")
            } else if ts_like {
                json!("<ts>")
            } else {
                Value::String(s.clone())
            }
        }
        Value::Array(items) => Value::Array(items.iter().map(norm).collect()),
        Value::Object(map) => {
            Value::Object(map.iter().map(|(k, v)| (k.clone(), norm(v))).collect())
        }
        other => other.clone(),
    }
}

async fn report(name: &str, response: reqwest::Response) -> Result<(), Box<dyn Error>> {
    let status = response.status().as_u16();
    let ct = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("<нет>")
        .to_owned();
    let text = response.text().await?;
    let body = match serde_json::from_str::<Value>(&text) {
        Ok(value) => norm(&value).to_string(),
        Err(_) => format!("<не JSON: {} байт, начало: {:?}>", text.len(), &text.chars().take(60).collect::<String>()),
    };
    println!("CASE {name} status={status} ct={ct} body={body}");
    Ok(())
}

/// Запрос с `Transfer-Encoding: chunked` (длина тела неизвестна заранее) —
/// сырой TCP: reqwest всегда ставит `Content-Length`.
async fn chunked_request(
    app: &Harness,
    uid: i64,
    method: &str,
    path: &str,
    content_type: &str,
    chunks: &[String],
) -> Result<(u16, String), Box<dyn Error>> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let mut stream = tokio::net::TcpStream::connect(app.addr).await?;
    let init = app.init_data(uid)?;
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {}\r\nContent-Type: {content_type}\r\n\
         Transfer-Encoding: chunked\r\n{INIT_DATA_HEADER}: {init}\r\nConnection: close\r\n\r\n",
        app.addr
    );
    stream.write_all(head.as_bytes()).await?;
    for chunk in chunks {
        stream
            .write_all(format!("{:x}\r\n", chunk.len()).as_bytes())
            .await?;
        stream.write_all(chunk.as_bytes()).await?;
        stream.write_all(b"\r\n").await?;
    }
    stream.write_all(b"0\r\n\r\n").await?;

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await?;
    let text = String::from_utf8_lossy(&raw).to_string();
    let status = text
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(0);
    Ok((status, text))
}

#[tokio::test]
async fn review_probe_p2t2c() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    // ---------- отказы разбора тела: tasks ----------
    report(
        "T1_malformed_json",
        app.raw(Method::POST, "/api/v1/tasks", uid, Some("application/json"), "{\"title\": ")
            .await?,
    )
    .await?;
    report(
        "T2_wrong_ct_text_plain",
        app.raw(
            Method::POST,
            "/api/v1/tasks",
            uid,
            Some("text/plain"),
            "{\"title\": \"через текст\"}",
        )
        .await?,
    )
    .await?;
    report(
        "T3_no_content_type",
        app.raw(
            Method::POST,
            "/api/v1/tasks",
            uid,
            None,
            "{\"title\": \"без заголовка\"}",
        )
        .await?,
    )
    .await?;
    report(
        "T4_ct_with_charset",
        app.raw(
            Method::POST,
            "/api/v1/tasks",
            uid,
            Some("application/json; charset=utf-8"),
            "{\"title\": \"Задача через charset\"}",
        )
        .await?,
    )
    .await?;
    report(
        "T5_missing_title",
        app.call(Method::POST, "/api/v1/tasks", uid, Some(json!({"status": "todo"})))
            .await?,
    )
    .await?;
    report(
        "T6_empty_title",
        app.call(Method::POST, "/api/v1/tasks", uid, Some(json!({"title": ""})))
            .await?,
    )
    .await?;
    report(
        "T7_null_title",
        app.call(Method::POST, "/api/v1/tasks", uid, Some(json!({"title": null})))
            .await?,
    )
    .await?;
    report(
        "T8_unknown_field_type_status_int",
        app.call(
            Method::POST,
            "/api/v1/tasks",
            uid,
            Some(json!({"title": "Тип не тот", "priority": "высокий"})),
        )
        .await?,
    )
    .await?;

    // Рабочая задача для проверки успешных путей и null-семантики.
    let created = app
        .call(
            Method::POST,
            "/api/v1/tasks",
            uid,
            Some(json!({"title": "Проба ревьюера", "description": "описание",
                        "tags": ["проба"], "priority": 2})),
        )
        .await?;
    let created_status = created.status().as_u16();
    let created_body: Value = created.json().await?;
    let task_id = created_body["id"].as_str().unwrap_or_default().to_owned();
    println!(
        "CASE T9_create_ok status={created_status} body={}",
        norm(&created_body)
    );

    report(
        "T10_list_ok",
        app.call(Method::GET, "/api/v1/tasks", uid, None).await?,
    )
    .await?;
    report(
        "T11_update_remove_description_due",
        app.call(
            Method::PUT,
            &format!("/api/v1/tasks/{task_id}"),
            uid,
            Some(json!({"description": null, "dueAt": null})),
        )
        .await?,
    )
    .await?;
    report(
        "T12_update_null_title_tags_priority",
        app.call(
            Method::PUT,
            &format!("/api/v1/tasks/{task_id}"),
            uid,
            Some(json!({"title": null, "tags": null, "priority": null})),
        )
        .await?,
    )
    .await?;
    report(
        "T13_unknown_task_id",
        app.call(
            Method::GET,
            &format!("/api/v1/tasks/{}", Uuid::new_v4()),
            uid,
            None,
        )
        .await?,
    )
    .await?;
    report(
        "T14_bad_task_id",
        app.call(Method::GET, "/api/v1/tasks/не-идентификатор", uid, None)
            .await?,
    )
    .await?;
    report(
        "T15_status_change_ok",
        app.call(
            Method::PATCH,
            &format!("/api/v1/tasks/{task_id}/status"),
            uid,
            Some(json!({"status": "done"})),
        )
        .await?,
    )
    .await?;
    report(
        "T16_status_change_conflict",
        app.call(
            Method::PATCH,
            &format!("/api/v1/tasks/{task_id}/status"),
            uid,
            Some(json!({"status": "todo"})),
        )
        .await?,
    )
    .await?;
    report(
        "T17_status_change_bad_value",
        app.call(
            Method::PATCH,
            &format!("/api/v1/tasks/{task_id}/status"),
            uid,
            Some(json!({"status": "чепуха"})),
        )
        .await?,
    )
    .await?;
    report(
        "T18_query_bad_limit",
        app.call(Method::GET, "/api/v1/tasks?limit=abc", uid, None)
            .await?,
    )
    .await?;

    // Согласие не выдано → 403 + consentUrl.
    let uid_no_consent = unique_uid();
    app.user_row(uid_no_consent, false).await?;
    report(
        "T19_no_consent_list",
        app.call(Method::GET, "/api/v1/tasks", uid_no_consent, None)
            .await?,
    )
    .await?;

    // ---------- me ----------
    report(
        "M1_me_ok",
        app.call(Method::GET, "/api/v1/me", uid, None).await?,
    )
    .await?;
    report(
        "M2_put_me_ok",
        app.call(
            Method::PUT,
            "/api/v1/me",
            uid,
            Some(json!({"tzOffsetMinutes": 180, "reminderOffsetMin": 60})),
        )
        .await?,
    )
    .await?;
    report(
        "M3_put_me_bad_tz",
        app.call(
            Method::PUT,
            "/api/v1/me",
            uid,
            Some(json!({"tzOffsetMinutes": 9999})),
        )
        .await?,
    )
    .await?;
    report(
        "M4_put_me_bad_type",
        app.call(
            Method::PUT,
            "/api/v1/me",
            uid,
            Some(json!({"reminderOffsetMin": "час"})),
        )
        .await?,
    )
    .await?;
    report(
        "M5_put_me_malformed",
        app.raw(Method::PUT, "/api/v1/me", uid, Some("application/json"), "{} trailing")
            .await?,
    )
    .await?;
    report(
        "M6_put_me_empty_body",
        app.raw(Method::PUT, "/api/v1/me", uid, Some("application/json"), "")
            .await?,
    )
    .await?;
    report(
        "M7_put_me_wrong_ct",
        app.raw(Method::PUT, "/api/v1/me", uid, Some("text/plain"), "{}")
            .await?,
    )
    .await?;

    // ---------- calendars ----------
    report(
        "C1_create_calendar_ok",
        app.call(
            Method::POST,
            "/api/v1/calendars",
            uid,
            Some(json!({"provider": "caldav", "baseUrl": "https://caldav.example.com",
                        "username": "testuser", "secret": "app-password-заглушка"})),
        )
        .await?,
    )
    .await?;
    report(
        "C2_create_calendar_validation",
        app.call(
            Method::POST,
            "/api/v1/calendars",
            uid,
            Some(json!({"provider": "google", "baseUrl": "", "username": "", "secret": ""})),
        )
        .await?,
    )
    .await?;
    report(
        "C3_create_calendar_wrong_ct",
        app.raw(
            Method::POST,
            "/api/v1/calendars",
            uid,
            Some("text/plain"),
            "{\"provider\":\"caldav\"}",
        )
        .await?,
    )
    .await?;
    report(
        "C4_list_calendars_ok",
        app.call(Method::GET, "/api/v1/calendars", uid, None)
            .await?,
    )
    .await?;

    // ---------- confirmations ----------
    report(
        "F1_fields_empty_text",
        app.call(
            Method::POST,
            &format!("/api/v1/confirmations/{}/fields", Uuid::new_v4()),
            uid,
            Some(json!({"text": "   "})),
        )
        .await?,
    )
    .await?;
    report(
        "F2_fields_malformed",
        app.raw(
            Method::POST,
            &format!("/api/v1/confirmations/{}/fields", Uuid::new_v4()),
            uid,
            Some("application/json"),
            "{\"text\": ",
        )
        .await?,
    )
    .await?;

    // ---------- voice (multipart; маршрут с телом, но не JsonBody) ----------
    report(
        "V1_voice_wrong_ct_json",
        app.raw(Method::POST, "/api/v1/voice", uid, Some("application/json"), "{}")
            .await?,
    )
    .await?;
    report(
        "V2_voice_multipart_without_boundary",
        app.raw(
            Method::POST,
            "/api/v1/voice",
            uid,
            Some("multipart/form-data"),
            "garbage",
        )
        .await?,
    )
    .await?;
    report(
        "V3_voice_no_content_type",
        app.raw(Method::POST, "/api/v1/voice", uid, None, "garbage")
            .await?,
    )
    .await?;

    // ---------- тело больше лимита (128 КБ) ----------
    let big = format!("{{\"title\": \"{}\"}}", "я".repeat(200 * 1024));
    let big: &'static str = Box::leak(big.into_boxed_str());
    report(
        "T20_oversized_body",
        app.raw(
            Method::POST,
            "/api/v1/tasks",
            uid,
            Some("application/json"),
            big,
        )
        .await?,
    )
    .await?;

    // ---------- тело неизвестной длины (chunked) ----------
    let big_chunks = vec!["я".repeat(64 * 1024); 4];
    for (name, method, path, content_type, chunks) in [
        (
            "CH1_chunked_small_ok",
            "POST",
            "/api/v1/tasks",
            "application/json",
            vec![
                "{\"title\": \"Задача ".to_owned(),
                "через чанки\"}".to_owned(),
            ],
        ),
        (
            "CH2_chunked_oversized_tasks",
            "POST",
            "/api/v1/tasks",
            "application/json",
            big_chunks.clone(),
        ),
        (
            "CH3_chunked_oversized_me",
            "PUT",
            "/api/v1/me",
            "application/json",
            big_chunks.clone(),
        ),
        (
            "CH4_chunked_oversized_voice",
            "POST",
            "/api/v1/voice",
            "multipart/form-data; boundary=xyz",
            big_chunks.clone(),
        ),
        (
            "CH5_chunked_oversized_healthz",
            "GET",
            "/healthz",
            "application/json",
            big_chunks.clone(),
        ),
        (
            "CH6_chunked_oversized_calendars",
            "POST",
            "/api/v1/calendars",
            "application/json",
            big_chunks.clone(),
        ),
        (
            "CH7_chunked_oversized_get_tasks",
            "GET",
            "/api/v1/tasks?limit=1",
            "application/json",
            big_chunks,
        ),
    ] {
        let (status, raw) =
            chunked_request(&app, uid, method, path, content_type, &chunks).await?;
        let head = raw
            .split("\r\n\r\n")
            .next()
            .unwrap_or_default()
            .replace("\r\n", " | ");
        let payload = raw.split("\r\n\r\n").nth(1).unwrap_or_default().to_owned();
        println!(
            "CASE {name} status={status} head={head} body={:?}",
            &payload.chars().take(140).collect::<String>()
        );
    }

    Ok(())
}
