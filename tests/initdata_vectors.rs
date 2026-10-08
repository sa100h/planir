//! P1-T1 · векторы и испытания проверки Telegram `initData`.
//!
//! Пять случаев из AC карты:
//! 1. валидный `initData` → `Ok` + разобранный `user`;
//! 2. истёкший `auth_date` (> 1 ч) → отказ;
//! 3. подделанная подпись → отказ;
//! 4. валидная подпись, но подменённый `user.id` → отказ;
//! 5. пустой/битый `initData` → отказ без паники.
//!
//! Плюс два интеграционных испытания axum-extractor'а [`plannir::auth::AuthUser`]
//! на реально поднятом сервере (заголовок без подписи → 401; валидный → 200).
//!
//! Токен бота — фикстура-заглушка (в репозитории секретов нет, §12 ТЗ).

use std::error::Error;
use std::net::SocketAddr;

use clap::Parser as _;
use plannir::auth::initdata::{InitDataError, sign_fields, verify_at};
use plannir::config::Config;
use plannir::state::AppState;
use sqlx::postgres::PgPoolOptions;
use tokio::net::TcpListener;

/// Токен-фикстура (не настоящий; в репозиторий секреты не попадают).
const TOKEN: &str = "123456:TEST-FIXTURE-TOKEN";

/// Время «сейчас» в испытаниях — фиксированное, чтобы не зависеть от часов.
const NOW: i64 = 1_800_000_000;

const UNUSED_PG: &str = "postgres://unused:unused@127.0.0.1:5432/unused";
const UNREACHABLE_REDIS: &str = "redis://127.0.0.1:1";

/// Percent-кодирование значения так, как это делает Telegram.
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

/// Собрать `initData`: поля кодируются, подпись считается по декодированным.
fn build_init_data(fields: &[(&str, &str)]) -> Result<String, Box<dyn Error>> {
    let hash = sign_fields(fields, TOKEN)?;
    let mut parts: Vec<String> = fields
        .iter()
        .map(|(key, value)| format!("{}={}", enc(key), enc(value)))
        .collect();
    parts.push(format!("hash={hash}"));
    Ok(parts.join("&"))
}

fn user_json(id: i64) -> String {
    format!(r#"{{"id":{id},"first_name":"Owner","username":"testuser","language_code":"ru"}}"#)
}

fn valid_fields(id: i64) -> Vec<(String, String)> {
    vec![
        ("auth_date".to_owned(), NOW.to_string()),
        ("query_id".to_owned(), "AAF".to_owned()),
        ("user".to_owned(), user_json(id)),
    ]
}

fn build(fields: &[(String, String)]) -> Result<String, Box<dyn Error>> {
    let refs: Vec<(&str, &str)> = fields
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    build_init_data(&refs)
}

#[test]
fn valid_init_data_is_accepted() -> Result<(), Box<dyn Error>> {
    let init_data = build(&valid_fields(42))?;
    let verified = verify_at(&init_data, TOKEN, NOW)?;

    assert_eq!(verified.user.id, 42);
    assert_eq!(verified.user.first_name, "Owner");
    assert_eq!(verified.user.username.as_deref(), Some("testuser"));
    assert_eq!(verified.auth_date, NOW);
    assert_eq!(verified.query_id.as_deref(), Some("AAF"));
    assert!(!verified.is_expired_at(NOW));
    Ok(())
}

#[test]
fn expired_auth_date_is_rejected() -> Result<(), Box<dyn Error>> {
    let mut fields = valid_fields(42);
    fields[0].1 = (NOW - 3_600 - 1).to_string();
    let init_data = build(&fields)?;

    assert_eq!(
        verify_at(&init_data, TOKEN, NOW),
        Err(InitDataError::Expired),
        "подпись старше TTL должна отклоняться"
    );
    Ok(())
}

#[test]
fn tampered_signature_is_rejected() -> Result<(), Box<dyn Error>> {
    let init_data = build(&valid_fields(42))?;
    let tampered = flip_last_hash_nibble(&init_data)?;

    assert_eq!(
        verify_at(&tampered, TOKEN, NOW),
        Err(InitDataError::BadSignature)
    );
    Ok(())
}

#[test]
fn swapped_user_id_is_rejected() -> Result<(), Box<dyn Error>> {
    // Подпись считается для пользователя 42, затем `user` подменяется на 43 —
    // подпись перестаёт сходиться, хотя `initData` выглядит правдоподобно.
    let init_data = build(&valid_fields(42))?;
    let swapped = init_data.replace(&enc(&user_json(42)), &enc(&user_json(43)));
    assert_ne!(init_data, swapped, "подмена не применилась");

    assert_eq!(
        verify_at(&swapped, TOKEN, NOW),
        Err(InitDataError::BadSignature)
    );
    Ok(())
}

#[test]
fn empty_and_malformed_init_data_are_rejected_without_panic() {
    assert_eq!(verify_at("", TOKEN, NOW), Err(InitDataError::Empty));
    assert_eq!(verify_at("   ", TOKEN, NOW), Err(InitDataError::Empty));
    // Нет hash.
    assert_eq!(
        verify_at("auth_date=1&user=%7B%7D", TOKEN, NOW),
        Err(InitDataError::MissingHash)
    );
    // hash не hex.
    assert_eq!(
        verify_at("auth_date=1&hash=zz", TOKEN, NOW),
        Err(InitDataError::BadSignature)
    );
    // Подпись верна, но auth_date из будущего.
    let mut fields = valid_fields(42);
    fields[0].1 = (NOW + 3_600).to_string();
    if let Ok(init_data) = build(&fields) {
        assert_eq!(
            verify_at(&init_data, TOKEN, NOW),
            Err(InitDataError::InvalidAuthDate)
        );
    }
    // Пустой user.
    let mut fields = valid_fields(42);
    fields[2].1 = "{}".to_owned();
    if let Ok(init_data) = build(&fields) {
        assert_eq!(
            verify_at(&init_data, TOKEN, NOW),
            Err(InitDataError::InvalidUser)
        );
    }
}

/// Испортить последний символ `hash` (подпись перестаёт совпадать).
fn flip_last_hash_nibble(init_data: &str) -> Result<String, Box<dyn Error>> {
    let mut out = String::with_capacity(init_data.len());
    for (index, part) in init_data.split('&').enumerate() {
        if index > 0 {
            out.push('&');
        }
        if let Some(hash) = part.strip_prefix("hash=") {
            let mut bytes = hash.to_owned();
            let replacement = if bytes.ends_with('0') { '1' } else { '0' };
            bytes.pop();
            bytes.push(replacement);
            out.push_str("hash=");
            out.push_str(&bytes);
        } else {
            out.push_str(part);
        }
    }
    Ok(out)
}

// --- Интеграционные испытания extractor'а ---

/// Состояние приложения без обращения к PG/Redis (extractor их не использует).
fn state() -> Result<AppState, Box<dyn Error>> {
    let config = Config::parse_from([
        "plannir",
        "--database-url",
        UNUSED_PG,
        "--redis-url",
        UNREACHABLE_REDIS,
        "--telegram-bot-token",
        TOKEN,
    ]);
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_lazy(UNUSED_PG)?;
    let redis = redis::Client::open(UNREACHABLE_REDIS)?;
    Ok(AppState::new(config, pool, redis))
}

/// Роутер с одним защищённым маршрутом.
fn router(state: AppState) -> axum::Router {
    use axum::routing::get;

    #[derive(serde::Serialize)]
    struct Me {
        id: i64,
    }

    async fn me(user: plannir::auth::AuthUser) -> axum::Json<Me> {
        axum::Json(Me { id: user.id })
    }

    axum::Router::new().route("/me", get(me)).with_state(state)
}

async fn spawn(state: AppState) -> Result<SocketAddr, Box<dyn Error>> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let app = router(state);
    tokio::spawn(async move {
        if let Err(err) = axum::serve(listener, app).await {
            eprintln!("сервер остановлен: {err}");
        }
    });
    Ok(addr)
}

#[tokio::test]
async fn extractor_rejects_request_without_signature() -> Result<(), Box<dyn Error>> {
    let addr = spawn(state()?).await?;

    let response = reqwest::Client::new()
        .get(format!("http://{addr}/me"))
        .send()
        .await?;
    assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);

    let response = reqwest::Client::new()
        .get(format!("http://{addr}/me"))
        .header("x-telegram-init-data", "auth_date=1&hash=zz")
        .send()
        .await?;
    assert_eq!(response.status(), reqwest::StatusCode::UNAUTHORIZED);
    Ok(())
}

#[tokio::test]
async fn extractor_accepts_valid_signature() -> Result<(), Box<dyn Error>> {
    let addr = spawn(state()?).await?;
    // Подпись на свежее время: `verify` берёт настоящее «сейчас».
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(NOW);
    let fields = vec![
        ("auth_date".to_owned(), now.to_string()),
        ("user".to_owned(), user_json(777)),
    ];
    let init_data = build(&fields)?;

    let response = reqwest::Client::new()
        .get(format!("http://{addr}/me"))
        .header("x-telegram-init-data", init_data)
        .send()
        .await?;

    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let body: serde_json::Value = response.json().await?;
    assert_eq!(body["id"], 777);
    Ok(())
}
