//! Техдолг-3 · триггер `calendar.sync` на правках задачи (HTTP API).
//!
//! Проверяется поведение, а не «вызвался ли обработчик»:
//! 1. **снятие срока** (`PUT {"dueAt": null}`) ставит синхронизацию: задача без
//!    срока осталась в бэклоге, а её событие из календаря убирает фаза pull
//!    (решение владельца 2026-10-17: задача без срока = бэклог без события);
//! 2. в окне дебаунса (`SYNC_DEBOUNCE_WINDOW_SECS`) все правки дают **одну**
//!    строку очереди, а не по строке на правку;
//! 3. без активного подключения не ставится ничего — ни на создании, ни на
//!    правке, ни на удалении;
//! 4. удаление задачи **без** срока тоже ставит синхронизацию: событие-сирота
//!    чистится фазой pull, и решать это прогону, а не триггеру.
//!
//! Стенд — живой PostgreSQL (как в `tasks_api.rs`): без него испытания печатают
//! причину и пропускаются (`#[ignore]` в репозитории запрещён).

use std::error::Error;
use std::net::SocketAddr;
use std::time::Duration;

use axum::http::StatusCode;
use chrono::{DateTime, Duration as ChronoDuration, SecondsFormat, Utc};
use clap::Parser as _;
use plannir::auth::INIT_DATA_HEADER;
use plannir::auth::initdata::sign_fields;
use plannir::config::Config;
use plannir::state::AppState;
use reqwest::Method;
use serde_json::{Value, json};
use sqlx::Row as _;
use sqlx::postgres::{PgPool, PgPoolOptions};
use tokio::net::TcpListener;
use uuid::Uuid;

/// Токен бота — фикстура-заглушка (в репозитории секретов нет, §12 ТЗ).
const TOKEN: &str = "123456:TEST-FIXTURE-TOKEN";

/// Вид задачи очереди, который ставит синхронизация календаря.
const SYNC_KIND: &str = "calendar.sync";

/// Redis триггеру не нужен: клиент создаётся, соединение не берётся.
fn redis_url() -> String {
    std::env::var("REDIS_URL")
        .ok()
        .map(|url| url.trim().to_owned())
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| "redis://127.0.0.1:1".to_owned())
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

/// Уникальный `tg_user_id` испытания (отрицательный — настоящие id положительны).
fn unique_uid() -> i64 {
    let random = Uuid::new_v4().as_u128() % 1_000_000_000;
    -((random as i64) + 1)
}

/// Метка времени через `hours` часов от «сейчас» в ISO-8601 (вход API §6.1).
fn in_hours(hours: i64) -> String {
    (Utc::now() + ChronoDuration::hours(hours)).to_rfc3339_opts(SecondsFormat::Micros, true)
}

/// Разобрать поле `id` из ответа.
fn id_of(task: &Value) -> Uuid {
    let raw = task["id"].as_str().unwrap_or_default();
    Uuid::parse_str(raw).unwrap_or_else(|err| panic!("в ответе нет UUID задачи: {task} ({err})"))
}

/// Строка очереди по подключению: `id`, момент запуска, статус.
type JobRow = (i64, DateTime<Utc>, String);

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

    /// Запрос с валидным `initData`; `body` — JSON для POST/PUT/PATCH.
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

    /// Пользователь с согласием — обычное состояние Mini App после `/start`.
    async fn consented_user(&self, uid: i64) -> Result<Uuid, Box<dyn Error>> {
        let id: Uuid = sqlx::query_scalar(
            "INSERT INTO users (tg_user_id, consent_at) VALUES ($1, now()) \
             ON CONFLICT (tg_user_id) DO UPDATE SET \
             consent_at = COALESCE(users.consent_at, now()) RETURNING id",
        )
        .bind(uid)
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }

    /// Активное подключение календаря.
    ///
    /// Постановке синхронизации нужен только факт активной строки: секреты
    /// расшифровывает воркер (`params_from_config`), а не триггер.
    async fn active_connection(&self, user_id: Uuid) -> Result<Uuid, Box<dyn Error>> {
        let id: Uuid = sqlx::query_scalar(
            "INSERT INTO calendar_connections (user_id, provider, config, folder, active) \
             VALUES ($1, 'caldav', '{}'::jsonb, '/dav/planner/', TRUE) RETURNING id",
        )
        .bind(user_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }

    /// Строки `calendar.sync` по подключению, по возрастанию id.
    async fn sync_jobs(&self, connection_id: Uuid) -> Result<Vec<JobRow>, Box<dyn Error>> {
        let rows = sqlx::query(
            "SELECT id, scheduled_at, status FROM jobs \
             WHERE kind = $1 AND payload->>'connection_id' = $2 ORDER BY id",
        )
        .bind(SYNC_KIND)
        .bind(connection_id.to_string())
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|row| {
                (
                    row.get::<i64, _>("id"),
                    row.get::<DateTime<Utc>, _>("scheduled_at"),
                    row.get::<String, _>("status"),
                )
            })
            .collect())
    }

    /// Сколько строк `calendar.sync` есть у пользователя (любое подключение).
    async fn sync_jobs_for_user(&self, user_id: Uuid) -> Result<usize, Box<dyn Error>> {
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM jobs WHERE kind = $1 AND payload->>'user_id' = $2",
        )
        .bind(SYNC_KIND)
        .bind(user_id.to_string())
        .fetch_one(&self.pool)
        .await?;
        Ok(usize::try_from(count).expect("счётчик строк очереди"))
    }

    /// Очистить очередь пользователя перед сценарием (стенд общий).
    async fn drop_sync_jobs(&self, user_id: Uuid) -> Result<(), Box<dyn Error>> {
        sqlx::query("DELETE FROM jobs WHERE kind = $1 AND payload->>'user_id' = $2")
            .bind(SYNC_KIND)
            .bind(user_id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Убрать данные испытания: очередь, пользователь и всё, что каскадом.
    async fn cleanup(&self, uid: i64) -> Result<(), Box<dyn Error>> {
        sqlx::query(
            "DELETE FROM jobs WHERE payload->>'user_id' IN \
             (SELECT id::text FROM users WHERE tg_user_id = $1)",
        )
        .bind(uid)
        .execute(&self.pool)
        .await?;
        sqlx::query("DELETE FROM users WHERE tg_user_id = $1")
            .bind(uid)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

#[tokio::test]
async fn clearing_due_at_enqueues_one_sync_per_window() -> Result<(), Box<dyn Error>> {
    let Some(harness) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let user_id = harness.consented_user(uid).await?;

    let created = harness
        .call(
            Method::POST,
            "/api/v1/tasks",
            uid,
            Some(json!({ "title": "Задача со сроком", "dueAt": in_hours(3) })),
        )
        .await?;
    assert_eq!(created.status(), StatusCode::CREATED);
    let task: Value = created.json().await?;
    let task_id = id_of(&task);

    // Своё подключение: триггер ставит синхронизацию только при активном.
    let connection_id = harness.active_connection(user_id).await?;
    harness.drop_sync_jobs(user_id).await?;

    // Правка со снятием срока — та самая, из-за которой раньше триггер молчал.
    let cleared = harness
        .call(
            Method::PUT,
            &format!("/api/v1/tasks/{task_id}"),
            uid,
            Some(json!({ "dueAt": null })),
        )
        .await?;
    assert_eq!(cleared.status(), StatusCode::OK);
    let cleared_body: Value = cleared.json().await?;
    assert!(
        cleared_body["dueAt"].is_null(),
        "срок снят в ответе: {cleared_body}"
    );

    let jobs = harness.sync_jobs(connection_id).await?;
    assert_eq!(jobs.len(), 1, "снятие срока ставит одну строку: {jobs:?}");
    let (job_id, scheduled_at, ref job_status) = jobs[0];
    assert_eq!(job_status, "pending", "строка ждёт воркера");
    let now = Utc::now();
    assert!(
        scheduled_at >= now - ChronoDuration::seconds(1),
        "запуск не в прошлом: {scheduled_at}"
    );
    assert!(
        scheduled_at <= now + ChronoDuration::seconds(305),
        "запуск в конце окна дебаунса: {scheduled_at}"
    );

    // Вторая правка в том же окне — по-прежнему одна строка, и та же самая.
    let retitled = harness
        .call(
            Method::PUT,
            &format!("/api/v1/tasks/{task_id}"),
            uid,
            Some(json!({ "title": "Заголовок после правки" })),
        )
        .await?;
    assert_eq!(retitled.status(), StatusCode::OK);
    let again = harness.sync_jobs(connection_id).await?;
    assert_eq!(again.len(), 1, "повтор в окне: {again:?}");
    assert_eq!(again[0].0, job_id, "та же строка очереди");

    println!(
        "снятие срока: строка {job_id}, статус {job_status}, запуск {scheduled_at}; \
         после повторной правки строк — {}",
        again.len()
    );
    harness.cleanup(uid).await?;
    Ok(())
}

#[tokio::test]
async fn without_active_connection_nothing_is_enqueued() -> Result<(), Box<dyn Error>> {
    let Some(harness) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let user_id = harness.consented_user(uid).await?;
    harness.drop_sync_jobs(user_id).await?;

    let created = harness
        .call(
            Method::POST,
            "/api/v1/tasks",
            uid,
            Some(json!({ "title": "Задача без календаря", "dueAt": in_hours(2) })),
        )
        .await?;
    assert_eq!(created.status(), StatusCode::CREATED);
    let task: Value = created.json().await?;
    let task_id = id_of(&task);

    let cleared = harness
        .call(
            Method::PUT,
            &format!("/api/v1/tasks/{task_id}"),
            uid,
            Some(json!({ "dueAt": null })),
        )
        .await?;
    assert_eq!(cleared.status(), StatusCode::OK);

    let deleted = harness
        .call(
            Method::DELETE,
            &format!("/api/v1/tasks/{task_id}"),
            uid,
            None,
        )
        .await?;
    assert_eq!(deleted.status(), StatusCode::NO_CONTENT);

    let rows = harness.sync_jobs_for_user(user_id).await?;
    assert_eq!(rows, 0, "без активного подключения строк очереди нет");
    println!("без подключения: создание + снятие срока + удаление → {rows} строк");
    harness.cleanup(uid).await?;
    Ok(())
}

#[tokio::test]
async fn deleting_task_without_due_at_enqueues_sync() -> Result<(), Box<dyn Error>> {
    let Some(harness) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let user_id = harness.consented_user(uid).await?;

    // Задача без срока: события в календаре у неё не было, но решать это прогону.
    let created = harness
        .call(
            Method::POST,
            "/api/v1/tasks",
            uid,
            Some(json!({ "title": "Задача без срока" })),
        )
        .await?;
    assert_eq!(created.status(), StatusCode::CREATED);
    let task: Value = created.json().await?;
    let task_id = id_of(&task);
    assert!(task["dueAt"].is_null(), "у задачи нет срока: {task}");

    let connection_id = harness.active_connection(user_id).await?;
    harness.drop_sync_jobs(user_id).await?;

    let deleted = harness
        .call(
            Method::DELETE,
            &format!("/api/v1/tasks/{task_id}"),
            uid,
            None,
        )
        .await?;
    assert_eq!(deleted.status(), StatusCode::NO_CONTENT);

    let jobs = harness.sync_jobs(connection_id).await?;
    assert_eq!(jobs.len(), 1, "удаление ставит строку: {jobs:?}");
    println!("удаление задачи без срока: {}", jobs.len());
    harness.cleanup(uid).await?;
    Ok(())
}
