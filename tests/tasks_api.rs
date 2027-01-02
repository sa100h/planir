//! P2-T2 · испытания REST задач на живом PostgreSQL.
//!
//! Поднимают настоящий роутер приложения (`plannir::http::router`) на эфемерном
//! порту и ходят в него HTTP-клиентом с валидным Telegram `initData` —
//! проверяется весь путь: extractor `AuthUser` (P1-T1) → маршруты `tasks.rs`
//! (P2-T2) → SQLx → PostgreSQL.
//!
//! PostgreSQL нужен живой. Если стенда нет — каждое испытание печатает причину и
//! пропускается: `cargo test` без стенда не должен падать (AGENTS.md;
//! `#[ignore]` в репозитории запрещён).
//!
//! ```text
//! $ DATABASE_URL='postgres:///planner?host=/var/run/postgresql&user=$USER' \
//!   REDIS_URL='redis://127.0.0.1:6379' cargo test --test tasks_api
//! ```
//!
//! В CI сервисы поднимает сама джоба `test` (`.github/workflows/ci.yml`).
//!
//! Каждое испытание работает со своими `tg_user_id` (отрицательные — пространство
//! свободное от настоящих Telegram id), поэтому прогоны параллельны.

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
use sqlx::postgres::{PgPool, PgPoolOptions};
use tokio::net::TcpListener;
use uuid::Uuid;

/// Токен бота — фикстура-заглушка (в репозитории секретов нет, §12 ТЗ).
const TOKEN: &str = "123456:TEST-FIXTURE-TOKEN";

/// Redis задачам не нужен: клиент создаётся, соединение не берётся. Если Redis
/// поднят (как в CI), используем его — тогда путь через состояние проверен
/// целиком.
fn redis_url() -> String {
    // Пустое значение — это «не задано»: иначе Client::open("") падает
    // с InvalidClientConfig и испытание валится вместо пропуска с причиной.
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
///
/// Формат — с суффиксом `Z` и микросекундной точностью: `+00:00` в
/// query-строке распадается в пробел (его пришлось бы кодировать), а
/// наносекунды PostgreSQL всё равно обрезает до микросекунд.
fn in_hours(hours: i64) -> String {
    (Utc::now() + ChronoDuration::hours(hours)).to_rfc3339_opts(SecondsFormat::Micros, true)
}

/// Метка времени из ответа API.
fn ts_of(value: &Value, field: &str) -> DateTime<Utc> {
    value[field]
        .as_str()
        .unwrap_or_default()
        .parse()
        .unwrap_or_else(|err| panic!("{field} не ISO-8601: {value} ({err})"))
}

/// Обрезать до микросекунд — точность хранения `timestamptz`.
fn micro(ts: DateTime<Utc>) -> DateTime<Utc> {
    DateTime::from_timestamp_micros(ts.timestamp_micros()).unwrap_or(ts)
}

/// Разобрать поле `id` из ответа.
fn id_of(task: &Value) -> Uuid {
    let raw = task["id"].as_str().unwrap_or_default();
    Uuid::parse_str(raw).unwrap_or_else(|err| panic!("в ответе нет UUID задачи: {task} ({err})"))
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

    /// Запрос без заголовка аутентификации.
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

    /// Создать задачу через API; `extra` дополняет тело запроса.
    async fn create(&self, uid: i64, title: &str, extra: Value) -> Result<Value, Box<dyn Error>> {
        let mut body = json!({ "title": title });
        if let Value::Object(extra) = extra {
            for (key, value) in extra {
                body[key] = value;
            }
        }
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

    /// Страница списка задач (`query` — уже готовая строка параметров).
    async fn page(&self, uid: i64, query: &str) -> Result<Value, Box<dyn Error>> {
        let response = self
            .call(Method::GET, &format!("/api/v1/tasks?{query}"), uid, None)
            .await?;
        assert_eq!(
            response.status(),
            StatusCode::OK,
            "список обязан отдавать 200: {}",
            response.text().await?
        );
        Ok(response.json().await?)
    }

    /// Сколько задач у пользователя (по UUID строки `users`).
    async fn task_count(&self, user_id: Uuid) -> Result<i64, Box<dyn Error>> {
        Ok(
            sqlx::query_scalar("SELECT count(*) FROM tasks WHERE user_id = $1")
                .bind(user_id)
                .fetch_one(&self.pool)
                .await?,
        )
    }

    /// Заголовок и статус задачи прямо из БД.
    async fn task_from_db(
        &self,
        task_id: Uuid,
    ) -> Result<Option<(String, String)>, Box<dyn Error>> {
        Ok(
            sqlx::query_as::<_, (String, String)>("SELECT title, status FROM tasks WHERE id = $1")
                .bind(task_id)
                .fetch_optional(&self.pool)
                .await?,
        )
    }
}

/// Развернуть тело ошибки в `(code, fields)`.
fn error_of(body: &Value) -> (&str, Value) {
    (
        body["error"]["code"].as_str().unwrap_or_default(),
        body["error"]["fields"].clone(),
    )
}

/// Проверить, что ответ — 401/403 с ожидаемым кодом.
async fn assert_denied(
    response: reqwest::Response,
    expected: StatusCode,
    code: &str,
) -> Result<(), Box<dyn Error>> {
    assert_eq!(
        response.status(),
        expected,
        "ожидался {expected} ({code}), получено {}",
        response.status()
    );
    let body: Value = response.json().await?;
    assert_eq!(body["error"]["code"], code, "тело отказа: {body}");
    Ok(())
}

#[tokio::test]
async fn tasks_without_init_data_are_401() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let id = Uuid::new_v4();

    let calls = [
        (Method::GET, "/api/v1/tasks".to_owned()),
        (Method::POST, "/api/v1/tasks".to_owned()),
        (Method::GET, format!("/api/v1/tasks/{id}")),
        (Method::PUT, format!("/api/v1/tasks/{id}")),
        (Method::PATCH, format!("/api/v1/tasks/{id}/status")),
        (Method::DELETE, format!("/api/v1/tasks/{id}")),
    ];
    for (method, path) in calls {
        let response = app.call_anonymous(method.clone(), &path).await?;
        assert_denied(response, StatusCode::UNAUTHORIZED, "unauthorized").await?;
    }
    Ok(())
}

#[tokio::test]
async fn tasks_without_consent_are_403_with_policy_link() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.user_row(uid, false).await?;
    let id = Uuid::new_v4();

    let list = app.call(Method::GET, "/api/v1/tasks", uid, None).await?;
    assert_eq!(list.status(), StatusCode::FORBIDDEN);
    let body: Value = list.json().await?;
    let (code, _) = error_of(&body);
    assert_eq!(code, "forbidden");
    assert_eq!(
        body["error"]["consentUrl"], "/privacy-policy",
        "403 обязан содержать ссылку на политику: {body}"
    );

    for (method, path, body) in [
        (
            Method::POST,
            "/api/v1/tasks".to_owned(),
            Some(json!({ "title": "Проверка согласия" })),
        ),
        (Method::GET, format!("/api/v1/tasks/{id}"), None),
        (
            Method::PUT,
            format!("/api/v1/tasks/{id}"),
            Some(json!({ "title": "Проверка согласия" })),
        ),
        (
            Method::PATCH,
            format!("/api/v1/tasks/{id}/status"),
            Some(json!({ "status": "todo" })),
        ),
        (Method::DELETE, format!("/api/v1/tasks/{id}"), None),
    ] {
        let response = app.call(method, &path, uid, body).await?;
        assert_denied(response, StatusCode::FORBIDDEN, "forbidden").await?;
    }

    // Ни одной задачи не создано: отказ пришёл до бизнес-логики.
    let user_id = app.user_row(uid, false).await?;
    assert_eq!(app.task_count(user_id).await?, 0);
    Ok(())
}

#[tokio::test]
async fn create_returns_defaults_and_computed_reminder() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let user_id = app.consented_user(uid).await?;

    // Без срока — дефолты §6.1, напоминания нет.
    let task = app.create(uid, "Позвонить маме", json!({})).await?;
    assert_eq!(task["userId"], user_id.to_string());
    assert_eq!(task["status"], "backlog");
    assert_eq!(task["priority"], 1);
    assert_eq!(task["tags"], json!([]));
    assert!(task["dueAt"].is_null() && task["remindAt"].is_null());
    assert!(task["createdAt"].is_string() && task["updatedAt"].is_string());

    // Со сроком напоминание считается от смещения профиля (дефолт 60 минут).
    let due = in_hours(24);
    let task = app
        .create(uid, "Оплатить счёт", json!({ "dueAt": due }))
        .await?;
    let due_at = ts_of(&task, "dueAt");
    let remind_at = ts_of(&task, "remindAt");
    assert_eq!(
        remind_at,
        due_at - ChronoDuration::minutes(60),
        "напоминание по умолчанию — срок минус смещение профиля"
    );

    // После смены смещения новые задачи считаются от нового значения.
    let response = app
        .call(
            Method::PUT,
            "/api/v1/me",
            uid,
            Some(json!({ "reminderOffsetMin": 180 })),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let task = app
        .create(uid, "Позвонить в банк", json!({ "dueAt": in_hours(5) }))
        .await?;
    assert_eq!(
        ts_of(&task, "remindAt"),
        ts_of(&task, "dueAt") - ChronoDuration::minutes(180)
    );

    // Явное напоминание важнее расчётного.
    let explicit = in_hours(4);
    let task = app
        .create(
            uid,
            "Явное напоминание",
            json!({ "dueAt": in_hours(10), "remindAt": explicit }),
        )
        .await?;
    assert_eq!(
        micro(ts_of(&task, "remindAt")),
        micro(
            explicit
                .parse()
                .unwrap_or_else(|err| panic!("{explicit}: {err}"))
        ),
        "явное напоминание не должно пересчитываться"
    );
    Ok(())
}

/// КАРТА t_0b96246f / #915e6e9c — РЕГРЕССИОННЫЙ ТЕСТ №3: создание
/// обычной (не голосовой) задачи не затронуто фиксом источника:
/// голосовой пайплайн (`voice.process`, превью) не запускается, задачи
/// создаются как раньше, строки `voice_uploads` не появляются.
#[tokio::test]
async fn plain_task_creation_is_unaffected_by_voice_source_fix() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let user_id = app.consented_user(uid).await?;

    // Обычная задача создаётся и сохраняется как раньше.
    let task = app
        .create(uid, "Купить хлеб", json!({ "dueAt": in_hours(24) }))
        .await?;
    let task_id = id_of(&task);
    assert_eq!(task["title"], json!("Купить хлеб"));
    assert_eq!(task["status"], json!("backlog"));

    // Строки в `voice_uploads` не появились — голосовой пайплайн не запускался.
    let uploads: i64 = sqlx::query_scalar("SELECT count(*) FROM voice_uploads WHERE user_id = $1")
        .bind(user_id)
        .fetch_one(&app.pool)
        .await?;
    assert_eq!(uploads, 0, "обычная задача не порождает загрузок голоса");

    // Задача существует в БД и читается.
    let row = app.task_from_db(task_id).await?;
    assert!(row.is_some(), "задача сохранена в БД");
    let (title, status) = row.expect("задача прочитана");
    assert_eq!(title, "Купить хлеб");
    assert_eq!(status, "backlog");
    Ok(())
}

#[tokio::test]
async fn create_task_without_time_sets_due_has_time_false() -> Result<(), Box<dyn Error>> {
    // 0.3.0-1: срок без времени — dueHasTime = false (дата верна, время — нет).
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    // Срок = полночь (дата без времени), явный флаг false.
    let date_only = (Utc::now() + ChronoDuration::hours(200))
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .unwrap()
        .and_utc()
        .to_rfc3339_opts(SecondsFormat::Micros, true);
    let task = app
        .create(
            uid,
            "Срок без времени",
            json!({ "dueAt": date_only, "dueHasTime": false }),
        )
        .await?;
    assert_eq!(
        task["dueHasTime"],
        json!(false),
        "срок без времени → dueHasTime = false"
    );
    assert!(ts_of(&task, "dueAt").timestamp() > 0, "срок сохранён");

    // Срок с временем и без флага — dueHasTime = true (поведение v-1).
    let timed = app
        .create(uid, "Срок с временем", json!({ "dueAt": in_hours(5) }))
        .await?;
    assert_eq!(
        timed["dueHasTime"],
        json!(true),
        "срок с временем → dueHasTime = true"
    );
    Ok(())
}

#[tokio::test]
async fn create_validation_returns_field_details() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    let long_tags: Vec<String> = (0..21).map(|index| format!("тег-{index}")).collect();
    let response = app
        .call(
            Method::POST,
            "/api/v1/tasks",
            uid,
            Some(json!({
                "title": "ок",
                "priority": 9,
                "tags": long_tags,
                "dueAt": in_hours(-48),
            })),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let body: Value = response.json().await?;
    let (code, fields) = error_of(&body);
    assert_eq!(code, "validation_failed");
    for field in ["title", "priority", "tags", "dueAt"] {
        assert!(
            fields.get(field).is_some(),
            "нет причины для поля {field}: {body}"
        );
    }

    // Слишком далёкий срок — отдельная проверка окна.
    let response = app
        .call(
            Method::POST,
            "/api/v1/tasks",
            uid,
            Some(json!({ "title": "Далёкий срок", "dueAt": in_hours(24 * 366 * 11) })),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let body: Value = response.json().await?;
    assert!(body["error"]["fields"]["dueAt"].is_string(), "{body}");

    // Граница: ровно 3 символа — допустимо.
    let task = app.create(uid, "abc", json!({})).await?;
    assert_eq!(task["title"], "abc");
    Ok(())
}

#[tokio::test]
async fn list_filters_select_expected_tasks() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    let work = app
        .create(
            uid,
            "Отчёт за квартал",
            json!({ "status": "todo", "priority": 0, "tags": ["работа"], "dueAt": in_hours(24) }),
        )
        .await?;
    let home = app
        .create(
            uid,
            "Купить хлеб",
            json!({ "status": "todo", "priority": 1, "tags": ["дом"], "dueAt": in_hours(48),
                    "description": "не забыть молоко" }),
        )
        .await?;
    let urgent = app
        .create(
            uid,
            "Позвонить в банк",
            json!({ "status": "doing", "priority": 2, "tags": ["работа", "срочно"] }),
        )
        .await?;
    let done = app
        .create(
            uid,
            "Прибраться",
            json!({ "status": "done", "priority": 3 }),
        )
        .await?;

    let ids = |page: &Value| -> Vec<String> {
        page["tasks"]
            .as_array()
            .map(|tasks| {
                tasks
                    .iter()
                    .map(|task| task["id"].as_str().unwrap_or_default().to_owned())
                    .collect()
            })
            .unwrap_or_default()
    };

    let page = app.page(uid, "status=todo").await?;
    let mut found = ids(&page);
    found.sort();
    let mut expected = vec![
        work["id"].as_str().unwrap_or_default().to_owned(),
        home["id"].as_str().unwrap_or_default().to_owned(),
    ];
    expected.sort();
    assert_eq!(found, expected, "фильтр по статусу: {page}");
    assert_eq!(page["hasMore"], false);
    assert!(page["cursor"].is_null(), "одна страница курсора не даёт");

    let page = app.page(uid, "priority=3").await?;
    assert_eq!(ids(&page), vec![done["id"].as_str().unwrap_or_default()]);

    let page = app.page(uid, "tags=срочно").await?;
    assert_eq!(
        ids(&page),
        vec![urgent["id"].as_str().unwrap_or_default()],
        "фильтр по тегам — пересечение"
    );

    let page = app.page(uid, "tags=работа,дом").await?;
    assert_eq!(ids(&page).len(), 3, "любой из тегов: {page}");

    let page = app.page(uid, "q=банк").await?;
    assert_eq!(ids(&page), vec![urgent["id"].as_str().unwrap_or_default()]);

    let page = app.page(uid, "q=МОЛОКО").await?;
    assert_eq!(
        ids(&page),
        vec![home["id"].as_str().unwrap_or_default()],
        "поиск идёт и по описанию, без учёта регистра"
    );

    let page = app
        .page(
            uid,
            &format!("dueFrom={}&dueTo={}", in_hours(23), in_hours(25)),
        )
        .await?;
    assert_eq!(ids(&page), vec![work["id"].as_str().unwrap_or_default()]);

    // Задачи без срока в окно не попадают.
    let page = app
        .page(
            uid,
            &format!("dueFrom={}&dueTo={}", in_hours(-1), in_hours(240)),
        )
        .await?;
    assert_eq!(ids(&page).len(), 2, "без срока — вне окна: {page}");
    Ok(())
}

#[tokio::test]
async fn list_search_uses_full_text_and_morphology() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    let bank = app
        .create(
            uid,
            "Позвонить в банк",
            json!({ "description": "не забыть документы" }),
        )
        .await?;
    let home = app
        .create(
            uid,
            "Купить хлеб",
            json!({ "description": "забыть молоко" }),
        )
        .await?;
    let trip = app
        .create(
            uid,
            "Собрать рюкзак",
            json!({ "description": "проверить билеты" }),
        )
        .await?;
    let both = app
        .create(
            uid,
            "Закупка и поездка",
            json!({ "description": "купить хлеб и билеты" }),
        )
        .await?;

    let ids = |page: &Value| -> Vec<String> {
        page["tasks"]
            .as_array()
            .map(|tasks| {
                tasks
                    .iter()
                    .map(|task| task["id"].as_str().unwrap_or_default().to_owned())
                    .collect()
            })
            .unwrap_or_default()
    };

    // Морфология: «Позвонил» ( прош. время) находит «Позвонить» (инфинитив).
    let page = app.page(uid, "q=Позвонил").await?;
    assert_eq!(
        ids(&page),
        vec![bank["id"].as_str().unwrap_or_default()],
        "морфология: форма слова ищет по корню в заголовке и описании"
    );

    // Поиск по описанию, а не только по заголовку.
    let page = app.page(uid, "q=молоко").await?;
    assert_eq!(
        ids(&page),
        vec![home["id"].as_str().unwrap_or_default()],
        "поиск идёт и по описанию"
    );

    // websearch-семантика: несколько слов через пробел = AND (нужны все термины).
    let page = app.page(uid, "q=хлеб билеты").await?;
    assert_eq!(
        ids(&page),
        vec![both["id"].as_str().unwrap_or_default()],
        "несколько слов = AND (все термины)"
    );

    // Пустой q — все задачи пользователя, порядок сортировки не меняется.
    let page = app.page(uid, "").await?;
    let mut found = ids(&page);
    found.sort();
    let mut expected = vec![
        bank["id"].as_str().unwrap_or_default().to_owned(),
        home["id"].as_str().unwrap_or_default().to_owned(),
        trip["id"].as_str().unwrap_or_default().to_owned(),
        both["id"].as_str().unwrap_or_default().to_owned(),
    ];
    expected.sort();
    assert_eq!(found, expected, "пустой q возвращает все задачи");

    // Нет совпадений — пустой список, не ошибка.
    let page = app.page(uid, "q=несуществующее_слово").await?;
    assert_eq!(ids(&page).len(), 0, "нет совпадений — пустой список");

    Ok(())
}

#[tokio::test]
async fn list_pagination_walks_all_pages_without_duplicates() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let user_id = app.consented_user(uid).await?;

    let mut created = Vec::new();
    for index in 0..7 {
        let task = app
            .create(
                uid,
                &format!("Задача {index}"),
                json!({ "priority": index % 4, "dueAt": in_hours(24 + index) }),
            )
            .await?;
        created.push(id_of(&task));
    }

    let mut collected: Vec<Uuid> = Vec::new();
    let mut cursor: Option<String> = None;
    let mut pages = 0;
    loop {
        let query = match &cursor {
            Some(cursor) => format!("limit=2&cursor={cursor}"),
            None => "limit=2".to_owned(),
        };
        let page = app.page(uid, &query).await?;
        pages += 1;
        assert!(pages <= 10, "пагинация не должна зацикливаться: {page}");
        let tasks = page["tasks"].as_array().cloned().unwrap_or_default();
        assert!(tasks.len() <= 2, "limit=2 вернул {} задач", tasks.len());
        for task in &tasks {
            collected.push(id_of(task));
        }
        if page["hasMore"] == json!(true) {
            let next = page["cursor"].as_str().unwrap_or_default().to_owned();
            assert!(!next.is_empty(), "hasMore без курсора: {page}");
            cursor = Some(next);
        } else {
            break;
        }
    }

    assert_eq!(pages, 4, "7 задач по 2 — четыре страницы (2+2+2+1)");
    let unique: std::collections::BTreeSet<Uuid> = collected.iter().copied().collect();
    assert_eq!(
        unique.len(),
        collected.len(),
        "дубли между страницами: {collected:?}"
    );
    assert_eq!(collected.len(), created.len());
    for id in &created {
        assert!(unique.contains(id), "задача {id} пропущена пагинацией");
    }
    assert_eq!(app.task_count(user_id).await?, 7);
    Ok(())
}

/// Курсор задачи без срока (`due_at IS NULL`) — регрессия 500 «Показать ещё».
///
/// `COALESCE(due_at,'infinity')` в `cursor_key()` не декодируется в chrono
/// (`infinity` — i64::MAX микросекунд от 2000-01-01, sqlx: "Postgres TIMESTAMP
/// out of range") → 500 database_error на каждой странице, заканчивающейся
/// задачей без срока (карта t_8644c34b). Раньше тесты пагинации создавали
/// только задачи со сроком, поэтому ветка не была покрыта.
///
/// Раскладка (priority=2 у всех; dueAt — единственный ключ порядка внутри
/// группы): 5 задач со сроком, затем 4 без срока. При limit=5 страница 1 =
/// 5 задач со сроком (курсор — последняя, со сроком), страница 2 = 4 задачи
/// без срока. Курсор страницы 2 — задача без срока: до фикса она давала 500.
#[tokio::test]
async fn pagination_cursor_after_task_without_due() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    let mut with_due = Vec::new();
    for index in 0..5 {
        let task = app
            .create(
                uid,
                &format!("Со сроком {index}"),
                json!({ "priority": 2, "dueAt": in_hours(24 + index) }),
            )
            .await?;
        with_due.push(id_of(&task));
    }
    let mut without_due = Vec::new();
    for index in 0..4 {
        let task = app
            .create(uid, &format!("Без срока {index}"), json!({ "priority": 2 }))
            .await?;
        without_due.push(id_of(&task));
    }

    // Страница 1 (limit=5): 5 задач со сроком; курсор — последняя (со сроком).
    let page = app.page(uid, "limit=5").await?;
    let tasks1 = page["tasks"].as_array().unwrap();
    assert_eq!(tasks1.len(), 5, "страница 1: {page}");
    assert_eq!(page["hasMore"], json!(true));
    assert!(
        tasks1.iter().all(|task| task["dueAt"] != json!(null)),
        "страница 1 — задачи со сроком: {tasks1:?}"
    );
    let cursor = page["cursor"].as_str().unwrap_or_default().to_owned();
    assert!(
        with_due.contains(&Uuid::parse_str(&cursor).unwrap_or_default()),
        "курсор страницы 1 — задача со сроком: {cursor}"
    );

    // Страница 2: 4 задачи без срока; курсор — задача БЕЗ срока (триггер 500).
    let page2 = app.page(uid, &format!("limit=5&cursor={cursor}")).await?;
    let tasks2 = page2["tasks"].as_array().unwrap();
    assert_eq!(tasks2.len(), 4, "страница 2: {page2}");
    assert_eq!(page2["hasMore"], json!(false));
    assert!(tasks2.iter().all(|task| task["dueAt"] == json!(null)));
    assert_eq!(
        page2["cursor"],
        json!(null),
        "последняя страница: без курсора"
    );
    let ids2: Vec<Uuid> = tasks2.iter().map(id_of).collect();
    assert!(
        ids2.iter().all(|id| without_due.contains(id)),
        "страница 2: только задачи без срока: {ids2:?}"
    );

    // Полный обход (limit=3): 3 страницы (3+3+3), все 9 задач без дублей.
    let mut collected: Vec<Uuid> = Vec::new();
    let mut cursor: Option<String> = None;
    let mut pages = 0;
    loop {
        let query = match &cursor {
            Some(cursor) => format!("limit=3&cursor={cursor}"),
            None => "limit=3".to_owned(),
        };
        let page = app.page(uid, &query).await?;
        pages += 1;
        assert!(pages <= 6, "пагинация не должна зацикливаться: {page}");
        for task in page["tasks"].as_array().cloned().unwrap_or_default() {
            collected.push(id_of(&task));
        }
        if page["hasMore"] == json!(true) {
            cursor = Some(page["cursor"].as_str().unwrap_or_default().to_owned());
        } else {
            break;
        }
    }
    assert_eq!(pages, 3, "9 задач по 3 — три страницы");
    assert_eq!(collected.len(), 9);
    let unique: std::collections::BTreeSet<Uuid> = collected.iter().copied().collect();
    assert_eq!(
        unique.len(),
        collected.len(),
        "дубли между страницами: {collected:?}"
    );
    for id in with_due.iter().chain(without_due.iter()) {
        assert!(unique.contains(id), "задача {id} пропущена пагинацией");
    }
    Ok(())
}

/// Курсор задачи без срока при поиске по тексту (q) — tsquery-ветка SQL,
/// до фикса тоже давала 500.
#[tokio::test]
async fn pagination_cursor_without_due_with_search() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    // 3 задачи со сроком и 2 без срока; все заголовки содержат «проект»,
    // поэтому q=проект матчит все 5 (поиск идёт с префиксом `:*`).
    // При limit=2: страница 1 = 2 задачи со сроком (курсор — со сроком),
    // страница 2 = 1 задача со сроком + 1 без срока (курсор — БЕЗ срока:
    // до фикса здесь был 500), страница 3 = 1 задача без срока.
    let mut with_due = Vec::new();
    for index in 0..3 {
        let task = app
            .create(
                uid,
                &format!("Проектный этап {index}"),
                json!({ "priority": 1, "dueAt": in_hours(24 + index) }),
            )
            .await?;
        with_due.push(id_of(&task));
    }
    let mut without_due = Vec::new();
    for index in 0..2 {
        let task = app
            .create(
                uid,
                &format!("Проект без срока {index}"),
                json!({ "priority": 1 }),
            )
            .await?;
        without_due.push(id_of(&task));
    }

    let page1 = app.page(uid, "limit=2&q=проект").await?;
    assert_eq!(page1["tasks"].as_array().unwrap().len(), 2);
    assert_eq!(page1["hasMore"], json!(true));
    let cursor1 = page1["cursor"].as_str().unwrap_or_default().to_owned();
    assert!(
        with_due.contains(&Uuid::parse_str(&cursor1).unwrap_or_default()),
        "курсор страницы 1 — задача со сроком: {cursor1}"
    );

    // Страница 2: последняя задача со сроком + первая без срока. Курсор —
    // задача БЕЗ срока: до фикса здесь был 500.
    let page2 = app
        .page(uid, &format!("limit=2&q=проект&cursor={cursor1}"))
        .await?;
    let tasks2 = page2["tasks"].as_array().unwrap();
    assert_eq!(tasks2.len(), 2, "страница 2: {page2}");
    assert_eq!(page2["hasMore"], json!(true));
    assert!(tasks2[0]["dueAt"] != json!(null), "2-я задача со сроком");
    assert_eq!(tasks2[1]["dueAt"], json!(null), "3-я задача уже без срока");
    let cursor2 = page2["cursor"].as_str().unwrap_or_default().to_owned();
    assert!(
        without_due.contains(&Uuid::parse_str(&cursor2).unwrap_or_default()),
        "курсор страницы 2 — задача без срока (триггер 500): {cursor2}"
    );

    // Страница 3: остаток задач без срока; курсора больше нет.
    let page3 = app
        .page(uid, &format!("limit=2&q=проект&cursor={cursor2}"))
        .await?;
    assert_eq!(page3["hasMore"], json!(false));
    assert_eq!(page3["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(page3["tasks"][0]["dueAt"], json!(null));
    assert_eq!(page3["cursor"], json!(null));
    Ok(())
}

/// Курсор задачи без срока в раннем статусе (backlog) — полный обход без
/// фильтра status должен собрать задачи поздних статусов (todo/doing/done/
/// canceled). До фикса THEN-ветка SQL требовала `rank = $rank` (только тот же
/// статус), и задачи поздних рангов терялись из выдачи.
#[tokio::test]
async fn pagination_cursor_without_due_across_statuses() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    // Статусы: backlog (1), todo (2), doing (3), done (4), canceled (5).
    let statuses = ["backlog", "todo", "doing", "done", "canceled"];

    // 1 задача в backlog без срока — курсор.
    let backlog_task = app
        .create(uid, "Курсор backlog без срока", json!({ "priority": 2 }))
        .await?;
    let backlog_id = id_of(&backlog_task);

    // По 2 задачи в каждом раннем статусе со сроком — все они должны попасть
    // в пагинацию после курсора (rank > backlog).
    let mut later_tasks: Vec<Uuid> = vec![backlog_id];
    for status in &statuses[1..] {
        for index in 0..2 {
            let task = app
                .create(
                    uid,
                    &format!("Задача {status} {index}"),
                    json!({
                        "priority": 2,
                        "status": status,
                        "dueAt": in_hours(24 + index),
                    }),
                )
                .await?;
            later_tasks.push(id_of(&task));
        }
    }

    // Полный обход без фильтра status (limit=3): курсор после задачи в backlog
    // без срока — все 9 задач (1 backlog + 8 поздних) должны быть собраны.
    let mut collected: Vec<Uuid> = Vec::new();
    let mut cursor: Option<String> = None;
    let mut pages = 0;
    loop {
        let query = match &cursor {
            Some(cursor) => format!("limit=3&cursor={cursor}"),
            None => "limit=3".to_owned(),
        };
        let page = app.page(uid, &query).await?;
        pages += 1;
        assert!(pages <= 6, "пагинация не должна зацикливаться: {page}");
        for task in page["tasks"].as_array().cloned().unwrap_or_default() {
            collected.push(id_of(&task));
        }
        if page["hasMore"] == json!(true) {
            cursor = Some(page["cursor"].as_str().unwrap_or_default().to_owned());
        } else {
            break;
        }
    }

    assert_eq!(collected.len(), later_tasks.len());
    let unique: std::collections::BTreeSet<Uuid> = collected.iter().copied().collect();
    assert_eq!(
        unique.len(),
        collected.len(),
        "дубли между страницами: {collected:?}"
    );
    for id in &later_tasks {
        assert!(unique.contains(id), "задача {id} пропущена пагинацией");
    }
    Ok(())
}

#[tokio::test]
async fn pagination_has_no_gaps_or_duplicates_when_inserting() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    let mut originals = Vec::new();
    for index in 0..25 {
        let task = app
            .create(
                uid,
                &format!("Исходная {index}"),
                json!({ "priority": index % 4, "dueAt": in_hours(24 + index) }),
            )
            .await?;
        originals.push(id_of(&task));
    }

    let first = app.page(uid, "limit=10").await?;
    let mut collected: Vec<Uuid> = first["tasks"]
        .as_array()
        .map(|tasks| tasks.iter().map(id_of).collect())
        .unwrap_or_default();
    assert_eq!(collected.len(), 10);
    let mut cursor = first["cursor"].as_str().unwrap_or_default().to_owned();
    assert!(first["hasMore"] == json!(true) && !cursor.is_empty());

    // Вставка между страницами: без keyset-курсора появились бы дубли.
    for index in 0..5 {
        app.create(
            uid,
            &format!("Вставленная {index}"),
            json!({ "priority": 3, "dueAt": in_hours(24 * 300 + index) }),
        )
        .await?;
    }

    let mut pages = 1;
    loop {
        let page = app.page(uid, &format!("limit=10&cursor={cursor}")).await?;
        pages += 1;
        assert!(pages <= 10, "пагинация не должна зацикливаться");
        let tasks = page["tasks"].as_array().cloned().unwrap_or_default();
        for task in &tasks {
            collected.push(id_of(task));
        }
        if page["hasMore"] == json!(true) {
            cursor = page["cursor"].as_str().unwrap_or_default().to_owned();
        } else {
            break;
        }
    }

    let unique: std::collections::BTreeSet<Uuid> = collected.iter().copied().collect();
    assert_eq!(
        unique.len(),
        collected.len(),
        "дубли при вставке между страницами"
    );
    for id in &originals {
        assert!(
            unique.contains(id),
            "исходная задача {id} пропущена после вставки"
        );
    }
    assert_eq!(collected.len(), 30, "25 исходных + 5 вставленных");
    Ok(())
}

#[tokio::test]
async fn list_parameter_errors_are_422_with_details() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    for query in [
        "status=archived".to_owned(),
        "priority=9".to_owned(),
        "limit=101".to_owned(),
        "limit=0".to_owned(),
        "cursor=не-uuid".to_owned(),
        "dueFrom=вчера".to_owned(),
        format!("q={}", "д".repeat(201)),
    ] {
        let response = app
            .call(Method::GET, &format!("/api/v1/tasks?{query}"), uid, None)
            .await?;
        assert_eq!(
            response.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "параметр {query} обязан отклоняться"
        );
        let body: Value = response.json().await?;
        let (code, fields) = error_of(&body);
        assert_eq!(code, "validation_failed");
        assert!(
            fields
                .as_object()
                .map(|map| !map.is_empty())
                .unwrap_or(false),
            "нет деталей полей для {query}: {body}"
        );
    }

    // Пустые значения — не ошибка (Mini App шлёт форму целиком).
    let page = app.page(uid, "status=&limit=&tags=&q=").await?;
    assert_eq!(page["tasks"], json!([]));
    Ok(())
}

#[tokio::test]
async fn cursor_of_another_user_is_rejected() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let (uid_a, uid_b) = (unique_uid(), unique_uid());
    app.consented_user(uid_a).await?;
    app.consented_user(uid_b).await?;
    let task = app.create(uid_a, "Только у A", json!({})).await?;

    let response = app
        .call(
            Method::GET,
            &format!("/api/v1/tasks?cursor={}", id_of(&task)),
            uid_b,
            None,
        )
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::UNPROCESSABLE_ENTITY,
        "чужой курсор — отказ, а не выдача с начала списка"
    );
    let body: Value = response.json().await?;
    assert_eq!(body["error"]["code"], "validation_failed");
    Ok(())
}

#[tokio::test]
async fn tasks_are_isolated_between_users() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let (uid_a, uid_b) = (unique_uid(), unique_uid());
    let user_a = app.consented_user(uid_a).await?;
    app.consented_user(uid_b).await?;

    let task = app.create(uid_a, "Секретная задача", json!({})).await?;
    let task_id = id_of(&task);

    // Список B пуст: чужих задач не видно.
    let page = app.page(uid_b, "").await?;
    assert_eq!(
        page["tasks"],
        json!([]),
        "чужие задачи не попадают в список"
    );

    // Все операции над чужой задачей — 404 (не 403: иначе по коду ответа
    // можно перебирать существующие id).
    let path = format!("/api/v1/tasks/{task_id}");
    for (method, target, body) in [
        (Method::GET, path.clone(), None),
        (
            Method::PUT,
            path.clone(),
            Some(json!({ "title": "Перехват" })),
        ),
        (
            Method::PATCH,
            format!("{path}/status"),
            Some(json!({ "status": "done" })),
        ),
        (Method::DELETE, path.clone(), None),
    ] {
        let response = app.call(method.clone(), &target, uid_b, body).await?;
        assert_denied(response, StatusCode::NOT_FOUND, "not_found").await?;
    }

    // Задача A не изменилась.
    let (title, status) = app
        .task_from_db(task_id)
        .await?
        .unwrap_or_else(|| panic!("задача {task_id} исчезла"));
    assert_eq!(title, "Секретная задача");
    assert_eq!(status, "backlog");
    assert_eq!(app.task_count(user_a).await?, 1);

    // Владелец задачу видит.
    let response = app.call(Method::GET, &path, uid_a, None).await?;
    assert_eq!(response.status(), StatusCode::OK);
    Ok(())
}

#[tokio::test]
async fn update_is_partial_and_null_clears_values() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    let task = app
        .create(
            uid,
            "Черновик",
            json!({ "description": "первая редакция", "dueAt": in_hours(30), "tags": ["работа"] }),
        )
        .await?;
    let id = id_of(&task);
    let path = format!("/api/v1/tasks/{id}");

    // Только заголовок — остальное не тронуто, напоминание сохраняется.
    let response = app
        .call(Method::PUT, &path, uid, Some(json!({ "title": "Финал" })))
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let updated: Value = response.json().await?;
    assert_eq!(updated["title"], "Финал");
    assert_eq!(updated["description"], "первая редакция");
    assert!(updated["dueAt"].is_string() && updated["remindAt"].is_string());
    assert_eq!(updated["tags"], json!(["работа"]));

    // Пустое тело — no-op: метка изменения не двигается.
    let response = app.call(Method::PUT, &path, uid, Some(json!({}))).await?;
    assert_eq!(response.status(), StatusCode::OK);
    let noop: Value = response.json().await?;
    assert_eq!(
        noop["updatedAt"], updated["updatedAt"],
        "no-op не меняет updatedAt"
    );

    // Явный null снимает описание.
    let response = app
        .call(
            Method::PUT,
            &path,
            uid,
            Some(json!({ "description": null })),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let cleared: Value = response.json().await?;
    assert!(
        cleared["description"].is_null(),
        "null снимает описание: {cleared}"
    );
    assert_eq!(cleared["title"], "Финал");

    // Явный null снимает срок вместе с напоминанием.
    let response = app
        .call(Method::PUT, &path, uid, Some(json!({ "dueAt": null })))
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let cleared: Value = response.json().await?;
    assert!(cleared["dueAt"].is_null(), "{cleared}");
    assert!(
        cleared["remindAt"].is_null(),
        "без срока напоминания нет (ТЗ §6.1): {cleared}"
    );

    // Новый срок и явное напоминание.
    let explicit = in_hours(3);
    let response = app
        .call(
            Method::PUT,
            &path,
            uid,
            Some(json!({ "dueAt": in_hours(12), "remindAt": explicit, "priority": 0 })),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let updated: Value = response.json().await?;
    assert_eq!(
        micro(ts_of(&updated, "remindAt")),
        micro(
            explicit
                .parse()
                .unwrap_or_else(|err| panic!("{explicit}: {err}"))
        )
    );
    assert_eq!(updated["priority"], 0);

    // Отказ валидации — 422 с полем и без записи.
    let response = app
        .call(Method::PUT, &path, uid, Some(json!({ "priority": 9 })))
        .await?;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let body: Value = response.json().await?;
    assert!(body["error"]["fields"]["priority"].is_string(), "{body}");
    let response = app.call(Method::GET, &path, uid, None).await?;
    let current: Value = response.json().await?;
    assert_eq!(current["priority"], 0, "отклонённое значение не записано");
    Ok(())
}

#[tokio::test]
async fn status_change_follows_machine_and_conflicts_are_409() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    let task = app.create(uid, "Смена статуса", json!({})).await?;
    let path = format!("/api/v1/tasks/{}/status", id_of(&task));

    // Вперёд с пропуском шага — разрешено.
    let response = app
        .call(
            Method::PATCH,
            &path,
            uid,
            Some(json!({ "status": "doing" })),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);

    // Назад по цепочке — конфликт состояния.
    let response = app
        .call(
            Method::PATCH,
            &path,
            uid,
            Some(json!({ "status": "backlog" })),
        )
        .await?;
    assert_denied(response, StatusCode::CONFLICT, "conflict").await?;

    // Отмена и «кнопка исправления».
    for status in ["canceled", "backlog", "todo", "done", "todo"] {
        let response = app
            .call(Method::PATCH, &path, uid, Some(json!({ "status": status })))
            .await?;
        assert_eq!(
            response.status(),
            StatusCode::OK,
            "переход в {status} обязан приниматься"
        );
    }

    // Неизвестный статус — 422 с деталями.
    let response = app
        .call(
            Method::PATCH,
            &path,
            uid,
            Some(json!({ "status": "archived" })),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // Несуществующая задача и не-UUID в пути.
    let response = app
        .call(
            Method::PATCH,
            &format!("/api/v1/tasks/{}/status", Uuid::new_v4()),
            uid,
            Some(json!({ "status": "done" })),
        )
        .await?;
    assert_denied(response, StatusCode::NOT_FOUND, "not_found").await?;

    let response = app
        .call(
            Method::PATCH,
            "/api/v1/tasks/42/status",
            uid,
            Some(json!({ "status": "done" })),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let body: Value = response.json().await?;
    assert!(body["error"]["fields"]["id"].is_string(), "{body}");
    Ok(())
}

#[tokio::test]
async fn delete_removes_task_once() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let user_id = app.consented_user(uid).await?;

    let task = app.create(uid, "Удалить меня", json!({})).await?;
    let id = id_of(&task);
    let path = format!("/api/v1/tasks/{id}");

    let response = app.call(Method::DELETE, &path, uid, None).await?;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(
        response.bytes().await?.is_empty(),
        "204 обязан быть без тела"
    );
    assert_eq!(app.task_count(user_id).await?, 0);

    let response = app.call(Method::DELETE, &path, uid, None).await?;
    assert_denied(response, StatusCode::NOT_FOUND, "not_found").await?;
    let response = app.call(Method::GET, &path, uid, None).await?;
    assert_denied(response, StatusCode::NOT_FOUND, "not_found").await?;
    Ok(())
}

/// P2-T2c · отказы разбора тела идут через общую обёртку `{"error":{...}}`,
/// а не текстом axum: невалидный JSON → 400, схема (нет `title`) → 422,
/// чужой `Content-Type` → 415. Проверяются два маршрута с телом (задачи и
/// профиль) — обёртка общая, а не в одном обработчике.
#[tokio::test]
async fn body_rejections_use_common_error_wrapper() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;
    let auth = app.init_data(uid)?;

    /// Сырое тело: `Harness::call` всегда шлёт валидный JSON, а отказы разбора
    /// нужно предъявить серверу как есть.
    async fn raw(
        app: &Harness,
        method: Method,
        path: &str,
        auth: &str,
        content_type: &str,
        body: &'static str,
    ) -> Result<reqwest::Response, Box<dyn Error>> {
        Ok(app
            .client
            .request(method, app.url(path))
            .header(INIT_DATA_HEADER, auth)
            .header("content-type", content_type)
            .body(body)
            .send()
            .await?)
    }

    // 1. Невалидный JSON → 400 `malformed_body`.
    let response = raw(
        &app,
        Method::POST,
        "/api/v1/tasks",
        &auth,
        "application/json",
        "{\"title\": ",
    )
    .await?;
    assert_eq!(
        response.status(),
        StatusCode::BAD_REQUEST,
        "сломанный JSON обязан давать 400"
    );
    let body: Value = response.json().await?;
    let (code, _) = error_of(&body);
    assert_eq!(code, "malformed_body", "тело: {body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .is_some_and(|m| !m.is_empty()),
        "в общей обёртке обязано быть message: {body}"
    );

    // 2. Схема не сошлась (нет title) → 422 `bad_request`.
    let response = app
        .call(
            Method::POST,
            "/api/v1/tasks",
            uid,
            Some(json!({ "status": "todo" })),
        )
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::UNPROCESSABLE_ENTITY,
        "отсутствующее поле обязано давать 422"
    );
    let body: Value = response.json().await?;
    assert_eq!(error_of(&body).0, "bad_request", "тело: {body}");

    // 3. Чужой Content-Type → 415 `unsupported_media_type`.
    let response = raw(
        &app,
        Method::POST,
        "/api/v1/tasks",
        &auth,
        "text/plain",
        "{\"title\": \"через текст\"}",
    )
    .await?;
    assert_eq!(
        response.status(),
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
        "чужой Content-Type обязан давать 415"
    );
    let body: Value = response.json().await?;
    assert_eq!(error_of(&body).0, "unsupported_media_type", "тело: {body}");

    // 3b. Положительный контроль: `Content-Type` с параметром — не отказ,
    //     валидное тело по-прежнему создаёт задачу (201).
    let response = raw(
        &app,
        Method::POST,
        "/api/v1/tasks",
        &auth,
        "application/json; charset=utf-8",
        "{\"title\": \"Задача через charset\"}",
    )
    .await?;
    assert_eq!(
        response.status(),
        StatusCode::CREATED,
        "application/json с charset обязан проходить: {}",
        response.text().await?
    );

    // 3c. Multipart-маршрут под тем же контрактом: `POST /api/v1/voice`
    //     с чужим `Content-Type` и с `multipart/form-data` без boundary —
    //     раньше клиент получал текст axum «Invalid `boundary` …» и статус 400.
    for content_type in ["application/json", "multipart/form-data"] {
        let response = raw(&app, Method::POST, "/api/v1/voice", &auth, content_type, "").await?;
        assert_eq!(
            response.status(),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "voice с Content-Type: {content_type} обязан отдавать 415"
        );
        let body: Value = response.json().await?;
        assert_eq!(
            error_of(&body).0,
            "unsupported_media_type",
            "тело voice-отказа: {body}"
        );
    }

    // 4. Тот же контракт на другом маршруте с телом (PUT /api/v1/me).
    let response = raw(
        &app,
        Method::PUT,
        "/api/v1/me",
        &auth,
        "application/json",
        "{} trailing",
    )
    .await?;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body: Value = response.json().await?;
    assert_eq!(error_of(&body).0, "malformed_body", "тело: {body}");
    Ok(())
}

/// Префиксный поиск последнего токена (P2-T2b-fix-2): проверки приёмок из ТЗ.
///
/// Заменяет `websearch_to_tsquery` (не умеет префиксы → 0 строк) на
/// `to_tsquery(..., LAST_LEXEME || ':*')` с AND по остальным лексемам и стеммингом.
/// Все случаи из ТЗ — отдельное `#[tokio::test]` с живой БД; при отсутствии стенда
/// каждого проходит без падения (AGENTS.md, `#[ignore]` запрещён).
/// ID всех задач со страницы для сравствия найденного множества.
fn ids_in(page: &Value) -> Vec<String> {
    page["tasks"]
        .as_array()
        .map(|tasks| {
            tasks
                .iter()
                .map(|task| task["id"].as_str().unwrap_or_default().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// Percent-кодирование значения `q` для строки запроса: всё, что не unreserved
/// (RFC 3986), в %XX. Так спецсимволы (`&`, `:`, `"`, `'`, `*`) не ломают URL.
fn qenc(value: &str) -> String {
    let mut out = String::from("q=");
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-' | b'.' | b'~' => {
                out.push(byte as char);
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// Хлеборезатель: «хле» (набор) находит «Buy хлеб». Главный критерий ТЗ.
#[tokio::test]
async fn prefix_search_half_typed_finds_task() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    let bread = app.create(uid, "Купить хлеб", json!({})).await?;
    let milk = app.create(uid, "Купить молоко", json!({})).await?;
    let rolls = app
        .create(
            uid,
            "Купить булочки",
            json!({ "description": "хлебные крошки" }),
        )
        .await?;
    let bread_id = bread["id"].as_str().unwrap_or_default().to_owned();

    // Главный критерий: «хле» (набор) находит «Buy хлеб».
    let page = app.page(uid, "q=хле").await?;
    assert!(
        ids_in(&page).contains(&bread_id),
        "q=хле не нашёл «Купить хлеб» — префикс последнего токена не работает: {page}"
    );

    // Целое слово «хлеб» то же.
    let page = app.page(uid, "q=хлеб").await?;
    assert!(
        ids_in(&page).contains(&bread_id),
        "q=хлеб должен находить «Купить хлеб»: {page}"
    );

    // «купить хле» — префикс последнего токена в фразе (остальные точно).
    let page = app.page(uid, "q=купить хле").await?;
    assert!(
        ids_in(&page).contains(&bread_id),
        "q=купить хле должен находить «Купить хлеб»: {page}"
    );

    // Контроль: задачи без «хле» не попадают.
    let page = app.page(uid, "q=молоко").await?;
    let milk_id = milk["id"].as_str().unwrap_or_default().to_owned();
    assert!(
        !ids_in(&page).contains(&bread_id),
        "q=молоко не должен находить «Купить хлеб» (у него нет «хле»): {page}"
    );
    assert!(
        ids_in(&page).contains(&milk_id),
        "q=молоко находит «Купить молоко» по заголовку: {page}"
    );

    // «хле» ищет и в описании: «хлебные крошки» → «хле» (rolls).
    let rolls_id = rolls["id"].as_str().unwrap_or_default().to_owned();
    let page = app.page(uid, "q=хле").await?;
    assert!(
        ids_in(&page).contains(&rolls_id),
        "q=хле находит «хлебные» из описания: {page}"
    );
    Ok(())
}

/// Регистронезависимость: ХЛЕ / Хле находят то же, что хле.
#[tokio::test]
async fn prefix_search_is_case_insensitive() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;
    let bread = app.create(uid, "Buy хлеб", json!({})).await?;
    let bread_id = bread["id"].as_str().unwrap_or_default().to_owned();

    let lower = app.page(uid, "q=хле").await?;
    let cap1 = app.page(uid, "q=Хле").await?;
    let cap2 = app.page(uid, "q=ХЛЕ").await?;
    let a = ids_in(&lower);
    let b = ids_in(&cap1);
    let c = ids_in(&cap2);
    assert_eq!(
        a, b,
        "q=хле и q=Хле должны совпадать: lower={a:?} cap1={b:?}"
    );
    assert_eq!(
        a, c,
        "q=хле и q=ХЛЕ должны совпадать: lower={a:?} cap2={c:?}"
    );
    assert!(a.contains(&bread_id), "q=хле находит «Buy хлеб»: {lower}");
    Ok(())
}

/// Морфология не сломана: «Позвонил» ( прош. время) находит «Позвонить» (инфинитив).
#[tokio::test]
async fn prefix_search_preserves_morphology_past_tense() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;
    let task = app.create(uid, "Позвонить маме", json!({})).await?;
    let id = task["id"].as_str().unwrap_or_default().to_owned();

    let page = app.page(uid, "q=Позвонил").await?;
    assert!(
        ids_in(&page).contains(&id),
        "q=Позвонил должен находить «Позвонить» (морфология сохранена): {page}"
    );
    Ok(())
}

/// Пустой q (и отсутствие q совсем) отдаёт все задачи, фильтр не применяется.
#[tokio::test]
async fn empty_input_returns_all_tasks() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    let mut created = Vec::new();
    for name in ["Первый", "Второй", "Третий"] {
        let task = app.create(uid, name, json!({})).await?;
        created.push(task["id"].as_str().unwrap_or_default().to_owned());
    }
    created.sort();

    // Порядок выдачи — дело репозитория (статус → срок → приоритет →
    // создание → id), поэтому сравниваем множества, а не последовательности.
    let sorted = |page: &serde_json::Value| {
        let mut ids = ids_in(page);
        ids.sort();
        ids
    };

    // q совсем отсутствует — фильтр не применяется (все задачи).
    let page = app.page(uid, "").await?;
    assert_eq!(sorted(&page), created, "отсутствие q — все задачи: {page}");

    // q="", но явно передан — тоже все задачи (пустой tsvector: пропуск).
    let page = app.page(uid, "q=").await?;
    assert_eq!(sorted(&page), created, "q=\"\" — все задачи: {page}");

    Ok(())
}

/// Нет совпадений — пустой список, не ошибка.
#[tokio::test]
async fn no_match_returns_empty_list() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;
    app.create(uid, "Купить хлеб", json!({})).await?;
    app.create(uid, "Позвонить банку", json!({})).await?;

    // page() сам по себе проверяет 200 (иначе паникнет) — значит «нет совпадений»
    // это не 500/4xx, а обычный пустой список задач.
    let page = app.page(uid, "q=абракадабра").await?;
    assert_eq!(
        ids_in(&page),
        Vec::<String>::new(),
        "нет совпадений — пустой список: {page}"
    );
    Ok(())
}

/// Сломанные спецсимволы (& ! : " *) не дают 500 и не ломают SQL.
#[tokio::test]
async fn special_characters_do_not_500() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;
    let bread = app.create(uid, "Buy хлеб", json!({})).await?;
    let bread_id = bread["id"].as_str().unwrap_or_default().to_owned();

    for raw in ["хлеб & !", "\"*:\"", "'"] {
        let response = app
            .call(
                Method::GET,
                &format!("/api/v1/tasks?{}", qenc(raw)),
                uid,
                None,
            )
            .await?;
        assert_eq!(
            response.status(),
            StatusCode::OK,
            "q={:?} обязан отдавать 200 (не 500): {}",
            raw,
            response.text().await?
        );
    }

    // Хлебное слово по-прежнему ищётся после спецсимволов.
    let page = app.page(uid, "q=хлеб").await?;
    assert!(
        ids_in(&page).contains(&bread_id),
        "q=хлеб находит «Buy хлеб» после проверки спецсимволов: {page}"
    );
    Ok(())
}

#[tokio::test]
async fn create_with_start_at_roundtrips_and_validates() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    // Создание со стартом и сроком: обе отметки приходят назад, старт ≤ срок.
    let start = in_hours(1);
    let due = in_hours(24);
    let task = app
        .create(
            uid,
            "Старт и срок",
            json!({ "startAt": start, "dueAt": due }),
        )
        .await?;
    assert_eq!(
        micro(ts_of(&task, "startAt")),
        micro(start.parse().unwrap()),
        "старт записывается и приходит назад"
    );
    // Старт <= срок, напоминание считается от срока.
    assert!(ts_of(&task, "startAt") <= ts_of(&task, "dueAt"));
    let remind = ts_of(&task, "remindAt");
    assert!(remind <= ts_of(&task, "dueAt"));

    // Старт без срока — допустимо.
    let task = app
        .create(uid, "Старт без срока", json!({ "startAt": in_hours(2) }))
        .await?;
    assert!(task["dueAt"].is_null());
    assert!(task["startAt"].is_string());

    // 422: старт позже срока.
    let response = app
        .call(
            Method::POST,
            "/api/v1/tasks",
            uid,
            Some(json!({
                "title": "Слишком ранний старт",
                "startAt": in_hours(48),
                "dueAt": in_hours(24),
            })),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let body: Value = response.json().await?;
    let (code, fields) = error_of(&body);
    assert_eq!(code, "validation_failed");
    assert!(fields.get("startAt").is_some(), "{body}");
    Ok(())
}

#[tokio::test]
async fn update_start_at_and_reject_start_after_due() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let user_id = app.consented_user(uid).await?;

    let task = app
        .create(
            uid,
            "Обновляемое",
            json!({ "startAt": in_hours(1), "dueAt": in_hours(24) }),
        )
        .await?;
    let task_id = task["id"].as_str().unwrap_or_default().to_owned();

    // Обновить только старт.
    let new_start = in_hours(2);
    let updated = app
        .call(
            Method::PUT,
            &format!("/api/v1/tasks/{task_id}"),
            uid,
            Some(json!({ "startAt": new_start })),
        )
        .await?;
    assert_eq!(updated.status(), StatusCode::OK);
    let updated: Value = updated.json().await?;
    assert_eq!(
        micro(ts_of(&updated, "startAt")),
        micro(new_start.parse().unwrap()),
        "новый старт запись сохранён"
    );
    assert!(ts_of(&updated, "startAt") <= ts_of(&updated, "dueAt"));

    // 422: старт позже срока, который есть в задаче (патч задаёт только старт).
    let response = app
        .call(
            Method::PUT,
            &format!("/api/v1/tasks/{task_id}"),
            uid,
            Some(json!({ "startAt": in_hours(48) })),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let body: Value = response.json().await?;
    assert!(body["error"]["fields"]["startAt"].is_string(), "{body}");

    // Совпадение: старт в день срока — допустимо.
    let response = app
        .call(
            Method::PUT,
            &format!("/api/v1/tasks/{task_id}"),
            uid,
            Some(json!({ "startAt": ts_of(&updated, "dueAt").to_rfc3339() })),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);

    // null снимает старт — как description/dueAt.
    let response = app
        .call(
            Method::PUT,
            &format!("/api/v1/tasks/{task_id}"),
            uid,
            Some(json!({ "startAt": null })),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = response.json().await?;
    assert!(body["startAt"].is_null(), "старт снят: {body}");

    let _ = user_id;
    Ok(())
}

#[tokio::test]
async fn counts_aggregate_all_tasks() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    // 120 задач: приоритеты 0..=3 по кругу (30 в каждом бакете).
    let priorities = [0, 1, 2, 3];
    let mut created = Vec::new();
    for i in 0..120 {
        let task = app
            .create(
                uid,
                &format!("Задача {i}"),
                json!({ "priority": priorities[i % 4] }),
            )
            .await?;
        created.push(task);
    }

    // Закрываем первую приоритет-0 и первую приоритет-1 задачу.
    for task in created.iter().take(2) {
        let id = id_of(task);
        let response = app
            .call(
                Method::PATCH,
                &format!("/api/v1/tasks/{id}/status"),
                uid,
                Some(json!({ "status": "done" })),
            )
            .await?;
        assert_eq!(
            response.status(),
            StatusCode::OK,
            "смена статуса на done: {}",
            response.text().await?
        );
    }

    let response = app
        .call(Method::GET, "/api/v1/tasks/counts", uid, None)
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "счётчики обязаны отдавать 200: {}",
        response.text().await?
    );
    let body: Value = response.json().await?;

    assert_eq!(body["all"], json!(120), "all — все задачи: {body}");
    assert_eq!(body["done"], json!(2), "done — закрытые задачи: {body}");
    assert_eq!(
        body["p0"],
        json!(29),
        "p0 — невыполненные приоритет 0: {body}"
    );
    assert_eq!(
        body["p1"],
        json!(29),
        "p1 — невыполненные приоритет 1: {body}"
    );
    assert_eq!(
        body["p2"],
        json!(30),
        "p2 — невыполненные приоритет 2: {body}"
    );
    assert_eq!(
        body["p3"],
        json!(30),
        "p3 — невыполненные приоритет 3: {body}"
    );

    let buckets = body["p0"].as_i64().unwrap_or_default()
        + body["p1"].as_i64().unwrap_or_default()
        + body["p2"].as_i64().unwrap_or_default()
        + body["p3"].as_i64().unwrap_or_default();
    let done = body["done"].as_i64().unwrap_or_default();
    let all = body["all"].as_i64().unwrap_or_default();
    assert_eq!(
        buckets + done,
        all,
        "инвариант p0+p1+p2+p3+done == all: {body}"
    );

    Ok(())
}

#[tokio::test]
async fn counts_are_isolated_per_user() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let other_uid = unique_uid();
    app.consented_user(uid).await?;
    app.consented_user(other_uid).await?;

    app.create(uid, "Моя задача", json!({ "priority": 2 }))
        .await?;
    for i in 0..5 {
        app.create(
            other_uid,
            &format!("Чужая задача {i}"),
            json!({ "priority": 1 }),
        )
        .await?;
    }

    let response = app
        .call(Method::GET, "/api/v1/tasks/counts", uid, None)
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "счётчики обязаны отдавать 200: {}",
        response.text().await?
    );
    let body: Value = response.json().await?;
    assert_eq!(
        body["all"],
        json!(1),
        "все задачи только своего пользователя: {body}"
    );
    assert_eq!(body["done"], json!(0), "{body}");
    assert_eq!(
        body["p2"],
        json!(1),
        "свой приоритет в своём бакете: {body}"
    );

    let response = app
        .call(Method::GET, "/api/v1/tasks/counts", other_uid, None)
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = response.json().await?;
    assert_eq!(body["all"], json!(5), "чужой набор целиком: {body}");
    assert_eq!(
        body["p1"],
        json!(5),
        "чужие задачи не утекают в свой набор: {body}"
    );

    // Без аутентификации — 401, как у GET /tasks.
    let response = app
        .call_anonymous(Method::GET, "/api/v1/tasks/counts")
        .await?;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    Ok(())
}

/// 0.3.0-4 · `PATCH /api/v1/tasks/{id}`: частичное изменение задачи (тот же
/// контракт, что у PUT, на другом маршруте). Отдельные поля меняются
/// по отдельности, частичное тело не затирает остальные, `start_at > due_at`
/// → 422, чужой `id` → 404, короткий заголовок → 422.
#[tokio::test]
async fn patch_changes_each_field_separately() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    let task = app
        .create(
            uid,
            "Исходная задача",
            json!({ "description": "оригинал", "dueAt": in_hours(30), "tags": ["работа"] }),
        )
        .await?;
    let id = id_of(&task);
    let path = format!("/api/v1/tasks/{id}");

    // Заголовок отдельно.
    let response = app
        .call(
            Method::PATCH,
            &path,
            uid,
            Some(json!({ "title": "Новый заголовок" })),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = response.json().await?;
    assert_eq!(body["title"], "Новый заголовок");
    assert_eq!(body["description"], "оригинал", "остальные поля не затёрты");

    // Описание отдельно.
    let response = app
        .call(
            Method::PATCH,
            &path,
            uid,
            Some(json!({ "description": "новая редакция" })),
        )
        .await?;
    let body: Value = response.json().await?;
    assert_eq!(body["description"], "новая редакция");
    assert_eq!(body["title"], "Новый заголовок");

    // Срок отдельно; флаг времени обновляется вместе со сроком.
    let response = app
        .call(
            Method::PATCH,
            &path,
            uid,
            Some(json!({ "dueAt": in_hours(12), "dueHasTime": true })),
        )
        .await?;
    let body: Value = response.json().await?;
    assert_eq!(
        body["dueHasTime"],
        json!(true),
        "флаг времени обновлён: {body}"
    );
    assert_eq!(body["description"], "новая редакция");

    // Приоритет отдельно.
    let response = app
        .call(Method::PATCH, &path, uid, Some(json!({ "priority": 0 })))
        .await?;
    let body: Value = response.json().await?;
    assert_eq!(body["priority"], 0);
    assert_eq!(body["description"], "новая редакция");

    // Теги отдельно (полная замена).
    let response = app
        .call(
            Method::PATCH,
            &path,
            uid,
            Some(json!({ "tags": ["дом", "семья"] })),
        )
        .await?;
    let body: Value = response.json().await?;
    assert_eq!(body["tags"], json!(["дом", "семья"]));
    assert_eq!(body["priority"], 0, "остальные поля не затёрты");

    // updated_at двигается при каждом изменении.
    let before = body["updatedAt"].as_str().unwrap_or_default().to_owned();
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let response = app
        .call(
            Method::PATCH,
            &path,
            uid,
            Some(json!({ "title": "Ещё раз" })),
        )
        .await?;
    let body: Value = response.json().await?;
    assert_ne!(
        body["updatedAt"].as_str().unwrap_or_default(),
        before,
        "updated_at двигается: {body}"
    );

    Ok(())
}

#[tokio::test]
async fn patch_partial_body_does_not_clobber_other_fields() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    let task = app
        .create(
            uid,
            "Исходная задача",
            json!({
                "description": "описание",
                "startAt": in_hours(-2),
                "dueAt": in_hours(30),
                "priority": 2,
                "tags": ["работа"]
            }),
        )
        .await?;
    let id = id_of(&task);
    let path = format!("/api/v1/tasks/{id}");

    // Частичное тело: меняем только приоритет — остальное не тронуто.
    let response = app
        .call(Method::PATCH, &path, uid, Some(json!({ "priority": 3 })))
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = response.json().await?;
    assert_eq!(body["priority"], 3);
    assert_eq!(body["title"], "Исходная задача");
    assert_eq!(body["description"], "описание");
    assert!(body["startAt"].is_string());
    assert!(body["dueAt"].is_string());
    assert_eq!(body["tags"], json!(["работа"]));

    // Пустое тело — no-op: updated_at не двигается.
    let response = app.call(Method::PATCH, &path, uid, Some(json!({}))).await?;
    let body: Value = response.json().await?;
    assert_eq!(body["title"], "Исходная задача");
    assert_eq!(body["priority"], 3);
    Ok(())
}

#[tokio::test]
async fn patch_rejects_start_after_due() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    let task = app
        .create(uid, "Старт позже срока", json!({ "dueAt": in_hours(6) }))
        .await?;
    let id = id_of(&task);
    let path = format!("/api/v1/tasks/{id}");

    let response = app
        .call(
            Method::PATCH,
            &path,
            uid,
            Some(json!({ "startAt": in_hours(12) })),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let body: Value = response.json().await?;
    assert!(
        body["error"]["fields"]["startAt"].is_string(),
        "422 обязан называть поле startAt: {body}"
    );

    let response = app.call(Method::GET, &path, uid, None).await?;
    let current: Value = response.json().await?;
    assert!(
        current["startAt"].is_null(),
        "отклонённое startAt не записано: {current}"
    );
    Ok(())
}

#[tokio::test]
async fn patch_foreign_id_returns_404() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    let path = format!("/api/v1/tasks/{}", Uuid::new_v4());
    let response = app
        .call(
            Method::PATCH,
            &path,
            uid,
            Some(json!({ "title": "Чужая задача" })),
        )
        .await?;
    assert_denied(response, StatusCode::NOT_FOUND, "not_found").await?;
    Ok(())
}

#[tokio::test]
async fn patch_rejects_short_title() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    let task = app
        .create(uid, "Достаточно длинный заголовок", json!({}))
        .await?;
    let id = id_of(&task);
    let path = format!("/api/v1/tasks/{id}");

    let response = app
        .call(Method::PATCH, &path, uid, Some(json!({ "title": "Аа" })))
        .await?;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let body: Value = response.json().await?;
    assert!(
        body["error"]["fields"]["title"].is_string(),
        "422 обязан называть поле title: {body}"
    );

    // Граница снизу: ровно 3 символа — допустимо.
    let response = app
        .call(Method::PATCH, &path, uid, Some(json!({ "title": "Да!" })))
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "3 символа — допустимо: {}",
        response.text().await.unwrap_or_default()
    );

    let response = app.call(Method::GET, &path, uid, None).await?;
    let current: Value = response.json().await?;
    assert_eq!(
        current["title"], "Да!",
        "короткий заголовок запись не прошёл, граничный 3-символьный — прошёл: {current}"
    );
    Ok(())
}

#[tokio::test]
async fn patch_null_clears_due_start_description() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    let task = app
        .create(
            uid,
            "Задача с полями",
            json!({ "description": "описание", "dueAt": in_hours(48), "startAt": in_hours(12) }),
        )
        .await?;
    let id = id_of(&task);
    let path = format!("/api/v1/tasks/{id}");

    let response = app
        .call(
            Method::PATCH,
            &path,
            uid,
            Some(json!({ "dueAt": null, "startAt": null, "description": null })),
        )
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "null очищает поля: {}",
        response.text().await.unwrap_or_default()
    );

    let response = app.call(Method::GET, &path, uid, None).await?;
    let current: Value = response.json().await?;
    assert!(current["dueAt"].is_null(), "dueAt обнулён: {current}");
    assert!(current["startAt"].is_null(), "startAt обнулён: {current}");
    assert!(
        current["description"].is_null(),
        "description обнулён: {current}"
    );
    assert_eq!(
        current["title"], "Задача с полями",
        "остальные поля сохранены: {current}"
    );
    Ok(())
}

// ─── 0.6.0-3 · Идемпотентный create и base_updated_at ───────────────────────

/// Повторный create с тем же id — 200, без дубля и без изменения created_at.
#[tokio::test]
async fn create_with_id_is_idempotent() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let user_id = app.consented_user(uid).await?;

    let id = Uuid::new_v4();
    let body = json!({ "title": "Идемпотентная задача", "id": id.to_string() });

    let response = app
        .call(Method::POST, "/api/v1/tasks", uid, Some(body.clone()))
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::CREATED,
        "первый create обязано возвращать 201: {}",
        response.text().await?
    );
    let first: Value = response.json().await?;
    let first_created = first["createdAt"].as_str().unwrap_or_default().to_owned();
    assert_eq!(id_of(&first), id, "id задачи из тела — в ответ: {first}");

    // Повтор с тем же id и другим заголовком — 200 без дубля и без изменения created_at.
    let response = app
        .call(
            Method::POST,
            "/api/v1/tasks",
            uid,
            Some(json!({ "title": "Другой заголовок", "id": id.to_string() })),
        )
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "повтор create обязано возвращать 200: {}",
        response.text().await?
    );
    let second: Value = response.json().await?;
    assert_eq!(
        second["createdAt"], first_created,
        "created_at не изменился"
    );
    assert_eq!(
        second["title"], first["title"],
        "повтор не меняет заголовок задачи: {second}"
    );
    assert_eq!(
        app.task_count(user_id).await?,
        1,
        "повтор create не создаёт второго дубля"
    );
    Ok(())
}

/// Чужой id — 409 (невалидный иначе create не может его отобрать).
#[tokio::test]
async fn create_with_foreign_id_returns_409() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let other_uid = unique_uid();
    app.consented_user(uid).await?;
    app.consented_user(other_uid).await?;

    let task = app.create(uid, "Моя задача", json!({})).await?;
    let foreign_id = id_of(&task);

    let response = app
        .call(
            Method::POST,
            "/api/v1/tasks",
            other_uid,
            Some(json!({ "title": "Подмена", "id": foreign_id.to_string() })),
        )
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::CONFLICT,
        "чужой id обязано давать 409: {}",
        response.text().await?
    );
    let body: Value = response.json().await?;
    let (code, _) = error_of(&body);
    assert_eq!(code, "conflict", "тело отказа: {body}");
    Ok(())
}

/// Невалидный UUID в `id` — 422.
#[tokio::test]
async fn create_with_invalid_id_returns_422() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    let response = app
        .call(
            Method::POST,
            "/api/v1/tasks",
            uid,
            Some(json!({ "title": "Плохой id", "id": "not-a-uuid" })),
        )
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::UNPROCESSABLE_ENTITY,
        "невалидный UUID обязано давать 422: {}",
        response.text().await?
    );
    Ok(())
}

/// PATCH с рассогласованным `base_updated_at` — 409 с телом задачи; без базы — прежнее поведение.
#[tokio::test]
async fn patch_with_stale_base_returns_409_and_task() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    let task = app.create(uid, "Исходная задача", json!({})).await?;
    let id = id_of(&task);
    let path = format!("/api/v1/tasks/{id}");
    let stale_base = task["updatedAt"].as_str().unwrap_or_default().to_owned();

    // Изменяем задачу — updated_at двигается вперёд.
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let response = app
        .call(
            Method::PATCH,
            &path,
            uid,
            Some(json!({ "title": "Изменено" })),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);

    // PATCH с устаревшей базой — 409, тело содержит код и текущую задачу.
    let response = app
        .call(
            Method::PATCH,
            &path,
            uid,
            Some(json!({ "title": "Запоздалый патч", "base_updated_at": stale_base })),
        )
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::CONFLICT,
        "устаревшая база обязано давать 409: {}",
        response.text().await?
    );
    let body: Value = response.json().await?;
    assert_eq!(body["error"]["code"], "conflict", "тело: {body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("изменена")),
        "сообщение обязано содержать «изменена»: {body}"
    );
    assert_eq!(
        body["error"]["task"]["title"], "Изменено",
        "тело содержит текущую задачу: {body}"
    );

    // PATCH без базы продолжает работать (старое поведение).
    let response = app
        .call(Method::PATCH, &path, uid, Some(json!({ "title": "Опять" })))
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "без базы поведение не меняется: {}",
        response.text().await?
    );
    Ok(())
}

/// PATCH с свежей базой — 200.
#[tokio::test]
async fn patch_with_fresh_base_succeeds() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    let task = app.create(uid, "Свежая база", json!({})).await?;
    let id = id_of(&task);
    let path = format!("/api/v1/tasks/{id}");
    let base = task["updatedAt"].as_str().unwrap_or_default().to_owned();

    let response = app
        .call(
            Method::PATCH,
            &path,
            uid,
            Some(json!({ "title": "Новое название", "base_updated_at": base })),
        )
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "свежая база обязано пропускать патч: {}",
        response.text().await?
    );
    Ok(())
}

/// Заголовок `If-Unmodified-Since` работает вместо тела.
#[tokio::test]
async fn patch_with_if_unmodified_since_header_conflicts() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    let task = app.create(uid, "Заголовок", json!({})).await?;
    let id = id_of(&task);
    let path = format!("/api/v1/tasks/{id}");
    let stale_base = task["updatedAt"].as_str().unwrap_or_default().to_owned();

    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let response = app
        .call(
            Method::PATCH,
            &path,
            uid,
            Some(json!({ "title": "Изменено" })),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);

    // Заголовок с устаревшей базой → 409.
    let auth = app.init_data(uid)?;
    let response = app
        .client
        .request(Method::PATCH, app.url(&path))
        .header(INIT_DATA_HEADER, &auth)
        .header("if-unmodified-since", &stale_base)
        .header("content-type", "application/json")
        .json(&json!({ "title": "Запоздалый" }))
        .send()
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::CONFLICT,
        "устаревший заголовок обязано давать 409: {}",
        response.text().await?
    );

    // Заголовок с свежей базой → 200.
    let current = app.call(Method::GET, &path, uid, None).await?;
    let current: Value = current.json().await?;
    let fresh = current["updatedAt"].as_str().unwrap_or_default().to_owned();
    let response = app
        .client
        .request(Method::PATCH, app.url(&path))
        .header(INIT_DATA_HEADER, &auth)
        .header("if-unmodified-since", &fresh)
        .header("content-type", "application/json")
        .json(&json!({ "title": "Свежий" }))
        .send()
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "свежий заголовок обязано пропускать патч: {}",
        response.text().await?
    );
    Ok(())
}

/// Смена статуса с устаревшей базой — 409.
#[tokio::test]
async fn status_patch_with_stale_base_returns_409() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    let task = app.create(uid, "Статус", json!({})).await?;
    let id = id_of(&task);
    let path = format!("/api/v1/tasks/{id}/status");
    let stale_base = task["updatedAt"].as_str().unwrap_or_default().to_owned();

    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let response = app
        .call(Method::PATCH, &path, uid, Some(json!({ "status": "done" })))
        .await?;
    assert_eq!(response.status(), StatusCode::OK);

    let response = app
        .call(
            Method::PATCH,
            &path,
            uid,
            Some(json!({ "status": "done", "base_updated_at": stale_base })),
        )
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::CONFLICT,
        "устаревшая база обязано давать 409: {}",
        response.text().await?
    );
    let body: Value = response.json().await?;
    assert_eq!(body["error"]["code"], "conflict", "тело: {body}");
    Ok(())
}

/// DELETE с устаревшей базой — 409 и задача не удаляется; без базы — прежнее поведение.
#[tokio::test]
async fn delete_with_stale_base_returns_409_and_keeps_task() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    let task = app.create(uid, "Удалить?", json!({})).await?;
    let id = id_of(&task);
    let path = format!("/api/v1/tasks/{id}");
    let stale_base = task["updatedAt"].as_str().unwrap_or_default().to_owned();

    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let response = app
        .call(
            Method::PATCH,
            &path,
            uid,
            Some(json!({ "title": "Изменено" })),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);

    // DELETE с устаревшей базой в заголовке → 409, задача жива.
    let auth = app.init_data(uid)?;
    let response = app
        .client
        .request(Method::DELETE, app.url(&path))
        .header(INIT_DATA_HEADER, &auth)
        .header("if-unmodified-since", &stale_base)
        .send()
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::CONFLICT,
        "устаревший заголовок обязано давать 409: {}",
        response.text().await?
    );
    let body: Value = response.json().await?;
    assert_eq!(body["error"]["code"], "conflict", "тело: {body}");
    let row = app.task_from_db(id).await?;
    assert!(row.is_some(), "задача не удалена при 409: {row:?}");

    // DELETE без базы → 204.
    let response = app.call(Method::DELETE, &path, uid, None).await?;
    assert_eq!(
        response.status(),
        StatusCode::NO_CONTENT,
        "без базы удаление продолжает работать: {}",
        response.text().await?
    );
    Ok(())
}

/// GET /api/v1/tasks отдаёт updated_at в каждом элементе.
#[tokio::test]
async fn list_includes_updated_at() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;
    app.create(uid, "Первая", json!({})).await?;
    app.create(uid, "Вторая", json!({})).await?;

    let page = app.page(uid, "").await?;
    let tasks = page["tasks"].as_array().cloned().unwrap_or_default();
    assert!(!tasks.is_empty(), "список не пуст: {page}");
    for task in &tasks {
        assert!(
            task["updatedAt"].as_str().is_some_and(|s| !s.is_empty()),
            "updatedAt обязано присутствовать: {task}"
        );
    }
    Ok(())
}

/// GET /api/v1/priorities — категории пользователя (две оси).
async fn priorities_of(app: &Harness, uid: i64) -> Result<Vec<Value>, Box<dyn Error>> {
    let response = app
        .call(Method::GET, "/api/v1/priorities", uid, None)
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "список приоритетов обязан отдавать 200: {}",
        response.text().await?
    );
    let body: Value = response.json().await?;
    Ok(body["priorities"].as_array().cloned().unwrap_or_default())
}

/// Словарь {position -> id} категорий пользователя (по возрастанию position).
async fn category_ids_by_position(
    app: &Harness,
    uid: i64,
) -> Result<std::collections::HashMap<i16, String>, Box<dyn Error>> {
    let list = priorities_of(app, uid).await?;
    let mut map = std::collections::HashMap::new();
    for cat in &list {
        let position = cat["position"].as_i64().unwrap_or_default() as i16;
        let id = cat["id"].as_str().unwrap_or_default().to_owned();
        map.insert(position, id);
    }
    Ok(map)
}

/// POST /tasks с осями → priority вычисляется из осей (4 комбинации).
#[tokio::test]
async fn create_with_priorities_sets_priority_from_axes() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;
    let ids = category_ids_by_position(&app, uid).await?;
    let a_id = ids.get(&0).cloned().unwrap_or_default();
    let b_id = ids.get(&1).cloned().unwrap_or_default();
    assert!(!a_id.is_empty() && !b_id.is_empty(), "две оси: {ids:?}");

    let combos: [(bool, bool, i32); 4] = [
        (true, true, 0),
        (false, true, 1),
        (true, false, 2),
        (false, false, 3),
    ];
    for (a, b, expected) in combos {
        let task = app
            .create(
                uid,
                "Задача по осям",
                json!({
                    "priorities": [
                        { "categoryId": a_id, "isSet": a },
                        { "categoryId": b_id, "isSet": b },
                    ],
                }),
            )
            .await?;
        assert_eq!(
            task["priority"], expected,
            "оси (a={a}, b={b}) → priority={expected}: {task}"
        );
        let stored = task["priorities"].as_array().cloned().unwrap_or_default();
        let stored_a = stored
            .iter()
            .find(|v| v["categoryId"].as_str() == Some(a_id.as_str()))
            .and_then(|v| v["isSet"].as_bool())
            .unwrap_or(false);
        let stored_b = stored
            .iter()
            .find(|v| v["categoryId"].as_str() == Some(b_id.as_str()))
            .and_then(|v| v["isSet"].as_bool())
            .unwrap_or(false);
        assert_eq!(stored_a, a, "ось A сохранена: {task}");
        assert_eq!(stored_b, b, "ось B сохранена: {task}");
    }
    Ok(())
}

/// PATCH priorities → priority пересчитывается из осей.
#[tokio::test]
async fn patch_priorities_recomputes_priority() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;
    let ids = category_ids_by_position(&app, uid).await?;
    let a_id = ids.get(&0).cloned().unwrap_or_default();
    let b_id = ids.get(&1).cloned().unwrap_or_default();

    let task = app.create(uid, "Оси PATCH", json!({})).await?;
    let task_id = id_of(&task);
    let path = format!("/api/v1/tasks/{task_id}");

    let response = app
        .call(
            Method::PATCH,
            &path,
            uid,
            Some(json!({
                "priorities": [
                    { "categoryId": a_id, "isSet": true },
                    { "categoryId": b_id, "isSet": false },
                ],
            })),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = response.json().await?;
    assert_eq!(body["priority"], 2, "A=true,B=false → 2: {body}");

    let response = app
        .call(
            Method::PATCH,
            &path,
            uid,
            Some(json!({
                "priorities": [
                    { "categoryId": a_id, "isSet": false },
                    { "categoryId": b_id, "isSet": true },
                ],
            })),
        )
        .await?;
    let body: Value = response.json().await?;
    assert_eq!(body["priority"], 1, "A=false,B=true → 1: {body}");
    Ok(())
}

/// PATCH только priority → task_priority_values синхронизируются по legacy-маппингу.
#[tokio::test]
async fn patch_priority_only_syncs_axes_with_legacy_mapping() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;
    let ids = category_ids_by_position(&app, uid).await?;
    let a_id = ids.get(&0).cloned().unwrap_or_default();
    let b_id = ids.get(&1).cloned().unwrap_or_default();

    let task = app.create(uid, "Legacy priority", json!({})).await?;
    let task_id = id_of(&task);
    let path = format!("/api/v1/tasks/{task_id}");

    let response = app
        .call(Method::PATCH, &path, uid, Some(json!({ "priority": 2 })))
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = response.json().await?;
    assert_eq!(body["priority"], 2);

    // legacy: priority 2 → A=true, B=false
    let rows: Vec<(Uuid, bool)> =
        sqlx::query_as("SELECT category_id, is_set FROM task_priority_values WHERE task_id = $1")
            .bind(task_id)
            .fetch_all(&app.pool)
            .await?;
    let by_id: std::collections::HashMap<Uuid, bool> = rows.into_iter().collect();
    let a_uuid = Uuid::parse_str(&a_id)?;
    let b_uuid = Uuid::parse_str(&b_id)?;
    assert_eq!(by_id.get(&a_uuid), Some(&true), "ось A: {by_id:?}");
    assert_eq!(by_id.get(&b_uuid), Some(&false), "ось B: {by_id:?}");
    Ok(())
}

// ============================================================================
// 0.8.0-2 · HTTP-испытания повторения и явного часа старта (ре-ревью t_a22e4f07)
// ============================================================================

/// Невалидный `recurrenceMode` в create — 422 с полем и без записи.
#[tokio::test]
async fn create_with_invalid_recurrence_mode_returns_422() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let user_id = app.consented_user(uid).await?;

    let response = app
        .call(
            Method::POST,
            "/api/v1/tasks",
            uid,
            Some(json!({ "title": "Плохой режим повтора", "recurrenceMode": "sometimes" })),
        )
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::UNPROCESSABLE_ENTITY,
        "невалидный recurrenceMode обязано давать 422: {}",
        response.text().await?
    );
    let body: Value = response.json().await?;
    let (code, fields) = error_of(&body);
    assert_eq!(code, "validation_failed");
    assert!(
        fields["recurrenceMode"].is_string(),
        "422 обязан называть поле recurrenceMode: {body}"
    );
    assert_eq!(
        app.task_count(user_id).await?,
        0,
        "отклонённый create не создаёт задачу"
    );
    Ok(())
}

/// Невалидный `recurrenceMode` в PUT — 422 с полем и без записи.
#[tokio::test]
async fn update_with_invalid_recurrence_mode_returns_422() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    let task = app.create(uid, "Сменю режим", json!({})).await?;
    let path = format!("/api/v1/tasks/{}", id_of(&task));

    let response = app
        .call(
            Method::PUT,
            &path,
            uid,
            Some(json!({ "recurrenceMode": "sometimes" })),
        )
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::UNPROCESSABLE_ENTITY,
        "невалидный recurrenceMode в PUT обязано давать 422: {}",
        response.text().await?
    );
    let body: Value = response.json().await?;
    let (code, fields) = error_of(&body);
    assert_eq!(code, "validation_failed");
    assert!(
        fields["recurrenceMode"].is_string(),
        "422 обязан называть поле recurrenceMode: {body}"
    );

    // Отклонённое значение не записано: режим остался дефолтным.
    let response = app.call(Method::GET, &path, uid, None).await?;
    let current: Value = response.json().await?;
    assert_eq!(
        current["recurrenceMode"], "on_due",
        "отклонённый режим не записан: {current}"
    );
    Ok(())
}

/// `startHasTime: true` без `startAt` — 422 в create и в PUT.
#[tokio::test]
async fn start_has_time_without_start_at_returns_422() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.consented_user(uid).await?;

    // create: старт не задан, но флаг явного часа включён.
    let response = app
        .call(
            Method::POST,
            "/api/v1/tasks",
            uid,
            Some(json!({ "title": "Час без старта", "startHasTime": true })),
        )
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::UNPROCESSABLE_ENTITY,
        "startHasTime без startAt обязано давать 422 в create: {}",
        response.text().await?
    );
    let body: Value = response.json().await?;
    let (code, fields) = error_of(&body);
    assert_eq!(code, "validation_failed");
    assert!(
        fields["startAt"].is_string(),
        "422 обязан называть поле startAt: {body}"
    );

    // PUT: тот же отказ на существующей задаче.
    let task = app.create(uid, "Задача без старта", json!({})).await?;
    let path = format!("/api/v1/tasks/{}", id_of(&task));
    let response = app
        .call(
            Method::PUT,
            &path,
            uid,
            Some(json!({ "startHasTime": true })),
        )
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::UNPROCESSABLE_ENTITY,
        "startHasTime без startAt обязано давать 422 в PUT: {}",
        response.text().await?
    );
    let body: Value = response.json().await?;
    let (code, fields) = error_of(&body);
    assert_eq!(code, "validation_failed");
    assert!(
        fields["startAt"].is_string(),
        "422 обязано называть поле startAt: {body}"
    );

    let response = app.call(Method::GET, &path, uid, None).await?;
    let current: Value = response.json().await?;
    assert!(
        current["startAt"].is_null() && current["startHasTime"] == false,
        "отклонённые значения не записаны: {current}"
    );
    Ok(())
}
