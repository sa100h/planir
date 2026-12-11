//! P6-T1 · испытания напоминаний: постановка, перенос, отмена.
//!
//! Проверяют не планировщик сам по себе, а связку «маршрут задачи → строка
//! очереди `jobs`»: поднимается настоящий роутер (`plannir::http::router`) на
//! эфемерном порту, задачи создаются и меняются HTTP-клиентом, а результат
//! читается из таблицы `jobs` живого PostgreSQL. Так проверяется и логика
//! планирования, и то, что она действительно подключена к созданию/правке/
//! смене статуса/удалению задачи.
//!
//! PostgreSQL нужен живой. Если стенда нет — каждое испытание печатает причину
//! и пропускается: `cargo test` без стенда не должен падать (AGENTS.md;
//! `#[ignore]` в репозитории запрещён).
//!
//! ```text
//! $ DATABASE_URL='postgres:///planner?host=/var/run/postgresql&user=$USER' \
//!   REDIS_URL='redis://127.0.0.1:6379' cargo test --test reminders
//! ```
//!
//! Числа, которые испытания фиксируют (их же видно в отчёте карты):
//! срок через 5 часов и смещение профиля 60 минут → напоминание через 4 часа;
//! повторное сохранение без смены срока → та же строка; перенос срока → одна
//! строка вместо двух; `done`/`canceled`/удаление → ноль строк.

use std::error::Error;
use std::net::SocketAddr;
use std::time::Duration;

use axum::http::StatusCode;
use chrono::{DateTime, Duration as ChronoDuration, SecondsFormat, Utc};
use clap::Parser as _;
use plannir::auth::INIT_DATA_HEADER;
use plannir::auth::initdata::sign_fields;
use plannir::config::Config;
use plannir::reminders::REMINDER_JOB_KIND;
use plannir::state::AppState;
use reqwest::Method;
use serde_json::{Value, json};
use sqlx::postgres::{PgPool, PgPoolOptions};
use tokio::net::TcpListener;
use uuid::Uuid;

/// Токен бота — фикстура-заглушка (в репозитории секретов нет, §12 ТЗ).
const TOKEN: &str = "123456:TEST-FIXTURE-TOKEN";

/// Смещение напоминания в профиле испытания, минуты.
const OFFSET_MIN: i32 = 60;

/// Redis напоминаниям не нужен: клиент создаётся, соединение не берётся.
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

/// Метка времени через `minutes` минут от «сейчас» в ISO-8601 (вход API §6.1).
fn in_minutes(minutes: i64) -> String {
    (Utc::now() + ChronoDuration::minutes(minutes)).to_rfc3339_opts(SecondsFormat::Micros, true)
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

/// Ожидающие напоминания задачи: `(id строки, момент отправки, ключ идемпотентности)`.
///
/// `id` очереди — `BIGSERIAL` (см. DDL `jobs`), поэтому `i64`, а не UUID.
async fn pending_reminders(
    pool: &PgPool,
    task_id: Uuid,
) -> Result<Vec<(i64, DateTime<Utc>, String)>, Box<dyn Error>> {
    let rows = sqlx::query_as::<_, (i64, DateTime<Utc>, String)>(
        "SELECT id, scheduled_at, payload->>'job_id' FROM jobs \
         WHERE kind = $1 AND status = 'pending' AND payload->>'task_id' = $2 \
         ORDER BY scheduled_at",
    )
    .bind(REMINDER_JOB_KIND)
    .bind(task_id.to_string())
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// Все строки напоминаний задачи, включая снятые и выполненные.
async fn all_reminder_rows(pool: &PgPool, task_id: Uuid) -> Result<i64, Box<dyn Error>> {
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM jobs WHERE kind = $1 AND payload->>'task_id' = $2",
    )
    .bind(REMINDER_JOB_KIND)
    .bind(task_id.to_string())
    .fetch_one(pool)
    .await?;
    Ok(count)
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

    /// Строка `users` с выданным согласием: без него задачи закрыты (403).
    async fn user_with_consent(&self, uid: i64) -> Result<Uuid, Box<dyn Error>> {
        let id: Uuid = sqlx::query_scalar(
            "INSERT INTO users (tg_user_id, consent_at) VALUES ($1, now()) \
             ON CONFLICT (tg_user_id) DO UPDATE SET consent_at = COALESCE(users.consent_at, now()) \
             RETURNING id",
        )
        .bind(uid)
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }

    /// Настроить профиль: смещение напоминания и включённость уведомлений.
    async fn set_settings(
        &self,
        uid: i64,
        offset_min: i32,
        notify_enabled: bool,
    ) -> Result<(), Box<dyn Error>> {
        let response = self
            .call(
                Method::PUT,
                "/api/v1/me",
                uid,
                Some(json!({"reminderOffsetMin": offset_min, "notifyEnabled": notify_enabled})),
            )
            .await?;
        assert_eq!(
            response.status(),
            StatusCode::OK,
            "настройки профиля не сохранены"
        );
        Ok(())
    }

    /// Подготовка: пользователь с согласием и настроенным профилем.
    async fn ready_user(&self, uid: i64) -> Result<Uuid, Box<dyn Error>> {
        let user_id = self.user_with_consent(uid).await?;
        self.set_settings(uid, OFFSET_MIN, true).await?;
        Ok(user_id)
    }

    /// Создать задачу «название + срок через `due_in` минут»; ответ 201.
    async fn create_task(
        &self,
        uid: i64,
        title: &str,
        due_in: Option<i64>,
    ) -> Result<Value, Box<dyn Error>> {
        let mut body = json!({"title": title});
        if let Some(minutes) = due_in {
            body["dueAt"] = json!(in_minutes(minutes));
        }
        let response = self
            .call(Method::POST, "/api/v1/tasks", uid, Some(body))
            .await?;
        assert_eq!(response.status(), StatusCode::CREATED, "задача не создана");
        Ok(response.json().await?)
    }

    /// Сменить статус задачи; ответ 200.
    async fn set_status(
        &self,
        uid: i64,
        task_id: Uuid,
        status: &str,
    ) -> Result<Value, Box<dyn Error>> {
        let response = self
            .call(
                Method::PATCH,
                &format!("/api/v1/tasks/{task_id}/status"),
                uid,
                Some(json!({"status": status})),
            )
            .await?;
        assert_eq!(response.status(), StatusCode::OK, "статус не изменён");
        Ok(response.json().await?)
    }
}

/// Срок через 5 часов при смещении 60 минут → напоминание через 4 часа, ровно
/// одно, и момент в строке очереди совпадает с `remindAt` задачи.
#[tokio::test]
async fn срок_ставит_напоминание_за_смещение_профиля() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.ready_user(uid).await?;

    let task = app.create_task(uid, "позвонить в банк", Some(300)).await?;
    let task_id = id_of(&task);
    let due_at = ts_of(&task, "dueAt");
    let remind_at = ts_of(&task, "remindAt");
    assert_eq!(
        remind_at,
        micro(due_at - ChronoDuration::minutes(i64::from(OFFSET_MIN))),
        "remindAt должен быть «срок минус смещение профиля»"
    );

    let jobs = pending_reminders(&app.pool, task_id).await?;
    assert_eq!(
        jobs.len(),
        1,
        "на задачу со сроком ждём ровно одно напоминание"
    );
    let (_, scheduled_at, key) = &jobs[0];
    assert_eq!(
        *scheduled_at, remind_at,
        "напоминание должно стоять на момент remindAt"
    );
    assert_eq!(
        key,
        &format!(
            "{task_id}:{}",
            remind_at.to_rfc3339_opts(SecondsFormat::Micros, true)
        ),
        "ключ идемпотентности — задача и момент"
    );
    Ok(())
}

/// Повторное сохранение задачи без смены срока не плодит строки: та же строка
/// очереди, тот же id (P6-T1, правило «один момент — одна строка»).
#[tokio::test]
async fn повторное_сохранение_не_плодит_напоминания() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.ready_user(uid).await?;

    let task = app.create_task(uid, "черновик письма", Some(240)).await?;
    let task_id = id_of(&task);
    let due_at = task["dueAt"].clone();
    let first = pending_reminders(&app.pool, task_id).await?;
    assert_eq!(first.len(), 1);

    // Правка без срока: меняем только заголовок.
    let response = app
        .call(
            Method::PUT,
            &format!("/api/v1/tasks/{task_id}"),
            uid,
            Some(json!({"title": "черновик письма (важно)"})),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let updated: Value = response.json().await?;
    assert_eq!(updated["dueAt"], due_at, "срок не должен меняться");

    let second = pending_reminders(&app.pool, task_id).await?;
    assert_eq!(
        second.len(),
        1,
        "повторное сохранение не создаёт вторую строку"
    );
    assert_eq!(second[0].0, first[0].0, "строка очереди та же самая");
    assert_eq!(
        all_reminder_rows(&app.pool, task_id).await?,
        1,
        "в очереди ровно одна строка напоминания"
    );
    Ok(())
}

/// Перенос срока: старое напоминание снимается, новое ставится — одна строка,
/// а не две (иначе пользователь получил бы напоминание по старому сроку).
#[tokio::test]
async fn перенос_срока_снимает_старое_напоминание() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.ready_user(uid).await?;

    let task = app.create_task(uid, "сдать отчёт", Some(300)).await?;
    let task_id = id_of(&task);
    let old_key = pending_reminders(&app.pool, task_id).await?[0].2.clone();

    let moved = in_minutes(600);
    let response = app
        .call(
            Method::PUT,
            &format!("/api/v1/tasks/{task_id}"),
            uid,
            Some(json!({"dueAt": moved})),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let updated: Value = response.json().await?;
    let new_remind = ts_of(&updated, "remindAt");
    assert_eq!(
        new_remind,
        micro(ts_of(&updated, "dueAt") - ChronoDuration::minutes(i64::from(OFFSET_MIN)))
    );

    let jobs = pending_reminders(&app.pool, task_id).await?;
    assert_eq!(jobs.len(), 1, "после переноса срока напоминание одно");
    assert_eq!(jobs[0].1, new_remind, "стоит на новый момент");
    assert_ne!(jobs[0].2, old_key, "ключ сменился вместе со сроком");
    assert_eq!(
        all_reminder_rows(&app.pool, task_id).await?,
        1,
        "старая строка снята, а не осталась рядом"
    );
    Ok(())
}

/// `done` и `canceled` снимают напоминание, возврат в работу (`done → todo`)
/// ставит его снова — по тому же ключу, потому что срок не менялся.
#[tokio::test]
async fn завершение_снимает_напоминание_а_возврат_ставит() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.ready_user(uid).await?;

    let task = app.create_task(uid, "оплатить хостинг", Some(180)).await?;
    let task_id = id_of(&task);
    let key = pending_reminders(&app.pool, task_id).await?[0].2.clone();

    app.set_status(uid, task_id, "done").await?;
    assert!(
        pending_reminders(&app.pool, task_id).await?.is_empty(),
        "завершённая задача не должна напоминать"
    );

    app.set_status(uid, task_id, "todo").await?;
    let back = pending_reminders(&app.pool, task_id).await?;
    assert_eq!(back.len(), 1, "переоткрытая задача снова напоминает");
    assert_eq!(back[0].2, key, "момент не менялся — ключ тот же");

    app.set_status(uid, task_id, "canceled").await?;
    assert!(
        pending_reminders(&app.pool, task_id).await?.is_empty(),
        "отменённая задача не напоминает"
    );
    Ok(())
}

/// Удаление задачи снимает напоминание — иначе планировщик разбудил бы
/// пользователя из-за задачи, которой уже нет.
#[tokio::test]
async fn удаление_задачи_снимает_напоминание() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.ready_user(uid).await?;

    let task = app.create_task(uid, "купить лампочку", Some(120)).await?;
    let task_id = id_of(&task);
    assert_eq!(pending_reminders(&app.pool, task_id).await?.len(), 1);

    let response = app
        .call(
            Method::DELETE,
            &format!("/api/v1/tasks/{task_id}"),
            uid,
            None,
        )
        .await?;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert!(
        pending_reminders(&app.pool, task_id).await?.is_empty(),
        "напоминание удалённой задачи должно быть снято"
    );
    Ok(())
}

/// Задача без срока и без явного напоминания не порождает строк очереди.
#[tokio::test]
async fn задача_без_срока_напоминания_не_ставит() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.ready_user(uid).await?;

    let task = app.create_task(uid, "почитать про SQLx", None).await?;
    let task_id = id_of(&task);
    assert!(task["dueAt"].is_null() && task["remindAt"].is_null());
    assert_eq!(
        all_reminder_rows(&app.pool, task_id).await?,
        0,
        "нечего напоминать — строк нет"
    );
    Ok(())
}

/// Просроченный момент напоминания отправляется сразу, а не «в прошлом»:
/// срок через 20 минут при смещении 60 — это уже наступившее напоминание.
#[tokio::test]
async fn просроченный_момент_ставится_на_сейчас() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.ready_user(uid).await?;

    let before = Utc::now();
    let task = app.create_task(uid, "выпить таблетку", Some(20)).await?;
    let task_id = id_of(&task);
    let remind_at = ts_of(&task, "remindAt");
    assert!(remind_at < before, "момент напоминания уже прошёл");

    let jobs = pending_reminders(&app.pool, task_id).await?;
    assert_eq!(jobs.len(), 1);
    let scheduled_at = jobs[0].1;
    assert!(
        scheduled_at >= before && scheduled_at <= Utc::now() + ChronoDuration::seconds(5),
        "просроченное напоминание ставится на «сейчас», получено {scheduled_at}"
    );
    Ok(())
}

/// Выключенные уведомления снимают напоминание, включение возвращает.
#[tokio::test]
async fn выключенные_уведомления_снимают_напоминание() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    app.ready_user(uid).await?;

    let task = app.create_task(uid, "написать маме", Some(300)).await?;
    let task_id = id_of(&task);
    assert_eq!(pending_reminders(&app.pool, task_id).await?.len(), 1);

    app.set_settings(uid, OFFSET_MIN, false).await?;
    // Выключение уведомлений само по себе не трогает очередь: пересчёт идёт при
    // следующем изменении задачи — это и проверяем.
    let response = app
        .call(
            Method::PUT,
            &format!("/api/v1/tasks/{task_id}"),
            uid,
            Some(json!({"title": "написать маме и папе"})),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        pending_reminders(&app.pool, task_id).await?.is_empty(),
        "профиль просит не писать — напоминания быть не должно"
    );

    app.set_settings(uid, OFFSET_MIN, true).await?;
    let response = app
        .call(
            Method::PUT,
            &format!("/api/v1/tasks/{task_id}"),
            uid,
            Some(json!({"title": "написать маме"})),
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        pending_reminders(&app.pool, task_id).await?.len(),
        1,
        "уведомления включены — напоминание вернулось"
    );
    Ok(())
}
