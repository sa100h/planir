//! P1-T3 · испытания лимитов запросов на живом Redis.
//!
//! Поднимают реальный axum-сервер на эфемерном порту и ходят в него
//! HTTP-клиентом — проверяется весь путь: middleware → Lua-скрипт → ответ.
//!
//! Redis нужен живой. Если стенда нет — испытание печатает причину и
//! пропускается: `cargo test` без стенда не должен падать (AGENTS.md;
//! `#[ignore]` в репозитории запрещён). PostgreSQL лимитеру не нужен — пул
//! создаётся `connect_lazy`.
//!
//! Локально: `podman run -d --name rl-redis -p 127.0.0.1:6379:6379 redis:7-alpine`.
//! В CI сервисы поднимает сама джоба `test`.
//!
//! Субъекты лимита в испытаниях уникальны (адрес клиента из UUID, свой uid для
//! пути с `AuthUser`), чтобы прогоны не влияли друг на друга: ключи в Redis
//! живут до конца окна. Чтобы уникальный адрес вообще попал в субъект, пир
//! испытаний (loopback) объявлен доверенным прокси — иначе заголовок
//! `X-Forwarded-For` не учитывается и субъект считается по адресу соединения.

use std::error::Error;
use std::net::SocketAddr;

use axum::extract::Request as AxumRequest;
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::Response;
use axum::routing::get;
use axum::{Json, Router};
use clap::Parser as _;
use plannir::auth::initdata::{TelegramUser, VerifiedInitData};
use plannir::auth::{AuthSource, AuthUser};
use plannir::config::Config;
use plannir::http::middleware::ratelimit as rl_middleware;
use plannir::ratelimit::Scope;
use plannir::state::AppState;
use serde_json::{Value, json};
use sqlx::postgres::{PgPool, PgPoolOptions};
use tokio::net::TcpListener;
use uuid::Uuid;

/// Заведомо недоступный Redis (loopback, порт 1).
const UNREACHABLE_REDIS: &str = "redis://127.0.0.1:1";
/// Строка PG, до которой соединение не устанавливается (`connect_lazy`).
const UNUSED_PG: &str = "postgres://unused:***@127.0.0.1:5432/unused";
/// Uid для испытания пути `AuthUser` (ключ чистится в начале испытания).
const TEST_UID: i64 = 9_000_001;

/// Адрес Redis для испытаний (по умолчанию — локальный).
fn redis_url() -> String {
    // Пустое значение — это «не задано»: иначе Client::open("") падает
    // с InvalidClientConfig и испытание валится вместо пропуска с причиной.
    std::env::var("REDIS_URL")
        .ok()
        .map(|url| url.trim().to_owned())
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| "redis://127.0.0.1:6379".to_string())
}

fn config(redis_url: &str) -> Config {
    Config::parse_from([
        "plannir",
        "--database-url",
        UNUSED_PG,
        "--redis-url",
        redis_url,
        // Пир испытаний — loopback. Без доверия ему заголовок X-Forwarded-For
        // игнорируется (карта доверенных прокси), и все испытания схлопываются
        // в один субъект лимита: уникальный адрес из `unique_ip()` не доходит.
        "--trusted-proxy-cidrs",
        "127.0.0.1/32",
    ])
}

/// Пул без установки соединения — лимитеру PostgreSQL не нужен.
fn lazy_pool(url: &str) -> Result<PgPool, Box<dyn Error>> {
    Ok(PgPoolOptions::new().max_connections(1).connect_lazy(url)?)
}

/// Отвечает ли Redis `PONG`.
async fn redis_is_alive(client: &redis::Client) -> bool {
    match client.get_multiplexed_async_connection().await {
        Ok(mut conn) => matches!(
            redis::cmd("PING").query_async::<String>(&mut conn).await,
            Ok(pong) if pong == "PONG"
        ),
        Err(_) => false,
    }
}

/// Состояние с живым Redis, либо `None` — тогда испытание пропускается.
async fn live_state() -> Result<Option<AppState>, Box<dyn Error>> {
    let url = redis_url();
    let client = redis::Client::open(url.clone())?;
    if !redis_is_alive(&client).await {
        eprintln!("[пропуск] Redis недоступен ({url})");
        eprintln!(
            "[пропуск] поднять стенд: podman run -d --name rl-redis -p 127.0.0.1:6379:6379 redis:7-alpine"
        );
        return Ok(None);
    }
    Ok(Some(AppState::new(
        config(&url),
        lazy_pool(UNUSED_PG)?,
        client,
    )))
}

/// Уникальный адрес клиента — свой субъект лимита на каждый прогон.
fn unique_ip() -> String {
    let bytes = Uuid::new_v4().into_bytes();
    format!("10.{}.{}.{}", bytes[0], bytes[1], bytes[2])
}

/// Подписка на логи: нужна там, где испытание проверяет содержимое журнала
/// (метрика hit и признак `ratelimit_fail_open`). Запускать с `--nocapture`.
fn init_tracing() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter("plannir=debug")
        .try_init();
}

async fn ok() -> Json<Value> {
    Json(json!({ "ok": true }))
}

/// Тестовый слой: кладёт [`AuthUser`] в расширения запроса.
///
/// В продакшене это делает auth-слой P1-T1 на бизнес-маршрутах; здесь слой нужен,
/// чтобы проверить, что лимит ключуется по `uid`, а не по адресу клиента.
async fn insert_auth_user(mut request: AxumRequest, next: Next) -> Response {
    let user = TelegramUser {
        id: TEST_UID,
        first_name: "Ильдар".to_owned(),
        last_name: None,
        username: None,
        language_code: None,
        is_premium: None,
    };
    let auth_user = AuthUser {
        id: TEST_UID,
        user: user.clone(),
        init_data: Some(VerifiedInitData {
            user: user.clone(),
            auth_date: 1_800_000_000,
            query_id: None,
        }),
        source: AuthSource::InitData,
        device_id: None,
    };
    request.extensions_mut().insert(auth_user);
    next.run(request).await
}

/// Роутер испытаний: `/voice` и `/api` с разными квотами, `/uid` — с `AuthUser`.
fn app(state: AppState) -> Router {
    let voice = rl_middleware::route_layer(
        Router::new().route("/voice", get(ok)),
        state.clone(),
        Scope::Voice,
    );
    let api = rl_middleware::route_layer(
        Router::new().route("/api", get(ok)),
        state.clone(),
        Scope::Api,
    );
    // Слой с `AuthUser` добавлен последним — значит, выполняется раньше лимитера.
    let with_uid = rl_middleware::route_layer(
        Router::new().route("/uid", get(ok)),
        state.clone(),
        Scope::Voice,
    )
    .layer(axum::middleware::from_fn(insert_auth_user));

    voice.merge(api).merge(with_uid).with_state(state)
}

/// Поднять сервер на эфемерном порту и вернуть его адрес.
async fn spawn(state: AppState) -> Result<SocketAddr, Box<dyn Error>> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let app = app(state);
    tokio::spawn(async move {
        // `ConnectInfo` обязателен: без него middleware лимита не видит адрес
        // соединения (в проде сервер поднимается так же) и субъект вырождается
        // в `anon:unknown` для всех запросов.
        let service = app.into_make_service_with_connect_info::<SocketAddr>();
        if let Err(err) = axum::serve(listener, service).await {
            eprintln!("сервер остановлен: {err}");
        }
    });
    Ok(addr)
}

/// Один запрос к пути испытаний от имени адреса `ip`.
async fn get_as(
    client: &reqwest::Client,
    addr: SocketAddr,
    path: &str,
    ip: &str,
) -> Result<reqwest::Response, Box<dyn Error>> {
    Ok(client
        .get(format!("http://{addr}{path}"))
        .header("x-forwarded-for", ip)
        .send()
        .await?)
}

/// TTL ключа в секундах (`-2` — ключа нет, `-1` — ключ вечный).
async fn key_ttl(state: &AppState, key: &str) -> Result<i64, Box<dyn Error>> {
    let mut conn = state.redis_connection().await?;
    Ok(redis::cmd("TTL").arg(key).query_async(&mut conn).await?)
}

#[tokio::test]
async fn quota_is_exhausted_then_429_with_retry_after() -> Result<(), Box<dyn Error>> {
    init_tracing();
    let Some(state) = live_state().await? else {
        return Ok(());
    };
    let addr = spawn(state).await?;
    let client = reqwest::Client::new();
    let ip = unique_ip();

    for attempt in 1..=10 {
        let response = get_as(&client, addr, "/voice", &ip).await?;
        assert_eq!(
            response.status(),
            StatusCode::OK,
            "запрос {attempt} должен пройти: квота voice — 10 за 5 мин"
        );
    }

    let response = get_as(&client, addr, "/voice", &ip).await?;
    assert_eq!(
        response.status(),
        StatusCode::TOO_MANY_REQUESTS,
        "11-й запрос в окне должен быть отклонён"
    );
    let retry_after = response
        .headers()
        .get("retry-after")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
        .unwrap_or_default();
    assert!(
        retry_after.parse::<u64>().unwrap_or(0) > 0,
        "Retry-After должен быть целым числом секунд > 0, получено {retry_after:?}"
    );

    let body: Value = response.json().await?;
    assert_eq!(body["error"]["code"], "too_many_requests");
    Ok(())
}

#[tokio::test]
async fn limit_key_has_ttl() -> Result<(), Box<dyn Error>> {
    let Some(state) = live_state().await? else {
        return Ok(());
    };
    let addr = spawn(state.clone()).await?;
    let ip = unique_ip();
    let key = format!("rl:anon:{ip}:api");

    let response = get_as(&reqwest::Client::new(), addr, "/api", &ip).await?;
    assert_eq!(response.status(), StatusCode::OK);

    let ttl = key_ttl(&state, &key).await?;
    assert!(
        ttl > 0,
        "у ключа {key} обязан быть TTL (получено {ttl}: -2 — ключа нет, -1 — вечный)"
    );
    assert!(
        ttl <= 300,
        "TTL не должен превышать окно области (получено {ttl})"
    );
    Ok(())
}

#[tokio::test]
async fn scopes_do_not_interfere() -> Result<(), Box<dyn Error>> {
    let Some(state) = live_state().await? else {
        return Ok(());
    };
    let addr = spawn(state).await?;
    let client = reqwest::Client::new();
    let ip = unique_ip();

    // Выжигаем квоту voice.
    for _ in 1..=10 {
        let response = get_as(&client, addr, "/voice", &ip).await?;
        assert_eq!(response.status(), StatusCode::OK);
    }
    let limited = get_as(&client, addr, "/voice", &ip).await?;
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);

    // Квота api у того же клиента не тронута.
    for attempt in 1..=3 {
        let response = get_as(&client, addr, "/api", &ip).await?;
        assert_eq!(
            response.status(),
            StatusCode::OK,
            "scope api не должен зависеть от voice (запрос {attempt})"
        );
    }
    Ok(())
}

#[tokio::test]
async fn clients_do_not_interfere() -> Result<(), Box<dyn Error>> {
    let Some(state) = live_state().await? else {
        return Ok(());
    };
    let addr = spawn(state).await?;
    let client = reqwest::Client::new();
    let (first, second) = (unique_ip(), unique_ip());

    for _ in 1..=10 {
        let response = get_as(&client, addr, "/voice", &first).await?;
        assert_eq!(response.status(), StatusCode::OK);
    }
    let limited = get_as(&client, addr, "/voice", &first).await?;
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);

    let other = get_as(&client, addr, "/voice", &second).await?;
    assert_eq!(
        other.status(),
        StatusCode::OK,
        "квота первого клиента не должна блокировать второго"
    );
    Ok(())
}

#[tokio::test]
async fn auth_user_uid_keys_the_limit() -> Result<(), Box<dyn Error>> {
    let Some(state) = live_state().await? else {
        return Ok(());
    };
    let key = format!("rl:uid:{TEST_UID}:voice");
    // Ключ мог остаться от предыдущего прогона (окно 5 мин) — чистим.
    {
        let mut conn = state.redis_connection().await?;
        let _: i64 = redis::cmd("DEL").arg(&key).query_async(&mut conn).await?;
    }

    let addr = spawn(state.clone()).await?;
    let client = reqwest::Client::new();

    for attempt in 1..=10 {
        let response = client.get(format!("http://{addr}/uid")).send().await?;
        assert_eq!(
            response.status(),
            StatusCode::OK,
            "запрос {attempt} с AuthUser должен пройти"
        );
    }
    let limited = client.get(format!("http://{addr}/uid")).send().await?;
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);

    let ttl = key_ttl(&state, &key).await?;
    assert!(
        ttl > 0,
        "лимит обязан ключеваться по uid ({key}), а не по адресу клиента: TTL={ttl}"
    );
    Ok(())
}

#[tokio::test]
async fn fail_open_when_redis_is_unavailable() -> Result<(), Box<dyn Error>> {
    init_tracing();
    // Стенд не нужен: проверяем именно поведение при недоступном Redis.
    let state = AppState::new(
        config(UNREACHABLE_REDIS),
        lazy_pool(UNUSED_PG)?,
        redis::Client::open(UNREACHABLE_REDIS)?,
    );
    let addr = spawn(state).await?;
    let client = reqwest::Client::new();
    let ip = unique_ip();

    // Больше квоты voice, но Redis недоступен —fail-open, все запросы проходят.
    for attempt in 1..=12 {
        let response = get_as(&client, addr, "/voice", &ip).await?;
        assert_eq!(
            response.status(),
            StatusCode::OK,
            "при недоступном Redis запрос {attempt} должен проходить (fail-open)"
        );
    }
    Ok(())
}
