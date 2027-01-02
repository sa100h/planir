//! P5-T6 · испытания REST календаря на живом PostgreSQL.
//!
//! Поднимают настоящий роутер приложения (`plannir::http::router`) на эфемерном
//! порту и ходят в него HTTP-клиентом с валидным Telegram `initData`:
//! проверяется весь путь — extractor `AuthUser` (P1-T1) → маршруты
//! `routes/calendars.rs` (P5-T6) → `calendar::store` → PostgreSQL, а чистка
//! календаря — ещё и через задачу `calendar.purge` на двойнике провайдера.
//!
//! PostgreSQL нужен живой. Если стенда нет — каждое испытание печатает причину
//! и пропускается: `cargo test` без стенда не должен падать (AGENTS.md;
//! `#[ignore]` в репозитории запрещён).
//!
//! ```text
//! $ DATABASE_URL='postgres:///planner?host=/var/run/postgresql&user=$USER' \
//!   REDIS_URL='redis://127.0.0.1:6379' cargo test --test calendars_api
//! ```
//!
//! Каждое испытание работает со своим `tg_user_id` (отрицательные — пространство
//! свободное от настоящих Telegram id), поэтому прогоны параллельны.

use std::error::Error;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::StatusCode;
use clap::Parser as _;
use plannir::auth::INIT_DATA_HEADER;
use plannir::auth::initdata::sign_fields;
use plannir::calendar::ics::{TASK_MARKER, event_from_task, uid_for_task};
use plannir::calendar::provider::{
    CalendarProvider, ConnectionParams, ProviderError, ProviderFuture, RemoteEvent,
};
use plannir::calendar::purge::{CalendarPurgeHandler, purge_job_key};
use plannir::calendar::store;
use plannir::calendar::sync::{params_from_config, secret_envelope};
use plannir::config::Config;
use plannir::crypto::envelope::{EnvelopeKey, Keyring};
use plannir::jobs::worker::JobHandler;
use plannir::state::AppState;
use plannir::tasks::domain::NewTask;
use plannir::tasks::repo as tasks_repo;
use reqwest::Method;
use serde_json::{Value, json};
use sqlx::postgres::{PgPool, PgPoolOptions};
use tokio::net::TcpListener;
use uuid::Uuid;

/// Токен бота — фикстура-заглушка (в репозитории секретов нет, §12 ТЗ).
const TOKEN: &str = "123456:TEST-FIXTURE-TOKEN";

/// Ключ конверта для испытаний (32 байта; секретов в репозитории нет).
const TEST_KEY: [u8; 32] = [11u8; 32];

/// Пароль приложения, который испытания передают в API.
///
/// Он же — то, чего не должно быть ни в ответе, ни в строке `config`, ни в
/// тексте ошибки: проверяется поиском подстроки по ответу и по БД.
const APP_PASSWORD: &str = "app-pass-ФИКСТУРА-7f3d";

/// Redis маршрутам календаря не нужен: клиент создаётся, соединение не берётся.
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
///
/// `keyring` — ключи конверта: без них создание подключения обязано отвечать 503
/// (проверяется отдельным испытанием), поэтому состояние собирается здесь, а не
/// берётся готовым.
async fn live_app(keyring: Option<Keyring>) -> Result<Option<Harness>, Box<dyn Error>> {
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
    let state = AppState::new(config, pool.clone(), redis::Client::open(redis)?)
        .with_calendar_keyring(keyring);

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

/// Стенд с рабочим ключом конверта (обычный режим Mini App).
async fn live_app_with_key() -> Result<Option<Harness>, Box<dyn Error>> {
    let key = EnvelopeKey::new("test", &TEST_KEY).expect("ключ испытания");
    live_app(Some(Keyring::new(key))).await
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

    /// Запрос с валидным `initData`; `body` — JSON для POST/DELETE.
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

    /// Строка `users` с выданным (или не выданным) согласием.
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

    /// Пользователь с согласием (обычное состояние Mini App после `/start`).
    async fn consented_user(&self, uid: i64) -> Result<Uuid, Box<dyn Error>> {
        self.user_row(uid, true).await
    }

    /// Создать подключение через API; отвечает `(статус, тело)`.
    async fn create_connection(
        &self,
        uid: i64,
        body: Value,
    ) -> Result<(StatusCode, Value), Box<dyn Error>> {
        let response = self
            .call(Method::POST, "/api/v1/calendars", uid, Some(body))
            .await?;
        let status = response.status();
        let body = response.json::<Value>().await.unwrap_or(Value::Null);
        Ok((status, body))
    }

    /// Тело `POST /api/v1/calendars` для CalDAV.
    fn caldav_body() -> Value {
        json!({
            "provider": "caldav",
            "baseUrl": "https://caldav.example.com",
            "username": "testuser@example.com",
            "secret": APP_PASSWORD,
        })
    }

    /// Строки `jobs` по виду и ключу идемпотентности.
    async fn job_rows(
        &self,
        kind: &str,
        job_id: &str,
    ) -> Result<Vec<(i64, Value)>, Box<dyn Error>> {
        let rows: Vec<(i64, Value)> = sqlx::query_as(
            "SELECT id, payload FROM jobs WHERE kind = $1 AND payload->>'job_id' = $2",
        )
        .bind(kind)
        .bind(job_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    /// Убрать следы испытания (пользователь удаляется каскадом).
    async fn cleanup(&self, user_id: Uuid) {
        let _ = sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(user_id)
            .execute(&self.pool)
            .await;
    }
}

/// Двойник провайдера: события в памяти, удаления записаны.
///
/// Транспорт проверяет `caldav_integration.rs` на живом Radicale; здесь важны
/// решения чистки — что удаляется, а что остаётся.
#[derive(Clone, Default)]
struct FakeCalendar {
    events: Arc<Mutex<Vec<RemoteEvent>>>,
    deleted: Arc<Mutex<Vec<String>>>,
}

impl FakeCalendar {
    fn with_events(events: Vec<RemoteEvent>) -> Self {
        Self {
            events: Arc::new(Mutex::new(events)),
            deleted: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn deleted(&self) -> Vec<String> {
        self.deleted.lock().expect("замок удалений").clone()
    }

    fn left(&self) -> Vec<String> {
        self.events
            .lock()
            .expect("замок событий")
            .iter()
            .map(|event| event.uid.clone())
            .collect()
    }
}

impl CalendarProvider for FakeCalendar {
    fn connect<'a>(&'a self, _params: &'a ConnectionParams) -> ProviderFuture<'a, ()> {
        Box::pin(async move { Ok(()) })
    }

    fn list<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        _since: Option<chrono::DateTime<chrono::Utc>>,
    ) -> ProviderFuture<'a, Vec<RemoteEvent>> {
        Box::pin(async move { Ok(self.events.lock().expect("замок событий").clone()) })
    }

    fn put<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        event: &'a RemoteEvent,
    ) -> ProviderFuture<'a, String> {
        Box::pin(async move {
            self.events
                .lock()
                .expect("замок событий")
                .push(event.clone());
            Ok("\"etag-1\"".to_owned())
        })
    }

    fn delete<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        uid: &'a str,
        _etag: Option<&'a str>,
    ) -> ProviderFuture<'a, ()> {
        Box::pin(async move {
            let mut events = self.events.lock().expect("замок событий");
            let before = events.len();
            events.retain(|event| event.uid != uid);
            if before == events.len() {
                return Err(ProviderError::NotFound);
            }
            self.deleted
                .lock()
                .expect("замок удалений")
                .push(uid.to_owned());
            Ok(())
        })
    }

    fn pull<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        uid: &'a str,
    ) -> ProviderFuture<'a, Option<RemoteEvent>> {
        Box::pin(async move {
            Ok(self
                .events
                .lock()
                .expect("замок событий")
                .iter()
                .find(|event| event.uid == uid)
                .cloned())
        })
    }
}

/// Задача пользователя (нужна, чтобы событие считалось «нашим»).
async fn task_of(pool: &PgPool, user_id: Uuid) -> Result<Uuid, Box<dyn Error>> {
    let mut new = NewTask::new("Задача с событием в календаре");
    new.due_at = Some(chrono::Utc::now() + chrono::Duration::hours(3));
    let task = tasks_repo::insert(pool, user_id, &new, 30).await?;
    Ok(task.id)
}

#[tokio::test]
async fn create_calendar_returns_201_without_secret() -> Result<(), Box<dyn Error>> {
    let Some(harness) = live_app_with_key().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let user_id = harness.consented_user(uid).await?;

    let (status, body) = harness
        .create_connection(uid, Harness::caldav_body())
        .await?;
    assert_eq!(status, StatusCode::CREATED, "создание: {body}");
    assert_eq!(body["provider"], "caldav");
    assert_eq!(body["folder"], "/tasks", "папка по умолчанию: {body}");
    assert_eq!(body["active"], true);
    assert!(body["lastSyncAt"].is_null(), "синхронизации ещё не было");
    let connection_id = Uuid::parse_str(body["id"].as_str().unwrap_or_default())?;

    // Секрета нет ни в одном поле ответа.
    let text = body.to_string();
    assert!(
        !text.contains(APP_PASSWORD) && !text.contains("secret") && !text.contains("config"),
        "в ответе не должно быть секрета и config: {text}"
    );

    // В БД секрет лежит конвертом: подстроки пароля нет в самой строке таблицы.
    let row: (Value, String) =
        sqlx::query_as("SELECT config, config::text FROM calendar_connections WHERE id = $1")
            .bind(connection_id)
            .fetch_one(&harness.pool)
            .await?;
    assert_eq!(row.0["v"], 1, "версия конверта: {}", row.0);
    assert!(
        row.0["key_id"].is_string() && row.0["blob"].is_string(),
        "конверт: {}",
        row.0
    );
    assert!(
        !row.1.contains(APP_PASSWORD),
        "пароль не должен лежать в config открытым текстом: {}",
        row.1
    );

    // Конверт читается тем же ключом: параметры собираются как при синхронизации.
    let key = EnvelopeKey::new("test", &TEST_KEY).expect("ключ испытания");
    let keyring = Keyring::new(key);
    let params = params_from_config(&row.0, "/tasks", Some(&keyring))
        .map_err(|err| format!("config не расшифрован: {err}"))?;
    assert_eq!(params.base_url, "https://caldav.example.com");
    assert_eq!(params.username.as_deref(), Some("testuser@example.com"));
    assert_eq!(params.secret.as_deref(), Some(APP_PASSWORD));

    println!(
        "создание: 201, конверт v1 key_id={} секрет в ответе не появился",
        row.0["key_id"]
    );
    let _ = user_id;
    harness.cleanup(user_id).await;
    Ok(())
}

#[tokio::test]
async fn google_provider_is_refused_permanently() -> Result<(), Box<dyn Error>> {
    let Some(harness) = live_app_with_key().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let user_id = harness.consented_user(uid).await?;

    let mut body = Harness::caldav_body();
    body["provider"] = json!("google");
    let (status, first) = harness.create_connection(uid, body.clone()).await?;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "google: {first}");
    let reason = first["error"]["fields"]["provider"]
        .as_str()
        .unwrap_or_default();
    assert!(
        reason.contains("v1.1") && reason.contains("D7"),
        "отказ постоянный и объясняет перенос: {first}"
    );

    // Повтор не «попробует иначе»: тот же отказ, ничего не создано.
    let (again, _) = harness.create_connection(uid, body).await?;
    assert_eq!(again, StatusCode::UNPROCESSABLE_ENTITY);
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM calendar_connections WHERE user_id = $1")
            .bind(user_id)
            .fetch_one(&harness.pool)
            .await?;
    assert_eq!(count, 0, "подключение google не создано");
    println!("google: 422 дважды, key reason: {reason}");
    harness.cleanup(user_id).await;
    Ok(())
}

#[tokio::test]
async fn create_without_keyring_refuses_instead_of_plaintext() -> Result<(), Box<dyn Error>> {
    let Some(harness) = live_app(None).await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let user_id = harness.consented_user(uid).await?;

    let (status, body) = harness
        .create_connection(uid, Harness::caldav_body())
        .await?;
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "без ключа шифрования создание отклоняется: {body}"
    );
    assert!(
        !body.to_string().contains(APP_PASSWORD),
        "в тексте отказа нет секрета: {body}"
    );
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM calendar_connections WHERE user_id = $1")
            .bind(user_id)
            .fetch_one(&harness.pool)
            .await?;
    assert_eq!(count, 0, "подключение не записано");
    println!("без ключа: 503, строк подключения не создано");
    harness.cleanup(user_id).await;
    Ok(())
}

#[tokio::test]
async fn foreign_connection_is_not_found_in_every_route() -> Result<(), Box<dyn Error>> {
    let Some(harness) = live_app_with_key().await? else {
        return Ok(());
    };
    let owner_uid = unique_uid();
    let owner_id = harness.consented_user(owner_uid).await?;
    let (status, body) = harness
        .create_connection(owner_uid, Harness::caldav_body())
        .await?;
    assert_eq!(status, StatusCode::CREATED, "создание: {body}");
    let foreign_id = body["id"].as_str().unwrap_or_default().to_owned();

    // Чужой пользователь: в списке подключения нет, а точечные маршруты — 404,
    // как и для несуществующего id (по коду ответа нельзя перебирать id).
    let stranger_uid = unique_uid();
    let stranger_id = harness.consented_user(stranger_uid).await?;

    let list = harness
        .call(Method::GET, "/api/v1/calendars", stranger_uid, None)
        .await?;
    assert_eq!(list.status(), StatusCode::OK);
    let list_body: Value = list.json().await?;
    assert_eq!(
        list_body["calendars"]
            .as_array()
            .map(Vec::len)
            .unwrap_or_default(),
        0,
        "чужой список пуст: {list_body}"
    );

    let sync = harness
        .call(
            Method::POST,
            &format!("/api/v1/calendars/{foreign_id}/sync"),
            stranger_uid,
            Some(json!({})),
        )
        .await?;
    assert_eq!(sync.status(), StatusCode::NOT_FOUND, "чужой sync");

    let delete = harness
        .call(
            Method::DELETE,
            &format!("/api/v1/calendars/{foreign_id}"),
            stranger_uid,
            None,
        )
        .await?;
    assert_eq!(delete.status(), StatusCode::NOT_FOUND, "чужое удаление");

    // И несуществующий id ведёт себя так же.
    let missing = Uuid::new_v4();
    let missing_delete = harness
        .call(
            Method::DELETE,
            &format!("/api/v1/calendars/{missing}"),
            stranger_uid,
            None,
        )
        .await?;
    assert_eq!(missing_delete.status(), StatusCode::NOT_FOUND);

    // Владелец видит своё подключение.
    let own = harness
        .call(Method::GET, "/api/v1/calendars", owner_uid, None)
        .await?;
    let own_body: Value = own.json().await?;
    assert_eq!(
        own_body["calendars"][0]["id"].as_str(),
        Some(foreign_id.as_str()),
        "владелец видит подключение: {own_body}"
    );

    println!("чужое подключение: 404 в sync и delete, список чужого пуст");
    harness.cleanup(owner_id).await;
    harness.cleanup(stranger_id).await;
    Ok(())
}

#[tokio::test]
async fn routes_require_consent() -> Result<(), Box<dyn Error>> {
    let Some(harness) = live_app_with_key().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let user_id = harness.user_row(uid, false).await?;

    let create = harness
        .call(
            Method::POST,
            "/api/v1/calendars",
            uid,
            Some(Harness::caldav_body()),
        )
        .await?;
    assert_eq!(
        create.status(),
        StatusCode::FORBIDDEN,
        "создание без согласия"
    );
    let list = harness
        .call(Method::GET, "/api/v1/calendars", uid, None)
        .await?;
    assert_eq!(list.status(), StatusCode::FORBIDDEN, "список без согласия");

    println!("без согласия: 403 на создании и списке");
    harness.cleanup(user_id).await;
    Ok(())
}

#[tokio::test]
async fn sync_endpoint_queues_one_job_per_window() -> Result<(), Box<dyn Error>> {
    let Some(harness) = live_app_with_key().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let user_id = harness.consented_user(uid).await?;
    let (status, body) = harness
        .create_connection(uid, Harness::caldav_body())
        .await?;
    assert_eq!(status, StatusCode::CREATED, "создание: {body}");
    let connection_id = body["id"].as_str().unwrap_or_default().to_owned();

    let response = harness
        .call(
            Method::POST,
            &format!("/api/v1/calendars/{connection_id}/sync"),
            uid,
            Some(json!({})),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::ACCEPTED, "первый запуск");
    let first: Value = response.json().await?;
    let job_id = first["jobId"].as_str().unwrap_or_default().to_owned();
    assert_eq!(first["queued"], true, "строка создана: {first}");
    assert!(
        job_id.starts_with("calendar.sync:") && job_id.contains(&connection_id),
        "ключ идемпотентности окна: {job_id}"
    );

    let rows = harness.job_rows("calendar.sync", &job_id).await?;
    assert_eq!(rows.len(), 1, "ровно одна строка очереди: {rows:?}");

    // Повторное нажатие в том же окне второй строки не создаёт.
    let second = harness
        .call(
            Method::POST,
            &format!("/api/v1/calendars/{connection_id}/sync"),
            uid,
            Some(json!({})),
        )
        .await?;
    assert_eq!(second.status(), StatusCode::ACCEPTED);
    let second: Value = second.json().await?;
    assert_eq!(second["queued"], false, "строка уже стояла: {second}");
    let rows = harness.job_rows("calendar.sync", &job_id).await?;
    assert_eq!(rows.len(), 1, "повтор не создал вторую строку: {rows:?}");

    // Выключенное подключение синхронизировать нельзя — 409, а не 404.
    sqlx::query("UPDATE calendar_connections SET active = false WHERE id = $1")
        .bind(Uuid::parse_str(&connection_id)?)
        .execute(&harness.pool)
        .await?;
    let off = harness
        .call(
            Method::POST,
            &format!("/api/v1/calendars/{connection_id}/sync"),
            uid,
            Some(json!({})),
        )
        .await?;
    assert_eq!(
        off.status(),
        StatusCode::CONFLICT,
        "выключенное подключение"
    );

    println!("ручной запуск: 202 {job_id}, повтор queued=false, выключенное — 409");
    harness.cleanup(user_id).await;
    Ok(())
}

#[tokio::test]
async fn delete_marks_inactive_and_queues_purge() -> Result<(), Box<dyn Error>> {
    let Some(harness) = live_app_with_key().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let user_id = harness.consented_user(uid).await?;
    let (status, body) = harness
        .create_connection(uid, Harness::caldav_body())
        .await?;
    assert_eq!(status, StatusCode::CREATED, "создание: {body}");
    let connection_id = Uuid::parse_str(body["id"].as_str().unwrap_or_default())?;

    // Привязка события: она должна пережить запрос (чистка — задача, не HTTP).
    sqlx::query(
        "INSERT INTO calendar_events (connection_id, remote_uid, e_tag, task_id) \
         VALUES ($1, 'uid-до-чистки', '\"e1\"', NULL)",
    )
    .bind(connection_id)
    .execute(&harness.pool)
    .await?;

    let response = harness
        .call(
            Method::DELETE,
            &format!("/api/v1/calendars/{connection_id}"),
            uid,
            None,
        )
        .await?;
    assert_eq!(response.status(), StatusCode::ACCEPTED, "удаление принято");
    let body: Value = response.json().await?;
    let job_id = body["jobId"].as_str().unwrap_or_default().to_owned();
    assert_eq!(
        job_id,
        purge_job_key(connection_id),
        "ключ задачи чистки: {body}"
    );
    assert_eq!(body["queued"], true);

    // Строка подключения на месте, но выключена; привязки ещё не тронуты.
    let (active, count): (bool, i64) = sqlx::query_as(
        "SELECT c.active, (SELECT count(*) FROM calendar_events e WHERE e.connection_id = c.id) \
         FROM calendar_connections c WHERE c.id = $1",
    )
    .bind(connection_id)
    .fetch_one(&harness.pool)
    .await?;
    assert!(!active, "подключение выключено сразу");
    assert_eq!(count, 1, "привязки живут до выполнения задачи");

    let rows = harness.job_rows("calendar.purge", &job_id).await?;
    assert_eq!(rows.len(), 1, "ровно одна задача чистки: {rows:?}");
    assert_eq!(
        rows[0].1["connection_id"].as_str(),
        Some(connection_id.to_string().as_str()),
        "в payload-е подключение: {}",
        rows[0].1
    );

    // Повторный DELETE на выключенном подключении — 404 (оно уже удаляется).
    let again = harness
        .call(
            Method::DELETE,
            &format!("/api/v1/calendars/{connection_id}"),
            uid,
            None,
        )
        .await?;
    assert_eq!(again.status(), StatusCode::NOT_FOUND);

    println!("удаление: 202 {job_id}, active=false, привязок 1, задача чистки одна");
    harness.cleanup(user_id).await;
    Ok(())
}

#[tokio::test]
async fn purge_deletes_our_events_and_keeps_foreign_ones() -> Result<(), Box<dyn Error>> {
    let Some(harness) = live_app_with_key().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let user_id = harness.consented_user(uid).await?;

    // Подключение с открытым config (dev-вариант): провайдеру-двойнику адрес
    // безразличен, а испытание проверяет решения чистки, а не транспорт.
    let config = json!({
        "base_url": "https://caldav.example.com",
        "username": "testuser@example.com",
        "secret": APP_PASSWORD,
    });
    let connection = store::create(
        &harness.pool,
        user_id,
        store::PROVIDER_CALDAV,
        "/tasks",
        "write",
        None,
        &config,
    )
    .await?;

    let task_id = task_of(&harness.pool, user_id).await?;
    let ours = RemoteEvent {
        uid: uid_for_task(task_id),
        etag: Some("\"e1\"".to_owned()),
        ics: event_from_task(
            &tasks_repo::get(&harness.pool, user_id, task_id)
                .await?
                .expect("задача создана"),
        )
        .map_err(|err| format!("событие задачи не собрано: {err}"))?,
    };
    let foreign = RemoteEvent {
        uid: "чужое-событие".to_owned(),
        etag: Some("\"e2\"".to_owned()),
        ics: [
            "BEGIN:VCALENDAR",
            "VERSION:2.0",
            "PRODID:-//test//ru",
            "BEGIN:VEVENT",
            "UID:чужое-событие",
            "SUMMARY:Не наше событие",
            "DTSTART:20261012T090000Z",
            "DTEND:20261012T100000Z",
            "END:VEVENT",
            "END:VCALENDAR",
        ]
        .join("\r\n"),
    };
    assert!(
        !foreign.ics.contains(TASK_MARKER),
        "чужое событие без маркера"
    );
    let fake = FakeCalendar::with_events(vec![ours.clone(), foreign.clone()]);

    // Привязки в БД: обе строки должны быть убраны после чистки.
    for event in [&ours, &foreign] {
        sqlx::query(
            "INSERT INTO calendar_events (connection_id, remote_uid, e_tag, task_id) \
             VALUES ($1, $2, $3, NULL)",
        )
        .bind(connection.id)
        .bind(&event.uid)
        .bind(event.etag.as_deref())
        .execute(&harness.pool)
        .await?;
    }

    let handler = CalendarPurgeHandler::new(harness.pool.clone(), Arc::new(fake.clone()), None);
    let payload = json!({
        "job_id": purge_job_key(connection.id),
        "connection_id": connection.id.to_string(),
        "user_id": user_id.to_string(),
    });
    JobHandler::handle(&handler, payload)
        .await
        .map_err(|err| format!("чистка отказала: {err}"))?;

    // Удалено ровно наше событие; чужое осталось в календаре.
    assert_eq!(
        fake.deleted(),
        vec![ours.uid.clone()],
        "удаляем только события с нашим маркером"
    );
    assert_eq!(fake.left(), vec![foreign.uid.clone()], "чужое не тронуто");

    // Строки привязок и подключение убраны — только после успешной чистки.
    let bindings: i64 =
        sqlx::query_scalar("SELECT count(*) FROM calendar_events WHERE connection_id = $1")
            .bind(connection.id)
            .fetch_one(&harness.pool)
            .await?;
    let connections: i64 =
        sqlx::query_scalar("SELECT count(*) FROM calendar_connections WHERE id = $1")
            .bind(connection.id)
            .fetch_one(&harness.pool)
            .await?;
    assert_eq!(bindings, 0, "привязки убраны");
    assert_eq!(connections, 0, "строка подключения убрана");

    // Повтор чистки: подключения нет — задача считается выполненной.
    let payload = json!({
        "job_id": purge_job_key(connection.id),
        "connection_id": connection.id.to_string(),
    });
    JobHandler::handle(&handler, payload)
        .await
        .map_err(|err| format!("повтор чистки не должен отказывать: {err}"))?;
    assert_eq!(fake.deleted().len(), 1, "повтор ничего не удаляет");

    println!(
        "чистка: удалено {:?}, осталось {:?}, привязок 0, подключений 0",
        fake.deleted(),
        fake.left()
    );
    harness.cleanup(user_id).await;
    Ok(())
}

#[tokio::test]
async fn encrypted_connection_is_purged_through_the_keyring() -> Result<(), Box<dyn Error>> {
    let Some(harness) = live_app_with_key().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let user_id = harness.consented_user(uid).await?;

    // Подключение создаётся так же, как из Mini App: конвертом.
    let key = EnvelopeKey::new("test", &TEST_KEY).expect("ключ испытания");
    let keyring = Keyring::new(key);
    let config = secret_envelope(
        &keyring,
        "https://caldav.example.com",
        Some("testuser@example.com"),
        Some(APP_PASSWORD),
    )
    .map_err(|err| format!("секрет не зашифрован: {err}"))?;
    let connection = store::create(
        &harness.pool,
        user_id,
        store::PROVIDER_CALDAV,
        "/tasks",
        "write",
        None,
        &config,
    )
    .await?;

    let task_id = task_of(&harness.pool, user_id).await?;
    let ours = RemoteEvent {
        uid: uid_for_task(task_id),
        etag: None,
        ics: event_from_task(
            &tasks_repo::get(&harness.pool, user_id, task_id)
                .await?
                .expect("задача создана"),
        )
        .map_err(|err| format!("событие задачи не собрано: {err}"))?,
    };
    let fake = FakeCalendar::with_events(vec![ours.clone()]);

    // Без ключа чистка обязана отказать: расшифровать config нечем.
    let without_keys =
        CalendarPurgeHandler::new(harness.pool.clone(), Arc::new(fake.clone()), None);
    let payload = json!({ "connection_id": connection.id.to_string() });
    let err = JobHandler::handle(&without_keys, payload.clone())
        .await
        .expect_err("без ключа конверт не расшифровывается");
    assert!(
        !format!("{err}").contains(APP_PASSWORD),
        "в отказе нет секрета: {err}"
    );
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM calendar_connections WHERE id = $1")
        .bind(connection.id)
        .fetch_one(&harness.pool)
        .await?;
    assert_eq!(left, 1, "подключение не убрано, пока чистка не удалась");

    // С ключом — чистка проходит.
    let with_keys =
        CalendarPurgeHandler::new(harness.pool.clone(), Arc::new(fake.clone()), Some(keyring));
    JobHandler::handle(&with_keys, payload)
        .await
        .map_err(|err| format!("чистка с ключом отказала: {err}"))?;
    assert_eq!(fake.deleted(), vec![ours.uid.clone()]);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM calendar_connections WHERE id = $1")
        .bind(connection.id)
        .fetch_one(&harness.pool)
        .await?;
    assert_eq!(left, 0, "подключение убрано после успешной чистки");

    println!("конверт: без ключа отказ и строка на месте, с ключом — чистка и удаление");
    harness.cleanup(user_id).await;
    Ok(())
}

// ---------------------------------------------------------------------------
// v0.8.0-3 · t_45356f10: PATCH /api/v1/calendars/{id} и GET /api/v1/calendars/busy
// ---------------------------------------------------------------------------

/// PATCH с неверным `accessMode` → 422 (не 500 из CHECK-констрейнта).
#[tokio::test]
async fn patch_invalid_access_mode_is_422() -> Result<(), Box<dyn Error>> {
    let Some(harness) = live_app_with_key().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let user_id = harness.consented_user(uid).await?;

    // Создать подключение.
    let (status, body) = harness
        .create_connection(uid, Harness::caldav_body())
        .await?;
    assert_eq!(status, StatusCode::CREATED, "подключение создано: {body}");
    let connection_id = body["id"].as_str().expect("id подключения").to_owned();

    // PATCH с неверным режимом → 422.
    let response = harness
        .call(
            Method::PATCH,
            &format!("/api/v1/calendars/{connection_id}"),
            uid,
            Some(json!({ "accessMode": "invalid_mode" })),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // Валидные режимы проходят.
    for mode in ["read", "write", "read_write"] {
        let response = harness
            .call(
                Method::PATCH,
                &format!("/api/v1/calendars/{connection_id}"),
                uid,
                Some(json!({ "accessMode": mode })),
            )
            .await?;
        assert_eq!(
            response.status(),
            StatusCode::OK,
            "режим {mode} проходит валидацию"
        );
    }

    harness.cleanup(user_id).await;
    Ok(())
}

/// PATCH на `write` чистит слоты занятости.
#[tokio::test]
async fn patch_to_write_clears_busy_slots() -> Result<(), Box<dyn Error>> {
    let Some(harness) = live_app_with_key().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let user_id = harness.consented_user(uid).await?;

    // Создать подключение в режиме read.
    let mut body = Harness::caldav_body();
    body["accessMode"] = json!("read");
    let (status, created) = harness.create_connection(uid, body).await?;
    assert_eq!(status, StatusCode::CREATED);
    let connection_id = created["id"].as_str().expect("id").to_owned();

    // Вставить слот занятости напрямую в БД.
    sqlx::query(
        "INSERT INTO calendar_busy_slots (connection_id, user_id, remote_uid, starts_at, ends_at) \
         VALUES ($1, $2, 'slot-to-clear', now(), now() + interval '1 hour')",
    )
    .bind(Uuid::parse_str(&connection_id)?)
    .bind(user_id)
    .execute(&harness.pool)
    .await?;

    let slots_before: i64 =
        sqlx::query_scalar("SELECT count(*) FROM calendar_busy_slots WHERE connection_id = $1")
            .bind(Uuid::parse_str(&connection_id)?)
            .fetch_one(&harness.pool)
            .await?;
    assert_eq!(slots_before, 1, "слот вставлен");

    // PATCH на write → слоты должны быть очищены.
    let response = harness
        .call(
            Method::PATCH,
            &format!("/api/v1/calendars/{connection_id}"),
            uid,
            Some(json!({ "accessMode": "write" })),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);

    let slots_after: i64 =
        sqlx::query_scalar("SELECT count(*) FROM calendar_busy_slots WHERE connection_id = $1")
            .bind(Uuid::parse_str(&connection_id)?)
            .fetch_one(&harness.pool)
            .await?;
    assert_eq!(slots_after, 0, "слоты очищены при переходе на write");

    harness.cleanup(user_id).await;
    Ok(())
}

/// GET /api/v1/calendars/busy возвращает голый массив.
#[tokio::test]
async fn busy_returns_bare_array() -> Result<(), Box<dyn Error>> {
    let Some(harness) = live_app_with_key().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let user_id = harness.consented_user(uid).await?;

    // Создать подключение.
    let (status, created) = harness
        .create_connection(uid, Harness::caldav_body())
        .await?;
    assert_eq!(status, StatusCode::CREATED);
    let connection_id = created["id"].as_str().expect("id").to_owned();

    // Вставить два слота.
    for i in 0..2 {
        sqlx::query(
            "INSERT INTO calendar_busy_slots \
             (connection_id, user_id, remote_uid, starts_at, ends_at, summary) \
             VALUES ($1, $2, $3, now() + ($4 || ' hours')::interval, now() + ($4 + 1 || ' hours')::interval, $5)",
        )
        .bind(Uuid::parse_str(&connection_id)?)
        .bind(user_id)
        .bind(format!("busy-{i}"))
        .bind(i)
        .bind(format!("Слот {i}"))
        .execute(&harness.pool)
        .await?;
    }

    // GET /busy → голый массив (не {"slots": [...]}).
    let from = chrono::Utc::now() - chrono::Duration::days(1);
    let to = chrono::Utc::now() + chrono::Duration::days(1);
    let enc = |s: &str| s.replace(':', "%3A").replace('+', "%2B");
    let response = harness
        .call(
            Method::GET,
            &format!(
                "/api/v1/calendars/busy?from={}&to={}",
                enc(&from.to_rfc3339()),
                enc(&to.to_rfc3339())
            ),
            uid,
            None,
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK, "busy 200");
    let body: Value = response.json().await?;
    assert!(body.is_array(), "ответ — голый массив, а не обёртка");
    assert_eq!(body.as_array().expect("массив").len(), 2, "два слота");

    // Проверка границ: окно > 90 дней → 422.
    // Важно: from/to в query должны быть в формате, который парсится.
    // DateTime::to_rfc3339() даёт "2027-01-02T12:34:56.789+00:00" — это валидный RFC3339.
    let to_long = from + chrono::Duration::days(91);
    let response = harness
        .call(
            Method::GET,
            &format!(
                "/api/v1/calendars/busy?from={}&to={}",
                enc(&from.to_rfc3339()),
                enc(&to_long.to_rfc3339())
            ),
            uid,
            None,
        )
        .await?;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);

    harness.cleanup(user_id).await;
    Ok(())
}
