//! 0.5.0-1 · ПРИЁМКА: форма ключа S3 `feedback/<id>/<uuid>.<ext>` и закрытие
//! анонимного доступа. Временный приёмочный тест — не в репозитории.

use std::error::Error;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use plannir::auth::INIT_DATA_HEADER;
use plannir::config::Config;
use plannir::state::AppState;
use plannir::storage::InMemoryStore;
use sqlx::postgres::PgPoolOptions;
use tokio::net::TcpListener;
use clap::Parser as _;
use uuid::Uuid;

const TOKEN: &str = "123456:TEST-FIXTURE-TOKEN";
const BOUNDARY: &str = "----accBoundary0501";

fn enc(value: &str) -> String {
    let mut out = String::new();
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => out.push(*byte as char),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn init_data(uid: i64) -> Result<String, Box<dyn Error>> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs();
    let user = format!(r#"{{"id":{uid},"first_name":"Owner","username":"testuser","language_code":"ru"}}"#);
    let auth_date = now.to_string();
    let hash = plannir::auth::initdata::sign_fields(
        &[("auth_date", auth_date.as_str()), ("user", user.as_str())],
        TOKEN,
    )?;
    Ok(format!(
        "auth_date={}&user={}&hash={hash}",
        enc(&auth_date), enc(&user)
    ))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    // --- stand up the app with a real PG pool + in-memory store (with storage)
    let url = "postgres:///planner?host=/var/run/postgresql&user=junai&dbname=planner";
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(Duration::from_secs(3))
        .connect(url)
        .await?;
    plannir::db::run_migrations(&pool).await?;

    let redis = "redis://127.0.0.1:6379";
    let storage = Arc::new(InMemoryStore::new());
    let argv = vec![
        "plannir".into(),
        "--database-url".into(), url.into(),
        "--redis-url".into(), redis.into(),
        "--telegram-bot-token".into(), TOKEN.into(),
    ];
    let config = Config::parse_from(argv);
    let mut state = AppState::new(config, pool.clone(), redis::Client::open(redis)?);
    state = state.with_storage(Some(storage.clone()));

    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let app = plannir::http::router(state);
    tokio::spawn(async move { let _ = axum::serve(listener, app).await; });

    let http = reqwest::Client::new();
    let base = format!("http://{}", addr);

    // seed two consented users
    for &uid in &[93001i64, 93002i64] {
        sqlx::query("INSERT INTO users (tg_user_id, consent_at) VALUES ($1, now()) ON CONFLICT (tg_user_id) DO UPDATE SET consent_at = now()")
            .bind(uid).execute(&pool).await?;
    }

    // --- 1) user 93001 creates a feedback WITH a png screenshot
    let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x06\x00\x00\x00\x1f\x15\xc4\x89\x00\x00\x00\nIDAT\x08\x99\x9d\x75\x00\x01\x00\x00\x05\x00\x01\r\x0c\x00\x00\x00\x00IEND\xaeB`\x82";
    // Owned bytes (String::into_bytes) — non-ASCII cannot live in a `b"..."` literal.
    let multipart_parts: Vec<(&str, Option<&str>, Option<&str>, Vec<u8>)> = vec![
        ("kind", None, None, b"bug".to_vec()),
        ("screen", None, None, b"matrix".to_vec()),
        ("title", None, None, b"заголовок заявки".as_bytes().to_vec()),
        ("body", None, None, b"текст заявки, достаточно длинный для проверки приёма".as_bytes().to_vec()),
        ("file", Some("screen.png"), Some("image/png"), png.to_vec()),
    ];
    let multipart = |parts: &[(&str, Option<&str>, Option<&str>, Vec<u8>)]| {
        let mut body = Vec::new();
        for (name, fname, ct, bytes) in parts {
            body.extend_from_slice(format!("--{}\r\n", BOUNDARY).as_bytes());
            if let Some(fnme) = fname {
                body.extend_from_slice(format!("Content-Disposition: form-data; name=\"{}\"; filename=\"{}\"\r\n", name, fnme).as_bytes());
            } else {
                body.extend_from_slice(format!("Content-Disposition: form-data; name=\"{}\"\r\n", name).as_bytes());
            }
            if let Some(ctt) = ct {
                body.extend_from_slice(format!("Content-Type: {}\r\n", ctt).as_bytes());
            }
            body.extend_from_slice(b"\r\n");
            body.extend_from_slice(bytes);
            body.extend_from_slice(b"\r\n");
        }
        body.extend_from_slice(format!("--{}--\r\n", BOUNDARY).as_bytes());
        body
    };
    let resp = http.post(format!("{}/api/v1/feedback", base))
        .header(INIT_DATA_HEADER, init_data(93001)?)
        .header(reqwest::header::CONTENT_TYPE, format!("multipart/form-data; boundary={BOUNDARY}"))
        .body(multipart(&multipart_parts))
        .send().await?;
    let create_status = resp.status();
    println!("[1] create WITH screenshot -> {}", create_status);
    assert!(create_status.is_success(), "expected 201, got {}", create_status);
    let created = resp.json::<serde_json::Value>().await?;
    let id: &str = created["data"]["id"].as_str().unwrap();
    let created_uuid = Uuid::parse_str(id).expect("data.id is a uuid");
    println!("[1] created id = {}", id);

    // --- 2) store: exactly one object, key == feedback/<id>/<uuid>.png
    let keys = storage.keys();
    println!("[2] stored object keys: {:?}", keys);
    assert_eq!(keys.len(), 1, "expected exactly 1 object stored");
    let key = &keys[0];
    let expected = format!("feedback/{}/{}.png", created_uuid, Uuid::new_v4().to_string());
    // We don't know the inner uuid, but the prefix must be feedback/<created-id>/ and ext must be png
    let prefix = format!("feedback/{}/**", created_uuid);
    let _ = expected;
    assert!(key.starts_with(&format!("feedback/{}/", created_uuid)), "key {} does not start with feedback/<id>/", key);
    assert!(key.ends_with(".png"), "key {} must end in .png", key);
    println!("[2] S3 object key correctly: {}  (prefix feedback/<created-id>/, ext .png)", key);

    // --- 3) anonymous (no initData) to /me/feedback -> 403
    let anon = http.get(format!("{}/api/v1/me/feedback", base)).send().await?.status();
    println!("[3] anonymous GET /me/feedback -> {} (expected 403)", anon);
    assert_eq!(anon, reqwest::StatusCode::FORBIDDEN, "anonymous /me/feedback must be 403");

    // --- 4) user 93002 (foreign) requesting 93001's screenshot -> 404
    let foreign = http.get(format!("{}/api/v1/me/feedback/{}/screenshot", base, id))
        .header(INIT_DATA_HEADER, init_data(93002)?)
        .send().await?.status();
    println!("[4] foreign user GET /me/feedback/{}/screenshot -> {} (expected 404)", id, foreign);
    assert_eq!(foreign, reqwest::StatusCode::NOT_FOUND, "foreign screenshot must be 404");

    // --- 5) their own screenshot for 93001 -> 200 + image
    let mine = http.get(format!("{}/api/v1/me/feedback/{}/screenshot", base, id))
        .header(INIT_DATA_HEADER, init_data(93001)?)
        .send().await?;
    println!("[5] owner GET screenshot -> {} content-type={}", mine.status(), mine.headers().get("content-type").map(|v| v.to_str().unwrap()).unwrap_or("<none>"));
    assert_eq!(mine.status(), reqwest::StatusCode::OK);

    // --- 6) admin list / PATCH against a non-admin -> 403
    let admin_list = http.get(format!("{}/api/v1/admin/feedback", base))
        .header(INIT_DATA_HEADER, init_data(93001)?)
        .send().await?.status();
    println!("[6] non-admin GET /api/v1/admin/feedback -> {} (expected 403)", admin_list);
    assert_eq!(admin_list, reqwest::StatusCode::FORBIDDEN);

    println!("\nALL ACCEPTANCE CHECKS PASSED");
    Ok(())
}
