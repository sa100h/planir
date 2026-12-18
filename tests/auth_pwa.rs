//! 0.6.0-1 · испытания PWA-входа по коду из бота (ТЗ §3).
//!
//! Поднимают настоящий роутер приложения на эфемерном порту (с `ConnectInfo`,
//! как в `src/bin/server.rs`) и ходят в него HTTP-клиентом, не доверяя боту:
//! одобрение заявки моделируется UPDATE'ом строки `pwa_login_requests`.
//!
//! Сценарии (ТЗ §3.6):
//! - полный цикл: start → status(pending) → approve → status(approved) →
//!   Bearer → /api/v1/me → logout → 401;
//! - rejected → status rejected без токена;
//! - expired → status expired без токена;
//! - неизвестный request_id → 404;
//! - повторный status → consumed без токена;
//! - foreign DELETE device → 404, свой DELETE device → 204;
//! - Bearer просрочен (180+ дней) → 401;
//! - rate-limit start: 10/час по IP → 429 на 11-м (только с живым Redis).
//!
//! PostgreSQL нужен живой (миграции + данные); Redis — только для испытания
//! лимита 429 (без него — пропуск с причиной). Если стенда нет — испытание
//! пропускается, а `cargo test` без стенда не падает (AGENTS.md).
//!
//! ```text
//! $ DATABASE_URL='postgres:///planner?host=/var/run/postgresql&user=$USER' \
//!   REDIS_URL='redis://127.0.0.1:6379' cargo test --test auth_pwa
//! ```
//!
//! Каждый тест ходит с уникальным IP (`X-Forwarded-For`, loopback доверен
//! в конфиге) — ключи лимита не конфликтуют между прогонами, а uid — уникален
//! по UUID. Строки в БД остаются (как в tests/feedback_api.rs).

use std::error::Error;
use std::net::SocketAddr;
use std::time::Duration;

use axum::http::StatusCode;
use clap::Parser as _;
use plannir::config::Config;
use plannir::http::router;
use plannir::state::AppState;
use reqwest::Client;
use serde_json::{Value, json};
use sqlx::Row;
use sqlx::postgres::{PgPool, PgPoolOptions};
use tokio::net::TcpListener;
use uuid::Uuid;

/// Uid пользователя в фикстурах (положительный, далеко от настоящих).
fn unique_uid() -> i64 {
    let random = Uuid::new_v4().as_u128() % 999_999;
    9_300_000_000 + random as i64
}

/// Уникальный IP испытания — свой субъект лимита на каждый прогон.
fn unique_ip() -> String {
    let bytes = Uuid::new_v4().into_bytes();
    format!(
        "10.{}.{}.{}",
        bytes[0] % 254 + 1,
        bytes[1] % 254 + 1,
        bytes[2] % 254 + 1
    )
}

/// Redis для испытаний. Если REDIS_URL не задан, пробуем 127.0.0.1:6379.
fn redis_url() -> String {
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

/// Жив? Проверяет Redis одним PING (короткий таймаут).
async fn redis_is_alive(client: &redis::Client) -> bool {
    match tokio::time::timeout(
        Duration::from_secs(2),
        client.get_multiplexed_async_connection(),
    )
    .await
    {
        Ok(Ok(mut conn)) => matches!(
            redis::cmd("PING").query_async::<String>(&mut conn).await,
            Ok(pong) if pong == "PONG"
        ),
        _ => false,
    }
}

/// Поднятая фикстура: настоящий роутер, `ConnectInfo`, PG-пул.
struct Harness {
    base: String,
    pool: PgPool,
    client: Client,
    redis_alive: bool,
}

impl Harness {
    /// Поднять стенд; `None` — PostgreSQL недоступен (испытание пропускается).
    async fn new() -> Result<Option<Self>, Box<dyn Error>> {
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
        let redis_client = redis::Client::open(redis.clone())?;
        let redis_alive = redis_is_alive(&redis_client).await;

        let argv: Vec<String> = vec![
            "plannir".to_owned(),
            "--database-url".to_owned(),
            url.clone(),
            "--redis-url".to_owned(),
            redis.clone(),
            // Пир испытаний — loopback: без доверия ему заголовок
            // X-Forwarded-For игнорируется и субъект лимита схлопывается.
            "--trusted-proxy-cidrs".to_owned(),
            "127.0.0.1/32".to_owned(),
            "--telegram-bot-username".to_owned(),
            "plannir_test_bot".to_owned(),
        ];
        let config = Config::parse_from(argv);

        let state = AppState::new(config, pool.clone(), redis_client);
        let app = router(state);

        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        tokio::spawn(async move {
            let svc = app.into_make_service_with_connect_info::<SocketAddr>();
            let _ = axum::serve(listener, svc).await;
        });

        Ok(Some(Self {
            base: format!("http://{addr}"),
            pool,
            client: Client::new(),
            redis_alive,
        }))
    }

    async fn start(&self, ip: &str, device_name: &str) -> (StatusCode, Value) {
        let resp = self
            .client
            .post(format!("{}/api/v1/auth/pwa/start", self.base))
            .header("X-Forwarded-For", ip)
            .json(&json!({ "device_name": device_name }))
            .send()
            .await
            .expect("start запрос не доставлен");
        let status = resp.status();
        let body: Value = resp.json().await.expect("start: тело ответа");
        (status, body)
    }

    async fn status(&self, ip: &str, request_id: &str) -> (StatusCode, Value) {
        let resp = self
            .client
            .get(format!(
                "{}/api/v1/auth/pwa/status?request_id={request_id}",
                self.base
            ))
            .header("X-Forwarded-For", ip)
            .send()
            .await
            .expect("status запрос не доставлен");
        let status = resp.status();
        let body: Value = resp.json().await.expect("status: тело ответа");
        (status, body)
    }

    async fn me(&self, token: Option<&str>) -> (StatusCode, Value) {
        let mut request = self.client.get(format!("{}/api/v1/me", self.base));
        if let Some(token) = token {
            request = request.header("Authorization", format!("Bearer {token}"));
        }
        let resp = request.send().await.expect("me запрос не доставлен");
        let status = resp.status();
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        (status, body)
    }

    async fn logout(&self, token: &str) -> StatusCode {
        let resp = self
            .client
            .post(format!("{}/api/v1/auth/pwa/logout", self.base))
            .header("Authorization", format!("Bearer {token}"))
            .send()
            .await
            .expect("logout запрос не доставлен");
        resp.status()
    }

    async fn devices(&self, token: &str) -> (StatusCode, Value) {
        let resp = self
            .client
            .get(format!("{}/api/v1/auth/pwa/devices", self.base))
            .header("Authorization", format!("Bearer {token}"))
            .send()
            .await
            .expect("devices запрос не доставлен");
        let status = resp.status();
        let body: Value = resp.json().await.expect("devices: тело ответа");
        (status, body)
    }

    async fn delete_device(&self, token: &str, device_id: &str) -> StatusCode {
        let resp = self
            .client
            .delete(format!("{}/api/v1/auth/pwa/devices/{device_id}", self.base))
            .header("Authorization", format!("Bearer {token}"))
            .send()
            .await
            .expect("delete device запрос не доставлен");
        resp.status()
    }
}

/// Смоделировать одобрение заявки ботом (callback `pwa:ok:<uuid>`).
async fn approve(h: &Harness, request_id: Uuid, uid: i64) {
    let rows = sqlx::query(
        "UPDATE pwa_login_requests SET status = 'approved', tg_user_id = $1, approved_at = now() WHERE id = $2 AND status = 'pending'",
    )
    .bind(uid)
    .bind(request_id)
    .execute(&h.pool)
    .await
    .expect("approve update");
    assert_eq!(
        rows.rows_affected(),
        1,
        "заявка должна существовать в pending"
    );
}

#[tokio::test]
async fn full_cycle_start_approve_token_me_logout_401() {
    let Some(h) = Harness::new().await.unwrap() else {
        return;
    };
    let ip = unique_ip();
    let uid = unique_uid();
    let device_name = format!("Тест iPhone {}", &Uuid::new_v4().to_string()[..8]);

    // start
    let (status, body) = h.start(&ip, &device_name).await;
    assert_eq!(status, StatusCode::CREATED, "start: {body}");
    let request_id = body["request_id"].as_str().unwrap().to_owned();
    let code = body["code"].as_str().unwrap().to_owned();
    assert_eq!(code.len(), 6, "код должен быть 6 цифр");
    assert!(code.chars().all(|c| c.is_ascii_digit()));
    let deep_link = body["deep_link"].as_str().unwrap().to_owned();
    assert!(
        deep_link.contains(&format!("pwa_{request_id}")),
        "deep link содержит request_id: {deep_link}"
    );
    assert!(deep_link.starts_with("https://t.me/plannir_test_bot"));
    assert_eq!(body["bot_username"], "plannir_test_bot");
    assert_eq!(body["poll_interval"], 2);

    // status → pending
    let (status, body) = h.status(&ip, &request_id).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "pending");
    assert!(body["token"].is_null());

    // approve (бот одобрил)
    approve(&h, Uuid::parse_str(&request_id).unwrap(), uid).await;

    // status → approved + токен
    let (status, body) = h.status(&ip, &request_id).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "approved");
    let token = body["token"].as_str().unwrap().to_owned();
    assert!(token.len() >= 40, "токен 32 байта → 43 символа base64url");
    assert_eq!(body["device_name"], device_name);

    // повторный status → consumed, без токена
    let (status, body) = h.status(&ip, &request_id).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "consumed");
    assert!(body["token"].is_null());

    // устройство создано, last_seen_at свеж
    let (status, body) = h.devices(&token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["devices"].as_array().unwrap().len(), 1);
    let device_id = body["devices"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(body["devices"][0]["current"], true);
    assert_eq!(body["devices"][0]["device_name"], device_name);
    assert!(body["devices"][0]["created_at"].is_string());
    assert!(body["devices"][0]["last_seen_at"].is_string());
    assert!(body["devices"][0].get("deviceName").is_none());

    // согласие → /api/v1/me
    sqlx::query("UPDATE users SET consent_at = now() WHERE tg_user_id = $1")
        .bind(uid)
        .execute(&h.pool)
        .await
        .expect("consent update");
    let (status, _body) = h.me(Some(&token)).await;
    assert_eq!(status, StatusCode::OK, "me по Bearer");

    // logout → 204; me → 401
    assert_eq!(h.logout(&token).await, StatusCode::NO_CONTENT);
    let (status, _body) = h.me(Some(&token)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "после logout — 401");

    // удаление своего устройства → 204 (повторный — 401 по экстрактору)
    // токен уже отозван, device её удалить нельзя: devices → 401.
    let (status, _body) = h.devices(&token).await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "devices после logout — 401"
    );
    // и прямой DELETE тоже 401 (токен отозван)
    assert_eq!(
        h.delete_device(&token, &device_id).await,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn rejected_and_expired_requests_return_no_token() {
    let Some(h) = Harness::new().await.unwrap() else {
        return;
    };
    let ip = unique_ip();

    // rejected
    let (_status, body) = h.start(&ip, "Тест отклонённый").await;
    let request_id = body["request_id"].as_str().unwrap().to_owned();
    sqlx::query(
        "UPDATE pwa_login_requests SET status = 'rejected' WHERE id = $1 AND status = 'pending'",
    )
    .bind(Uuid::parse_str(&request_id).unwrap())
    .execute(&h.pool)
    .await
    .expect("reject update");

    let (status, body) = h.status(&ip, &request_id).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "rejected");
    assert!(body["token"].is_null());

    // expired (pending, expires_at в прошлом)
    let (_status, body) = h.start(&ip, "Тест истёкший").await;
    let request_id2 = body["request_id"].as_str().unwrap().to_owned();
    sqlx::query(
        "UPDATE pwa_login_requests SET expires_at = now() - interval '1 hour' WHERE id = $1 AND status = 'pending'",
    )
    .bind(Uuid::parse_str(&request_id2).unwrap())
    .execute(&h.pool)
    .await
    .expect("expire update");

    let (status, body) = h.status(&ip, &request_id2).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "expired");
    assert!(body["token"].is_null());

    // неизвестный request_id → 404
    let (status, body) = h.status(&ip, &Uuid::new_v4().to_string()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "not_found");
}

#[tokio::test]
async fn foreign_device_delete_returns_404_and_own_delete_is_204() {
    let Some(h) = Harness::new().await.unwrap() else {
        return;
    };
    let ip = unique_ip();
    let uid_a = unique_uid();
    let uid_b = unique_uid();

    // Старт + approve для пользователя A
    let (_status, body) = h.start(&ip, "Тест устройство A").await;
    let request_id = body["request_id"].as_str().unwrap().to_owned();
    approve(&h, Uuid::parse_str(&request_id).unwrap(), uid_a).await;
    let (status, body) = h.status(&ip, &request_id).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "approved");
    let token_a = body["token"].as_str().unwrap().to_owned();

    // Старт + approve для пользователя B (тот же IP — свой запрос)
    let (_status, body) = h.start(&ip, "Тест устройство B").await;
    let request_id_b = body["request_id"].as_str().unwrap().to_owned();
    approve(&h, Uuid::parse_str(&request_id_b).unwrap(), uid_b).await;
    let (status, body) = h.status(&ip, &request_id_b).await;
    assert_eq!(status, StatusCode::OK);
    let token_b = body["token"].as_str().unwrap().to_owned();

    // A видит своё устройство (1)
    let (status, body) = h.devices(&token_a).await;
    assert_eq!(status, StatusCode::OK);
    let items = body["devices"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    // A не видит устройство B — у A одна строка в списке.
    assert_eq!(items.len(), 1, "у A только своё устройство");

    // B удаляет своё устройство → 204
    let (status, body) = h.devices(&token_b).await;
    assert_eq!(status, StatusCode::OK);
    let device_b = body["devices"][0]["id"].as_str().unwrap().to_owned();

    // A удаляет чужое устройство B → 404
    assert_eq!(
        h.delete_device(&token_a, &device_b).await,
        StatusCode::NOT_FOUND,
        "чужое устройство нельзя удалить — 404"
    );

    // Б — удаляет своё → 204
    assert_eq!(
        h.delete_device(&token_b, &device_b).await,
        StatusCode::NO_CONTENT
    );

    // Теперь устройств B нет; A всё ещё видит своё (1)
    let (status, body) = h.devices(&token_a).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["devices"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn bearer_device_older_than_180_days_is_rejected() {
    let Some(h) = Harness::new().await.unwrap() else {
        return;
    };
    let ip = unique_ip();
    let uid = unique_uid();
    let device_name = "Тест просроченный".to_owned();

    let (_status, body) = h.start(&ip, &device_name).await;
    let request_id = body["request_id"].as_str().unwrap().to_owned();
    approve(&h, Uuid::parse_str(&request_id).unwrap(), uid).await;
    let (status, body) = h.status(&ip, &request_id).await;
    assert_eq!(status, StatusCode::OK);
    let token = body["token"].as_str().unwrap().to_owned();

    // Устройство свежее — Bearer работает
    sqlx::query("UPDATE users SET consent_at = now() WHERE tg_user_id = $1")
        .bind(uid)
        .execute(&h.pool)
        .await
        .expect("consent update");
    let (status, _) = h.me(Some(&token)).await;
    assert_eq!(status, StatusCode::OK, "свежее устройство — 200");

    // Сдвигаем last_seen_at на 181 день назад → 401
    let user_row = sqlx::query("SELECT id FROM users WHERE tg_user_id = $1")
        .bind(uid)
        .fetch_one(&h.pool)
        .await
        .expect("user row");
    let user_id: Uuid = user_row.try_get("id").expect("user id");
    sqlx::query(
        "UPDATE pwa_devices SET last_seen_at = now() - interval '181 days', created_at = now() - interval '181 days' WHERE user_id = $1",
    )
    .bind(user_id)
    .execute(&h.pool)
    .await
    .expect("stale update");

    let (status, _) = h.me(Some(&token)).await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "просроченное устройство — 401"
    );
}

#[tokio::test]
async fn unknown_bearer_token_is_401() {
    let Some(h) = Harness::new().await.unwrap() else {
        return;
    };
    let unknown_token = "AAAABBBBCCCC".to_owned(); // 12 байт — формат невалидный, но Bearer передаётся
    let (status, _) = h.me(Some(&unknown_token)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "неизвестный токен → 401");
}

#[tokio::test]
async fn start_is_rate_limited_per_ip() {
    let Some(h) = Harness::new().await.unwrap() else {
        return;
    };
    if !h.redis_alive {
        eprintln!("[пропуск] Redis недоступен — лимит не проверяется");
        return;
    }
    let ip = unique_ip();
    let device_name = "Тест rate-limit".to_owned();

    // 10 разрешённых запросов
    for i in 0..10 {
        let (status, body) = h.start(&ip, &device_name).await;
        assert_eq!(status, StatusCode::CREATED, "запрос #{i}: {status} {body}");
    }

    // 11-й — 429
    let (status, body) = h.start(&ip, &device_name).await;
    assert_eq!(
        status,
        StatusCode::TOO_MANY_REQUESTS,
        "11-й запрос → 429: {body}"
    );
    assert_eq!(body["error"]["code"], "too_many_requests");
}
