//! P1-T2 · испытания профиля пользователя на живом PostgreSQL.
//!
//! Поднимают настоящий роутер приложения (`plannir::http::router`) на эфемерном
//! порту и ходят в него HTTP-клиентом с валидным Telegram `initData` — проверяется
//! весь путь: extractor `AuthUser` (P1-T1) → маршрут `me.rs` → SQLx → PostgreSQL.
//!
//! PostgreSQL нужен живой. Если стенда нет — испытание печатает причину и
//! пропускается: `cargo test` без стенда не должен падать (AGENTS.md; `#[ignore]`
//! в репозитории запрещён).
//!
//! Локально схема уже есть в БД `planner` хоста; строка подключения берётся из
//! `DATABASE_URL` (фоллбек — `PG_USER`/`PG_PASSWORD`, как в `tests/db_schema.rs`):
//!
//! ```text
//! $ DATABASE_URL='postgres:///planner?host=/var/run/postgresql&user=$USER' cargo test --test users_api
//! ```
//!
//! В CI сервисы поднимает сама джоба `test` (`.github/workflows/ci.yml`).
//!
//! Каждое испытание работает со своим `tg_user_id` (отрицательные числа —
//! пространство, свободное от настоящих Telegram id), поэтому прогоны
//! параллельны и не мешают друг другу.

use std::error::Error;
use std::net::SocketAddr;
use std::time::Duration;

use axum::http::StatusCode;
use clap::Parser as _;
use plannir::auth::INIT_DATA_HEADER;
use plannir::auth::initdata::sign_fields;
use plannir::config::Config;
use plannir::state::AppState;
use serde_json::{Value, json};
use sqlx::postgres::{PgPool, PgPoolOptions};
use tokio::net::TcpListener;
use uuid::Uuid;

/// Токен бота — фикстура-заглушка (в репозитории секретов нет, §12 ТЗ).
const TOKEN: &str = "123456:TEST-FIXTURE-TOKEN";

/// Redis маршрутам профиля не нужен: клиент создаётся, соединение не берётся.
const UNREACHABLE_REDIS: &str = "redis://127.0.0.1:1";

/// Строка подключения из `DATABASE_URL`, с фоллбеком на локальный `planner`.
///
/// Секреты читаются из окружения машины исполнителя и в репозиторий не попадают.
fn database_url() -> String {
    if let Ok(url) = std::env::var("DATABASE_URL") {
        return url;
    }
    let user = std::env::var("PG_USER")
        .unwrap_or_else(|_| std::env::var("USER").unwrap_or_else(|_| "postgres".to_string()));
    let password = std::env::var("PG_PASSWORD").unwrap_or_default();
    format!("postgres://{user}:{password}@127.0.0.1:5432/planner")
}

/// Percent-кодирование значения так, как это делает Telegram (см. P1-T1).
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

/// Стенд испытания: адрес живого сервера, пул и HTTP-клиент.
struct Harness {
    addr: SocketAddr,
    pool: PgPool,
    client: reqwest::Client,
}

/// Поднять приложение на живом PostgreSQL; `None` — стенда нет, испытание пропускается.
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
            eprintln!(
                "[пропуск] поднять стенд: podman-compose -f deploy/compose.yaml up -d; \
                 строку подключения задать через DATABASE_URL"
            );
            return Ok(None);
        }
    };

    // Миграции идемпотентны: применяются только отсутствующие.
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

/// Уникальный `tg_user_id` испытания (отрицательный — настоящие id положительны).
fn unique_uid() -> i64 {
    let random = Uuid::new_v4().as_u128() % 1_000_000_000;
    -((random as i64) + 1)
}

impl Harness {
    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    /// Валидный `initData` для `uid` со свежим `auth_date` (TTL подписи — 1 час).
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

    async fn get_me(&self, uid: i64) -> Result<reqwest::Response, Box<dyn Error>> {
        Ok(self
            .client
            .get(self.url("/api/v1/me"))
            .header(INIT_DATA_HEADER, self.init_data(uid)?)
            .send()
            .await?)
    }

    async fn put_me(&self, uid: i64, body: &Value) -> Result<reqwest::Response, Box<dyn Error>> {
        Ok(self
            .client
            .put(self.url("/api/v1/me"))
            .header(INIT_DATA_HEADER, self.init_data(uid)?)
            .json(body)
            .send()
            .await?)
    }

    async fn whoami(&self, uid: i64) -> Result<reqwest::Response, Box<dyn Error>> {
        Ok(self
            .client
            .post(self.url("/api/v1/auth/whoami"))
            .header(INIT_DATA_HEADER, self.init_data(uid)?)
            .send()
            .await?)
    }

    /// Сколько строк в `users` у этого `tg_user_id` (идемпотентность bootstrap).
    async fn rows(&self, uid: i64) -> Result<i64, Box<dyn Error>> {
        Ok(
            sqlx::query_scalar("SELECT count(*) FROM users WHERE tg_user_id = $1")
                .bind(uid)
                .fetch_one(&self.pool)
                .await?,
        )
    }

    /// Согласие даётся вручную: эндпоинта согласия в этой задаче нет (P3-T2).
    ///
    /// Строка создаётся, если её ещё нет (bootstrap мог не выполняться) — иначе
    /// `UPDATE` не затронул бы ни одной строки, а согласия бы не появилось.
    async fn grant_consent(&self, uid: i64) -> Result<(), Box<dyn Error>> {
        let affected = sqlx::query(
            "INSERT INTO users (tg_user_id, consent_at) VALUES ($1, now()) \
             ON CONFLICT (tg_user_id) DO UPDATE SET consent_at = now()",
        )
        .bind(uid)
        .execute(&self.pool)
        .await?
        .rows_affected();
        assert_eq!(affected, 1, "согласие должно лечь ровно в одну строку");
        Ok(())
    }

    async fn offset(&self, uid: i64) -> Result<i32, Box<dyn Error>> {
        Ok(
            sqlx::query_scalar("SELECT reminder_offset_min FROM users WHERE tg_user_id = $1")
                .bind(uid)
                .fetch_one(&self.pool)
                .await?,
        )
    }

    async fn notify_enabled(&self, uid: i64) -> Result<bool, Box<dyn Error>> {
        Ok(
            sqlx::query_scalar("SELECT notify_enabled FROM users WHERE tg_user_id = $1")
                .bind(uid)
                .fetch_one(&self.pool)
                .await?,
        )
    }

    /// Сдвиг таймзоны из строки `users` (P4-T4b).
    async fn tz_offset(&self, uid: i64) -> Result<i32, Box<dyn Error>> {
        Ok(
            sqlx::query_scalar("SELECT tz_offset_minutes FROM users WHERE tg_user_id = $1")
                .bind(uid)
                .fetch_one(&self.pool)
                .await?,
        )
    }

    async fn consent_is_null(&self, uid: i64) -> Result<bool, Box<dyn Error>> {
        Ok(
            sqlx::query_scalar::<_, Option<chrono::DateTime<chrono::Utc>>>(
                "SELECT consent_at FROM users WHERE tg_user_id = $1",
            )
            .bind(uid)
            .fetch_one(&self.pool)
            .await?
            .is_none(),
        )
    }
}

/// Тело ошибки разобрать в JSON (общая обёртка `AppError`).
async fn error_body(response: reqwest::Response) -> Result<Value, Box<dyn Error>> {
    Ok(response.json().await?)
}

#[tokio::test]
async fn no_init_data_is_401() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();

    // Без заголовка и с испорченной подписью — 401 на всех трёх маршрутах.
    for response in [
        app.client.get(app.url("/api/v1/me")).send().await?,
        app.client
            .put(app.url("/api/v1/me"))
            .header(INIT_DATA_HEADER, "auth_date=1&hash=zz")
            .json(&json!({ "reminderOffsetMin": 120 }))
            .send()
            .await?,
        app.client
            .post(app.url("/api/v1/auth/whoami"))
            .send()
            .await?,
    ] {
        assert_eq!(
            response.status(),
            StatusCode::UNAUTHORIZED,
            "запрос без валидного initData обязан получать 401"
        );
        let body = error_body(response).await?;
        assert_eq!(body["error"]["code"], "unauthorized");
    }

    // Отказ произошёл до обращения к БД: запись не создана.
    let with_header = app.init_data(uid)?;
    let response = app
        .client
        .get(app.url("/api/v1/me"))
        .header(INIT_DATA_HEADER, with_header)
        .send()
        .await?;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(app.rows(uid).await?, 1);
    Ok(())
}

#[tokio::test]
async fn bootstrap_is_idempotent_one_row() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();

    // Первый заход: запись создана, согласия нет → 403 со ссылкой на политику.
    let first = app.get_me(uid).await?;
    assert_eq!(first.status(), StatusCode::FORBIDDEN);
    let body = error_body(first).await?;
    assert_eq!(body["error"]["code"], "forbidden");
    assert_eq!(
        body["error"]["consentUrl"], "/privacy-policy",
        "403 обязан содержать ссылку на политику: {body}"
    );
    assert_eq!(
        app.rows(uid).await?,
        1,
        "bootstrap создаёт ровно одну строку"
    );
    assert!(
        app.consent_is_null(uid).await?,
        "bootstrap не выдаёт согласие автоматически"
    );

    // Повторный заход: дубля нет, поведение то же.
    let second = app.get_me(uid).await?;
    assert_eq!(second.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        app.rows(uid).await?,
        1,
        "повторный GET не создаёт вторую строку"
    );
    Ok(())
}

#[tokio::test]
async fn me_returns_profile_after_consent() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();

    assert_eq!(app.get_me(uid).await?.status(), StatusCode::FORBIDDEN);

    app.grant_consent(uid).await?;

    let response = app.get_me(uid).await?;
    assert_eq!(response.status(), StatusCode::OK);
    let body = error_body(response).await?;
    assert_eq!(body["tgUserId"], uid);
    assert_eq!(body["reminderOffsetMin"], 60, "дефолт из схемы");
    assert_eq!(body["notifyEnabled"], true);
    assert_eq!(body["tzOffsetMinutes"], 180, "дефолт таймзоны (+180, MSK)");
    assert!(body["consentAt"].is_string(), "consentAt заполнен: {body}");
    assert!(
        Uuid::parse_str(body["id"].as_str().unwrap_or_default()).is_ok(),
        "id — UUID: {body}"
    );
    Ok(())
}

#[tokio::test]
async fn put_requires_consent() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();

    let response = app
        .put_me(
            uid,
            &json!({ "reminderOffsetMin": 120, "notifyEnabled": false }),
        )
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::FORBIDDEN,
        "без согласия настройки не меняются"
    );

    assert_eq!(app.rows(uid).await?, 1);
    assert_eq!(app.offset(uid).await?, 60, "значение осталось дефолтным");
    assert!(app.notify_enabled(uid).await?, "флаг остался дефолтным");
    Ok(())
}

#[tokio::test]
async fn put_validates_offset() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.grant_consent(uid).await?;

    for bad in [10_081, -1] {
        let response = app
            .put_me(uid, &json!({ "reminderOffsetMin": bad }))
            .await?;
        assert_eq!(
            response.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "offset {bad} обязан отклоняться (422)"
        );
        let body = error_body(response).await?;
        assert_eq!(body["error"]["code"], "bad_request");
    }
    assert_eq!(
        app.offset(uid).await?,
        60,
        "отклонённые значения не записываются"
    );

    for good in [0, 10_080] {
        let response = app
            .put_me(uid, &json!({ "reminderOffsetMin": good }))
            .await?;
        assert_eq!(
            response.status(),
            StatusCode::OK,
            "offset {good} обязан приниматься"
        );
        let body = error_body(response).await?;
        assert_eq!(body["reminderOffsetMin"], good);
    }
    Ok(())
}

#[tokio::test]
async fn put_updates_settings_partially() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.grant_consent(uid).await?;

    // Оба поля.
    let response = app
        .put_me(
            uid,
            &json!({ "reminderOffsetMin": 120, "notifyEnabled": false }),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let body = error_body(response).await?;
    assert_eq!(body["reminderOffsetMin"], 120);
    assert_eq!(body["notifyEnabled"], false);

    // GET после PUT отдаёт то же.
    let body = error_body(app.get_me(uid).await?).await?;
    assert_eq!(body["reminderOffsetMin"], 120);
    assert_eq!(body["notifyEnabled"], false);

    // Частичное обновление: одно поле — второе не тронуто.
    let response = app.put_me(uid, &json!({ "notifyEnabled": true })).await?;
    assert_eq!(response.status(), StatusCode::OK);
    let body = error_body(response).await?;
    assert_eq!(body["notifyEnabled"], true);
    assert_eq!(body["reminderOffsetMin"], 120, "offset не сбросился");

    assert_eq!(app.offset(uid).await?, 120);
    assert!(app.notify_enabled(uid).await?);
    Ok(())
}

#[tokio::test]
async fn put_validates_tz_offset_and_updates_partially() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.grant_consent(uid).await?;

    // Дефолт из схемы — +180 (MSK).
    assert_eq!(app.tz_offset(uid).await?, 180);

    // Вне −1080..=1080 — 422 общей обёрткой, значение не пишется.
    for bad in [1_081, -1_081] {
        let response = app.put_me(uid, &json!({ "tzOffsetMinutes": bad })).await?;
        assert_eq!(
            response.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "сдвиг {bad} обязан отклоняться (422)"
        );
        let body = error_body(response).await?;
        assert_eq!(body["error"]["code"], "bad_request");
        assert_eq!(
            app.tz_offset(uid).await?,
            180,
            "отклонённое значение не записывается"
        );
    }

    // Границы диапазона принимаются.
    for good in [-1_080, 1_080] {
        let response = app.put_me(uid, &json!({ "tzOffsetMinutes": good })).await?;
        assert_eq!(response.status(), StatusCode::OK, "сдвиг {good} допустим");
        let body = error_body(response).await?;
        assert_eq!(body["tzOffsetMinutes"], good);
        assert_eq!(app.tz_offset(uid).await?, good);
    }

    // Частичное обновление: сдвиг держится, когда клиент меняет только его...
    let response = app.put_me(uid, &json!({ "tzOffsetMinutes": 600 })).await?;
    assert_eq!(response.status(), StatusCode::OK);
    let body = error_body(response).await?;
    assert_eq!(body["tzOffsetMinutes"], 600);
    assert_eq!(body["reminderOffsetMin"], 60, "напоминание не тронуто");

    // ...и остаётся, когда меняется другое поле.
    let response = app.put_me(uid, &json!({ "notifyEnabled": false })).await?;
    assert_eq!(response.status(), StatusCode::OK);
    let body = error_body(response).await?;
    assert_eq!(body["notifyEnabled"], false);
    assert_eq!(body["tzOffsetMinutes"], 600, "сдвиг таймзоны не сбросился");
    assert_eq!(app.tz_offset(uid).await?, 600);

    // GET отдаёт тот же сдвиг.
    let body = error_body(app.get_me(uid).await?).await?;
    assert_eq!(body["tzOffsetMinutes"], 600);
    Ok(())
}

#[tokio::test]
async fn whoami_returns_profile_without_consent() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();

    let response = app.whoami(uid).await?;
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "whoami — идентификация, согласие не требуется"
    );
    let body = error_body(response).await?;
    assert_eq!(body["tgUserId"], uid);
    assert!(body["consentAt"].is_null(), "согласия ещё нет: {body}");

    // whoami согласия не выдаёт: /me по-прежнему 403.
    assert_eq!(app.get_me(uid).await?.status(), StatusCode::FORBIDDEN);
    assert_eq!(app.rows(uid).await?, 1);
    Ok(())
}
