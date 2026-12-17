//! P8-T1 · испытания приватности: удаление данных и ретеншн (152-ФЗ).
//!
//! Проверяется то, что нельзя проверить чтением кода: полное удаление строк
//! пользователя во **всех** таблицах вместе с объектами приватного хранилища,
//! изоляция соседнего пользователя (удаляется ровно один), сроки хранения
//! (просроченное уходит, свежее и незавершённое остаются) и публичная страница
//! политики, на которую ссылается отказ 403.
//!
//! PostgreSQL нужен живой: без него испытания печатают `[пропуск]` и не падают
//! (`#[ignore]` в репозитории запрещён). Строка подключения — из `DATABASE_URL`
//! (фоллбек — локальный `planner`, как в `tests/users_api.rs`).
//!
//! Каждое испытание берёт свой `tg_user_id` (отрицательные числа — пространство,
//! свободное от настоящих Telegram id) и убирает за собой строки: таблица `jobs`
//! общая на весь прогон `cargo test --workspace`, поэтому утверждения о числах
//! чужих строк здесь не встречаются — только про свои.

use std::error::Error;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use clap::Parser as _;
use plannir::auth::INIT_DATA_HEADER;
use plannir::auth::initdata::sign_fields;
use plannir::config::Config;
use plannir::jobs::worker::JobHandler as _;
use plannir::privacy::{
    DELETION_JOB_KIND, DeletionHandler, RETENTION_JOB_KIND, RetentionTtl, delete_user_data,
    run_retention, schedule_retention,
};
use plannir::state::AppState;
use plannir::storage::{InMemoryStore, ObjectStore};
use plannir::users::repo;
use serde_json::{Value, json};
use sqlx::postgres::{PgPool, PgPoolOptions};
use tokio::net::TcpListener;
use uuid::Uuid;

/// Токен бота — фикстура-заглушка (в репозитории секретов нет, §12 ТЗ).
const TOKEN: &str = "123456:TEST-FIXTURE-TOKEN";

/// Redis этим маршрутам не нужен: клиент создаётся, соединение не берётся.
const UNREACHABLE_REDIS: &str = "redis://127.0.0.1:1";

/// Строка подключения из `DATABASE_URL` (фоллбек — локальный `planner`).
fn database_url() -> String {
    if let Ok(url) = std::env::var("DATABASE_URL") {
        return url;
    }
    let user = std::env::var("PG_USER")
        .unwrap_or_else(|_| std::env::var("USER").unwrap_or_else(|_| "postgres".to_string()));
    let password = std::env::var("PG_PASSWORD").unwrap_or_default();
    format!("postgres://{user}:{password}@127.0.0.1:5432/planner")
}

/// Percent-кодирование значения так, как это делает Telegram (P1-T1).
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

/// Уникальный `tg_user_id` (отрицательный — настоящие id положительны).
fn unique_uid() -> i64 {
    let random = Uuid::new_v4().as_u128() % 1_000_000_000;
    -((random as i64) + 1)
}

/// Живой пул с накатанными миграциями; `None` — стенда нет, испытание пропускается.
async fn live_pool() -> Result<Option<PgPool>, Box<dyn Error>> {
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
    Ok(Some(pool))
}

/// Стенд с живым HTTP-сервером (страница политики и `DELETE /api/v1/me`).
struct Harness {
    addr: SocketAddr,
    pool: PgPool,
    client: reqwest::Client,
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

    /// Запрос `DELETE /api/v1/me`; `init_data = None` — без подписи.
    async fn delete_me(
        &self,
        init_data: Option<&str>,
    ) -> Result<reqwest::Response, Box<dyn Error>> {
        let mut request = self.client.delete(self.url("/api/v1/me"));
        if let Some(init_data) = init_data {
            request = request.header(INIT_DATA_HEADER, init_data);
        }
        Ok(request.send().await?)
    }
}

/// Поднять приложение на живом PostgreSQL; `None` — стенда нет.
async fn live_app() -> Result<Option<Harness>, Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(None);
    };
    let url = database_url();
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

/// Посев строк во всех таблицах, которые обязано вычистить удаление.
struct Fixtures<'a> {
    pool: &'a PgPool,
    store: Arc<InMemoryStore>,
}

impl<'a> Fixtures<'a> {
    fn new(pool: &'a PgPool) -> Self {
        Self {
            pool,
            store: Arc::new(InMemoryStore::new()),
        }
    }

    /// Хранилище как трейт-объект — то, что принимает код удаления.
    fn store(&self) -> Arc<dyn ObjectStore> {
        self.store.clone()
    }

    /// Пользователь с согласием: удаляемым данным нужен владелец.
    async fn seed_user(&self, uid: i64) -> Result<Uuid, Box<dyn Error>> {
        repo::ensure_user(self.pool, uid).await?;
        let profile = repo::grant_consent(self.pool, uid).await?;
        Ok(profile.id)
    }

    async fn seed_task(&self, user_id: Uuid, title: &str) -> Result<Uuid, Box<dyn Error>> {
        Ok(
            sqlx::query_scalar("INSERT INTO tasks (user_id, title) VALUES ($1, $2) RETURNING id")
                .bind(user_id)
                .bind(title)
                .fetch_one(self.pool)
                .await?,
        )
    }

    async fn seed_calendar(&self, user_id: Uuid) -> Result<Uuid, Box<dyn Error>> {
        Ok(sqlx::query_scalar(
            "INSERT INTO calendar_connections (user_id, provider, config, folder) \
             VALUES ($1, 'caldav', '{}'::jsonb, 'test') RETURNING id",
        )
        .bind(user_id)
        .fetch_one(self.pool)
        .await?)
    }

    async fn seed_event(
        &self,
        connection_id: Uuid,
        task_id: Option<Uuid>,
    ) -> Result<(), Box<dyn Error>> {
        sqlx::query(
            "INSERT INTO calendar_events (connection_id, remote_uid, task_id) VALUES ($1, $2, $3)",
        )
        .bind(connection_id)
        .bind(Uuid::new_v4().to_string())
        .bind(task_id)
        .execute(self.pool)
        .await?;
        Ok(())
    }

    async fn seed_pending(&self, user_id: Uuid, tg_user_id: i64) -> Result<(), Box<dyn Error>> {
        sqlx::query(
            "INSERT INTO pending_confirms (user_id, tg_user_id, chat_type, payload, expires_at) \
             VALUES ($1, $2, 'miniapp', '{\"title\":\"черновик\"}'::jsonb, \
                     now() + interval '30 minutes')",
        )
        .bind(user_id)
        .bind(tg_user_id)
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Аудио: объект в хранилище + строка `voice_uploads` (ключ хранится в строке).
    ///
    /// `age` — интервал PostgreSQL (`"8 days"`), сдвигающий `created_at` в прошлое.
    async fn seed_audio(
        &self,
        user_id: Uuid,
        tg_user_id: i64,
        age: Option<&str>,
    ) -> Result<String, Box<dyn Error>> {
        let key = format!("audio/{user_id}/{}.ogg", Uuid::new_v4());
        self.store
            .put(key.clone(), b"audio-bytes".to_vec(), "audio/ogg".to_owned())
            .await
            .map_err(|err| format!("объект не записан: {err}"))?;

        let file_unique_id = Uuid::new_v4().to_string();
        match age {
            Some(interval) => {
                sqlx::query(
                    "INSERT INTO voice_uploads \
                     (user_id, tg_user_id, object_key, mime_type, size_bytes, duration_secs, \
                      file_unique_id, created_at) \
                     VALUES ($1, $2, $3, 'audio/ogg', 11, 1, $4, now() - $5::interval)",
                )
                .bind(user_id)
                .bind(tg_user_id)
                .bind(&key)
                .bind(&file_unique_id)
                .bind(interval)
                .execute(self.pool)
                .await?;
            }
            None => {
                sqlx::query(
                    "INSERT INTO voice_uploads \
                     (user_id, tg_user_id, object_key, mime_type, size_bytes, duration_secs, \
                      file_unique_id) \
                     VALUES ($1, $2, $3, 'audio/ogg', 11, 1, $4)",
                )
                .bind(user_id)
                .bind(tg_user_id)
                .bind(&key)
                .bind(&file_unique_id)
                .execute(self.pool)
                .await?;
            }
        }

        Ok(key)
    }

    /// Строка технического журнала; `age` сдвигает `created_at` в прошлое.
    async fn seed_audit(&self, tg_user_id: i64, age: Option<&str>) -> Result<i64, Box<dyn Error>> {
        let id = match age {
            Some(interval) => {
                sqlx::query_scalar(
                    "INSERT INTO audit_log (user_id, action, entity, created_at) \
                     VALUES ($1, 'test', 'users', now() - $2::interval) RETURNING id",
                )
                .bind(tg_user_id)
                .bind(interval)
                .fetch_one(self.pool)
                .await?
            }
            None => {
                sqlx::query_scalar(
                    "INSERT INTO audit_log (user_id, action, entity) \
                     VALUES ($1, 'test', 'users') RETURNING id",
                )
                .bind(tg_user_id)
                .fetch_one(self.pool)
                .await?
            }
        };
        Ok(id)
    }

    /// Строка очереди с данными пользователя (в бою там лежит расшифровка голоса).
    async fn seed_queue(
        &self,
        user_id: Uuid,
        status: &str,
        age: Option<&str>,
    ) -> Result<i64, Box<dyn Error>> {
        let payload = json!({
            "job_id": Uuid::new_v4().to_string(),
            "user_id": user_id.to_string(),
            "transcript": "позвонить маме",
        })
        .to_string();

        let id = match age {
            Some(interval) => {
                sqlx::query_scalar(
                    "INSERT INTO jobs (kind, payload, scheduled_at, status, created_at) \
                     VALUES ('voice.process', $1::jsonb, now(), $2, now() - $3::interval) \
                     RETURNING id",
                )
                .bind(&payload)
                .bind(status)
                .bind(interval)
                .fetch_one(self.pool)
                .await?
            }
            None => {
                sqlx::query_scalar(
                    "INSERT INTO jobs (kind, payload, scheduled_at, status) \
                     VALUES ('voice.process', $1::jsonb, now(), $2) RETURNING id",
                )
                .bind(&payload)
                .bind(status)
                .fetch_one(self.pool)
                .await?
            }
        };
        Ok(id)
    }

    /// `SELECT count(*)` с одним текстовым bind-параметром.
    async fn count(&self, sql: &'static str, bind: &str) -> Result<i64, Box<dyn Error>> {
        Ok(sqlx::query_scalar(sql)
            .bind(bind)
            .fetch_one(self.pool)
            .await?)
    }

    /// `SELECT count(*)` с одним UUID-параметром.
    async fn count_uuid(&self, sql: &'static str, bind: Uuid) -> Result<i64, Box<dyn Error>> {
        Ok(sqlx::query_scalar(sql)
            .bind(bind)
            .fetch_one(self.pool)
            .await?)
    }

    /// Есть ли строка (параметр — целое: `id` таблиц `jobs`/`audit_log`).
    ///
    /// Литерал `SELECT true` — тип `bool`, а не `int4` (как у `SELECT 1`):
    /// драйвер отказывается декодировать `int4` в `i64`, и это ловится только
    /// на живом PostgreSQL.
    async fn exists_i64(&self, sql: &'static str, bind: i64) -> Result<bool, Box<dyn Error>> {
        Ok(sqlx::query_scalar::<_, bool>(sql)
            .bind(bind)
            .fetch_optional(self.pool)
            .await?
            .unwrap_or(false))
    }

    /// Убрать за собой: строки пользователя, его записи очереди и журнала.
    async fn cleanup(&self, user_id: Uuid, uid: i64) -> Result<(), Box<dyn Error>> {
        sqlx::query("DELETE FROM jobs WHERE payload->>'user_id' = $1")
            .bind(user_id.to_string())
            .execute(self.pool)
            .await?;
        sqlx::query("DELETE FROM audit_log WHERE user_id = $1")
            .bind(uid)
            .execute(self.pool)
            .await?;
        sqlx::query("DELETE FROM users WHERE tg_user_id = $1")
            .bind(uid)
            .execute(self.pool)
            .await?;
        Ok(())
    }
}

#[tokio::test]
async fn deletion_removes_every_row_and_object() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let fixtures = Fixtures::new(&pool);
    let uid = unique_uid();
    let neighbour = unique_uid();

    let user_id = fixtures.seed_user(uid).await?;
    let neighbour_id = fixtures.seed_user(neighbour).await?;

    let task_id = fixtures.seed_task(user_id, "удалить меня").await?;
    let connection = fixtures.seed_calendar(user_id).await?;
    fixtures.seed_event(connection, Some(task_id)).await?;
    fixtures.seed_pending(user_id, uid).await?;
    let key = fixtures.seed_audio(user_id, uid, None).await?;
    let audit_id = fixtures.seed_audit(uid, None).await?;
    let queue_row = fixtures.seed_queue(user_id, "pending", None).await?;

    // Сосед: его данные обязаны остаться нетронутыми.
    let neighbour_task = fixtures.seed_task(neighbour_id, "чужая задача").await?;
    let neighbour_key = fixtures.seed_audio(neighbour_id, neighbour, None).await?;

    // Посев на месте — иначе проверки «удалено» ничего не доказывали бы.
    assert_eq!(
        fixtures
            .count_uuid("SELECT count(*) FROM tasks WHERE id = $1", task_id)
            .await?,
        1
    );
    assert!(
        fixtures
            .exists_i64("SELECT true FROM audit_log WHERE id = $1", audit_id)
            .await?
    );
    assert!(
        fixtures
            .exists_i64("SELECT true FROM jobs WHERE id = $1", queue_row)
            .await?
    );
    assert!(fixtures.store.contains(&key));

    let report = delete_user_data(&pool, Some(&fixtures.store()), uid).await?;

    assert_eq!(report.users_deleted, 1, "удалена ровно одна строка `users`");
    assert_eq!(report.audio_uploads_deleted, 1);
    assert_eq!(report.audio_objects_deleted, 1);
    assert_eq!(report.audit_rows_deleted, 1);
    assert!(
        report.queue_rows_deleted >= 1,
        "запись очереди с расшифровкой удалена"
    );

    // Строк пользователя не осталось ни в одной таблице (FK-каскады проверены).
    assert_eq!(
        fixtures
            .count(
                "SELECT count(*) FROM users WHERE tg_user_id::text = $1",
                &uid.to_string()
            )
            .await?,
        0,
        "строка `users` удалена"
    );
    assert_eq!(
        fixtures
            .count_uuid("SELECT count(*) FROM tasks WHERE user_id = $1", user_id)
            .await?,
        0,
        "задачи удалены каскадом"
    );
    assert_eq!(
        fixtures
            .count_uuid(
                "SELECT count(*) FROM calendar_connections WHERE user_id = $1",
                user_id
            )
            .await?,
        0,
        "подключения календаря удалены каскадом"
    );
    assert_eq!(
        fixtures
            .count_uuid(
                "SELECT count(*) FROM calendar_events WHERE connection_id = $1",
                connection
            )
            .await?,
        0,
        "события календаря удалены каскадом"
    );
    assert_eq!(
        fixtures
            .count_uuid(
                "SELECT count(*) FROM pending_confirms WHERE user_id = $1",
                user_id
            )
            .await?,
        0,
        "черновики подтверждений удалены каскадом"
    );
    assert_eq!(
        fixtures
            .count_uuid(
                "SELECT count(*) FROM voice_uploads WHERE user_id = $1",
                user_id
            )
            .await?,
        0,
        "строки загруженного аудио удалены"
    );
    assert_eq!(
        fixtures
            .count(
                "SELECT count(*) FROM audit_log WHERE user_id::text = $1",
                &uid.to_string()
            )
            .await?,
        0,
        "технический журнал по пользователю удалён"
    );
    assert_eq!(
        fixtures
            .count(
                "SELECT count(*) FROM jobs WHERE payload->>'user_id' = $1",
                &user_id.to_string()
            )
            .await?,
        0,
        "записи очереди с данными пользователя удалены"
    );
    assert!(
        !fixtures.store.contains(&key),
        "объект аудио удалён из хранилища"
    );

    // Сосед не пострадал.
    assert_eq!(
        fixtures
            .count(
                "SELECT count(*) FROM users WHERE tg_user_id::text = $1",
                &neighbour.to_string()
            )
            .await?,
        1,
        "строка соседа на месте"
    );
    assert_eq!(
        fixtures
            .count_uuid("SELECT count(*) FROM tasks WHERE id = $1", neighbour_task)
            .await?,
        1,
        "задача соседа на месте"
    );
    assert!(
        fixtures.store.contains(&neighbour_key),
        "объект соседа в хранилище на месте"
    );

    fixtures.cleanup(user_id, uid).await?;
    fixtures.cleanup(neighbour_id, neighbour).await?;
    Ok(())
}

#[tokio::test]
async fn deletion_without_storage_is_transient_and_keeps_rows() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let fixtures = Fixtures::new(&pool);
    let uid = unique_uid();
    let user_id = fixtures.seed_user(uid).await?;
    fixtures.seed_audio(user_id, uid, None).await?;

    // Хранилище не сконфигурировано: удалять объект нечем. Это не повод оставить
    // пользователя «частично удалённым» — строки остаются, задача уходит в повтор.
    let err = delete_user_data(&pool, None, uid)
        .await
        .expect_err("без хранилища удаление аудио невозможно");
    assert!(
        !err.is_permanent(),
        "отказ временный: повторяется после появления хранилища, а не хоронит задачу"
    );

    assert_eq!(
        fixtures
            .count(
                "SELECT count(*) FROM users WHERE tg_user_id::text = $1",
                &uid.to_string()
            )
            .await?,
        1,
        "строка пользователя не тронута"
    );
    assert_eq!(
        fixtures
            .count_uuid(
                "SELECT count(*) FROM voice_uploads WHERE user_id = $1",
                user_id
            )
            .await?,
        1,
        "строка с ключом объекта сохранена: иначе объект осиротел бы"
    );

    fixtures.cleanup(user_id, uid).await?;
    Ok(())
}

#[tokio::test]
async fn retention_deletes_expired_and_keeps_fresh() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let fixtures = Fixtures::new(&pool);
    let uid = unique_uid();
    let user_id = fixtures.seed_user(uid).await?;

    let old_key = fixtures.seed_audio(user_id, uid, Some("8 days")).await?;
    let fresh_key = fixtures.seed_audio(user_id, uid, None).await?;
    let old_done = fixtures.seed_queue(user_id, "done", Some("8 days")).await?;
    let old_pending = fixtures
        .seed_queue(user_id, "pending", Some("8 days"))
        .await?;
    let fresh_done = fixtures.seed_queue(user_id, "done", None).await?;
    let old_audit = fixtures.seed_audit(uid, Some("100 days")).await?;
    let fresh_audit = fixtures.seed_audit(uid, None).await?;

    let report = run_retention(&pool, Some(&fixtures.store()), RetentionTtl::default()).await?;

    let next_run = report
        .next_run_job_id
        .clone()
        .expect("следующий проход поставлен");
    assert!(
        next_run.starts_with("retention:"),
        "ключ следующего прохода назван по дате: {next_run}"
    );

    // Просроченное ушло: строка аудио, объект хранилища, завершённая задача, аудит.
    assert_eq!(
        fixtures
            .count(
                "SELECT count(*) FROM voice_uploads WHERE object_key = $1",
                &old_key
            )
            .await?,
        0,
        "строка просроченного аудио удалена"
    );
    assert!(
        !fixtures.store.contains(&old_key),
        "просроченный объект аудио удалён из хранилища"
    );
    assert!(
        !fixtures
            .exists_i64("SELECT true FROM jobs WHERE id = $1", old_done)
            .await?,
        "завершённая запись очереди старше 7 суток удалена"
    );
    assert!(
        !fixtures
            .exists_i64("SELECT true FROM audit_log WHERE id = $1", old_audit)
            .await?,
        "запись журнала старше 90 суток удалена"
    );

    // Свежее и незавершённое осталось.
    assert_eq!(
        fixtures
            .count(
                "SELECT count(*) FROM voice_uploads WHERE object_key = $1",
                &fresh_key
            )
            .await?,
        1,
        "свежее аудио не тронуто"
    );
    assert!(
        fixtures.store.contains(&fresh_key),
        "объект свежего аудио на месте"
    );
    assert!(
        fixtures
            .exists_i64("SELECT true FROM jobs WHERE id = $1", fresh_done)
            .await?,
        "свежая запись очереди не тронута"
    );
    assert!(
        fixtures
            .exists_i64("SELECT true FROM jobs WHERE id = $1", old_pending)
            .await?,
        "незавершённую работу по возрасту не удаляем"
    );
    assert!(
        fixtures
            .exists_i64("SELECT true FROM audit_log WHERE id = $1", fresh_audit)
            .await?,
        "свежая запись журнала не тронута"
    );

    // Уборка: строки пользователя и поставленный проход ретеншна.
    sqlx::query("DELETE FROM jobs WHERE kind = $1 AND payload->>'job_id' = $2")
        .bind(RETENTION_JOB_KIND)
        .bind(&next_run)
        .execute(&pool)
        .await?;
    fixtures.cleanup(user_id, uid).await?;
    Ok(())
}

#[tokio::test]
async fn cross_border_consent_is_recorded_once() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    repo::ensure_user(&pool, uid).await?;

    let before = repo::get_user(&pool, uid).await?.expect("запись создана");
    assert!(before.consent_at.is_none(), "согласия пока нет");
    assert!(
        before.cross_border_consent_at.is_none(),
        "метки трансграничной передачи тоже нет"
    );

    let granted = repo::grant_consent(&pool, uid).await?;
    let cross_border = granted
        .cross_border_consent_at
        .expect("вместе с согласием ставится метка передачи за границу");
    assert!(granted.consent_at.is_some());

    let again = repo::grant_consent(&pool, uid).await?;
    assert_eq!(
        again.consent_at.map(|ts| ts.timestamp_micros()),
        granted.consent_at.map(|ts| ts.timestamp_micros()),
        "повторное нажатие не сдвигает дату согласия"
    );
    assert_eq!(
        again
            .cross_border_consent_at
            .map(|ts| ts.timestamp_micros()),
        Some(cross_border.timestamp_micros()),
        "и не сдвигает метку трансграничной передачи"
    );

    sqlx::query("DELETE FROM users WHERE tg_user_id = $1")
        .bind(uid)
        .execute(&pool)
        .await?;
    Ok(())
}

#[tokio::test]
async fn policy_page_is_public_and_without_scripts() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let uid = unique_uid();

    // Страница открывается без аутентификации — иначе согласие не с чем сверять.
    let response = app.client.get(app.url("/privacy-policy")).send().await?;
    assert_eq!(response.status(), StatusCode::OK);
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    assert!(
        content_type.starts_with("text/html"),
        "политика отдаётся как html, получено: {content_type}"
    );
    let body = response.text().await?;
    assert!(
        body.contains("Политика обработки персональных данных"),
        "текст политики на месте"
    );
    assert!(
        !body.contains("<script"),
        "на странице политики нет скриптов"
    );

    // Путь из ответа 403 (`consentUrl`) ведёт на ту же живую страницу.
    let forbidden = app
        .client
        .get(app.url("/api/v1/me"))
        .header(INIT_DATA_HEADER, app.init_data(uid)?)
        .send()
        .await?;
    assert_eq!(forbidden.status(), StatusCode::FORBIDDEN);
    let body: Value = forbidden.json().await?;
    assert_eq!(body["error"]["consentUrl"], "/privacy-policy");
    let consent_path = body["error"]["consentUrl"].as_str().unwrap_or_default();
    let policy = app.client.get(app.url(consent_path)).send().await?;
    assert_eq!(
        policy.status(),
        StatusCode::OK,
        "ссылка из отказа ведёт на живую страницу"
    );
    Ok(())
}

#[tokio::test]
async fn delete_me_schedules_deletion_and_requires_auth() -> Result<(), Box<dyn Error>> {
    let Some(app) = live_app().await? else {
        return Ok(());
    };
    let fixtures = Fixtures::new(&app.pool);
    let uid = unique_uid();

    // Без подписи — 401, до любой работы с данными.
    let unauth = app.delete_me(None).await?;
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // Записи нет: `DELETE` не создаёт профиль, удалять нечего.
    let init_data = app.init_data(uid)?;
    let nothing = app.delete_me(Some(&init_data)).await?;
    assert_eq!(nothing.status(), StatusCode::OK);
    let body: Value = nothing.json().await?;
    assert_eq!(body["status"], "nothing_to_delete");
    assert_eq!(
        fixtures
            .count(
                "SELECT count(*) FROM users WHERE tg_user_id::text = $1",
                &uid.to_string()
            )
            .await?,
        0,
        "запрос на удаление не создаёт строку пользователя"
    );

    // С данными — 202 и задача удаления в очереди.
    let user_id = fixtures.seed_user(uid).await?;
    fixtures.seed_task(user_id, "задача к удалению").await?;
    let accepted = app.delete_me(Some(&init_data)).await?;
    assert_eq!(accepted.status(), StatusCode::ACCEPTED);
    let body: Value = accepted.json().await?;
    assert_eq!(body["status"], "scheduled");
    let Some(deletion_id) = body["deletionId"].as_str().map(str::to_owned) else {
        return Err("в ответе нет deletionId".into());
    };

    let queued: i64 =
        sqlx::query_scalar("SELECT count(*) FROM jobs WHERE kind = $1 AND payload->>'job_id' = $2")
            .bind(DELETION_JOB_KIND)
            .bind(&deletion_id)
            .fetch_one(&app.pool)
            .await?;
    assert_eq!(queued, 1, "задача удаления поставлена ровно одна");

    // Воркер выполняет её тем же обработчиком, что зарегистрирован в `jobs`.
    let handler = DeletionHandler::new(app.pool.clone(), Some(fixtures.store()));
    handler
        .handle(json!({ "job_id": deletion_id, "tg_user_id": uid }))
        .await?;

    assert_eq!(
        fixtures
            .count(
                "SELECT count(*) FROM users WHERE tg_user_id::text = $1",
                &uid.to_string()
            )
            .await?,
        0,
        "после работы обработчика пользователя в базе нет"
    );

    // Повторный запрос после удаления снова отвечает «удалять нечего».
    let again = app.delete_me(Some(&init_data)).await?;
    assert_eq!(again.status(), StatusCode::OK);
    let body: Value = again.json().await?;
    assert_eq!(body["status"], "nothing_to_delete");

    sqlx::query("DELETE FROM jobs WHERE kind = $1 AND payload->>'job_id' = $2")
        .bind(DELETION_JOB_KIND)
        .bind(&deletion_id)
        .execute(&app.pool)
        .await?;
    fixtures.cleanup(user_id, uid).await?;
    Ok(())
}

/// Ретеншн ставит следующий проход сам и делает это идемпотентно.
#[tokio::test]
async fn retention_schedules_next_pass_idempotently() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    // Дата в будущем: строка не мешает другим наборам и не запускает проход.
    let at = chrono::Utc::now() + chrono::Duration::days(365);
    let job_id = plannir::privacy::retention_job_id(at);

    let first = schedule_retention(&pool, at).await?;
    assert!(first.is_some(), "первый проход поставлен");
    let second = schedule_retention(&pool, at).await?;
    assert!(
        second.is_none(),
        "повтор в те же сутки второй строки не создаёт"
    );

    let rows: i64 =
        sqlx::query_scalar("SELECT count(*) FROM jobs WHERE kind = $1 AND payload->>'job_id' = $2")
            .bind(RETENTION_JOB_KIND)
            .bind(&job_id)
            .fetch_one(&pool)
            .await?;
    assert_eq!(rows, 1);

    sqlx::query("DELETE FROM jobs WHERE kind = $1 AND payload->>'job_id' = $2")
        .bind(RETENTION_JOB_KIND)
        .bind(&job_id)
        .execute(&pool)
        .await?;
    Ok(())
}

/// 0.5.0-1 (revью 0.5.0-1, блокер 1): строка `feedback` и её скриншот уходят
/// вместе с аккаунтом. Сама строка уносится каскадом `DELETE FROM users`, но
/// объект в хранилище живёт отдельно — его удаление обязано идти вместе с
/// остальными объектами пользователя (ТЗ §5).
#[tokio::test]
async fn deletion_removes_feedback_screenshots_too() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let fixtures = Fixtures::new(&pool);
    let uid = unique_uid();
    let user_id = fixtures.seed_user(uid).await?;

    // Посев: заявка со скриншотом — объект в хранилище + строка feedback.
    let screenshot_key = format!("feedback/{user_id}/{}.png", Uuid::new_v4());
    fixtures
        .store
        .put(
            screenshot_key.clone(),
            b"fake-png-bytes".to_vec(),
            "image/png".to_owned(),
        )
        .await
        .map_err(|err| format!("объект не записан: {err}"))?;
    sqlx::query(
        "INSERT INTO feedback (user_id, kind, screen, title, body, screenshot_key, screenshot_mime) \
         VALUES ($1, 'bug', 'home', 'заголовок заявки', 'тело заявки достаточно длинное, чтобы пройти чек', $2, 'image/png')",
    )
    .bind(user_id)
    .bind(&screenshot_key)
    .execute(fixtures.pool)
    .await?;

    assert!(
        fixtures.store.contains(&screenshot_key),
        "объект на месте до удаления"
    );

    let report = delete_user_data(fixtures.pool, Some(&fixtures.store()), uid).await?;

    assert_eq!(
        report.feedback_screenshots_deleted, 1,
        "считается строка feedback"
    );
    assert_eq!(
        report.feedback_screenshot_objects_deleted, 1,
        "объект скриншота удалён из хранилища"
    );
    assert!(
        !fixtures.store.contains(&screenshot_key),
        "объект скриншота удалён из хранилища"
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM feedback WHERE user_id = $1")
            .bind(user_id)
            .fetch_one(fixtures.pool)
            .await?,
        0,
        "строки feedback сняты каскадом"
    );

    // Строки пользовательского пространства позади него чисты (delete уже убрал).
    fixtures.cleanup(user_id, uid).await?;
    Ok(())
}
