//! P8-T2 · испытания админ-доступа и аудита.
//!
//! Проверяются оба исхода одного и того же запроса: оператор получает сводку, а
//! любой другой пользователь — 403 **и** запись в `audit_log`. Второе — суть
//! карты: попытка доступа к админке без следа в журнале не считается закрытой.
//!
//! PostgreSQL нужен живой: без него испытания печатают `[пропуск]` и не падают
//! (`#[ignore]` в репозитории запрещён). Строка подключения — из `DATABASE_URL`.
//!
//! Свои строки каждое испытание убирает за собой: `audit_log` общая на весь
//! прогон `cargo test --workspace`, поэтому утверждения о числах ведутся по
//! своим `tg_user_id`, а не по всей таблице.

use std::error::Error;
use std::net::SocketAddr;
use std::time::Duration;

use axum::http::StatusCode;
use clap::Parser as _;
use plannir::admin::{ACTION_AUDIT, ACTION_DENIED, ACTION_STATS, Allowlist};
use plannir::auth::INIT_DATA_HEADER;
use plannir::auth::initdata::sign_fields;
use plannir::config::Config;
use plannir::state::AppState;
use serde_json::Value;
use sqlx::postgres::{PgPool, PgPoolOptions};
use tokio::net::TcpListener;
use uuid::Uuid;

/// Токен бота — фикстура-заглушка (в репозитории секретов нет, §12 ТЗ).
const TOKEN: &str = "123456:TEST-FIXTURE-TOKEN";

/// Redis админ-маршрутам не нужен: клиент создаётся, соединение не берётся.
const UNREACHABLE_REDIS: &str = "redis://127.0.0.1:1";

/// Соль маскирования для испытаний (значение-заглушка, не секрет).
const PII_SALT: &str = "test-salt";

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

/// Конфигурация стенда с указанным allowlist'ом операторов.
fn config(url: &str, admins: &[i64]) -> Config {
    let mut args = vec![
        "plannir".to_owned(),
        "--database-url".to_owned(),
        url.to_owned(),
        "--redis-url".to_owned(),
        UNREACHABLE_REDIS.to_owned(),
        "--telegram-bot-token".to_owned(),
        TOKEN.to_owned(),
        "--pii-salt".to_owned(),
        PII_SALT.to_owned(),
    ];
    if !admins.is_empty() {
        // Значение передаётся через `=`: идентификаторы испытаний отрицательные,
        // а clap иначе считает `-123…` ещё одним флагом.
        args.push(format!(
            "--admin-telegram-ids={}",
            admins
                .iter()
                .map(i64::to_string)
                .collect::<Vec<_>>()
                .join(",")
        ));
    }
    Config::parse_from(args)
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
    plannir::db::run_migrations(&pool).await?;
    Ok(Some(pool))
}

/// Стенд с живым HTTP-сервером и настроенным allowlist'ом.
struct Harness {
    addr: SocketAddr,
    pool: PgPool,
    client: reqwest::Client,
}

impl Harness {
    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    /// Валидный `initData` для `uid` со свежим `auth_date`.
    fn init_data(&self, uid: i64) -> Result<String, Box<dyn Error>> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs();
        let user = format!(r#"{{"id":{uid},"first_name":"Оператор","language_code":"ru"}}"#);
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

    /// `GET` с подписью (или без неё — `init_data = None`).
    async fn get(
        &self,
        path: &str,
        init_data: Option<&str>,
    ) -> Result<reqwest::Response, Box<dyn Error>> {
        let mut request = self.client.get(self.url(path));
        if let Some(init_data) = init_data {
            request = request.header(INIT_DATA_HEADER, init_data);
        }
        Ok(request.send().await?)
    }

    /// Сколько строк аудита этого пользователя с этим действием.
    async fn audit_rows(&self, uid: i64, action: &str) -> Result<i64, Box<dyn Error>> {
        Ok(
            sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE user_id = $1 AND action = $2")
                .bind(uid)
                .bind(action)
                .fetch_one(&self.pool)
                .await?,
        )
    }

    /// Убрать за собой строки аудита испытания.
    async fn cleanup(&self, uid: i64) -> Result<(), Box<dyn Error>> {
        sqlx::query("DELETE FROM audit_log WHERE user_id = $1")
            .bind(uid)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

/// Поднять приложение с allowlist'ом `admins`; `None` — стенда нет.
async fn live_app(admins: &[i64]) -> Result<Option<Harness>, Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(None);
    };
    let config = config(&database_url(), admins);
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

#[tokio::test]
async fn non_admin_gets_403_and_leaves_audit_row() -> Result<(), Box<dyn Error>> {
    let stranger = unique_uid();
    let Some(app) = live_app(&[unique_uid()]).await? else {
        return Ok(());
    };
    app.cleanup(stranger).await?;

    let response = app
        .get("/api/v1/admin/stats", Some(&app.init_data(stranger)?))
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::FORBIDDEN,
        "не оператор не должен видеть сводку"
    );
    let body: Value = response.json().await?;
    assert_eq!(body["error"]["code"], "admin_only");
    assert!(
        body["error"]["consentUrl"].is_null(),
        "403 админки — не про согласие: ссылки на политику быть не должно"
    );

    assert_eq!(
        app.audit_rows(stranger, ACTION_DENIED).await?,
        1,
        "отказ в доступе обязан остаться в журнале"
    );
    assert_eq!(
        app.audit_rows(stranger, ACTION_STATS).await?,
        0,
        "неудачный запрос не считается прочитанной сводкой"
    );

    // Кто именно стучался, журнал знает: user_id — Telegram-идентификатор.
    let stored: Option<i64> =
        sqlx::query_scalar("SELECT user_id FROM audit_log WHERE user_id = $1 AND action = $2")
            .bind(stranger)
            .bind(ACTION_DENIED)
            .fetch_optional(&app.pool)
            .await?;
    assert_eq!(stored, Some(stranger));

    app.cleanup(stranger).await?;
    Ok(())
}

#[tokio::test]
async fn admin_reads_stats_and_the_read_is_recorded() -> Result<(), Box<dyn Error>> {
    let admin = unique_uid();
    let Some(app) = live_app(&[admin]).await? else {
        return Ok(());
    };
    app.cleanup(admin).await?;

    let response = app
        .get("/api/v1/admin/stats", Some(&app.init_data(admin)?))
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let body: Value = response.json().await?;

    // Сводка — числа, а не список пользователей: персональных данных в ответе нет.
    assert!(
        body["users"].is_number(),
        "нет счётчика пользователей: {body}"
    );
    assert!(
        body["tasks"]["total"].is_number(),
        "нет счётчика задач: {body}"
    );
    assert!(
        body["queue"]["pending"].is_number(),
        "нет глубины очереди: {body}"
    );
    assert_eq!(
        body["admins"], 1,
        "операторов в сводке столько же, сколько в конфигурации"
    );
    assert_eq!(app.audit_rows(admin, ACTION_STATS).await?, 1);
    assert_eq!(app.audit_rows(admin, ACTION_DENIED).await?, 0);

    app.cleanup(admin).await?;
    Ok(())
}

#[tokio::test]
async fn admin_routes_require_authentication() -> Result<(), Box<dyn Error>> {
    let admin = unique_uid();
    let Some(app) = live_app(&[admin]).await? else {
        return Ok(());
    };
    app.cleanup(admin).await?;

    for path in ["/api/v1/admin/stats", "/api/v1/admin/audit"] {
        let response = app.get(path, None).await?;
        assert_eq!(
            response.status(),
            StatusCode::UNAUTHORIZED,
            "{path}: без подписи initData маршрут недоступен"
        );
    }

    // Ни одной записи: без подписи действующее лицо неизвестно, писать в журнал
    // нечего (иначе строки-призраки без user_id).
    assert_eq!(app.audit_rows(admin, ACTION_DENIED).await?, 0);
    app.cleanup(admin).await?;
    Ok(())
}

#[tokio::test]
async fn audit_feed_is_admin_only_and_masks_identifiers() -> Result<(), Box<dyn Error>> {
    let admin = unique_uid();
    let stranger = unique_uid();
    let Some(app) = live_app(&[admin]).await? else {
        return Ok(());
    };
    app.cleanup(admin).await?;
    app.cleanup(stranger).await?;

    // Не оператор журнал не читает — и это тоже попадает в журнал.
    let denied = app
        .get("/api/v1/admin/audit", Some(&app.init_data(stranger)?))
        .await?;
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);

    let response = app
        .get("/api/v1/admin/audit", Some(&app.init_data(admin)?))
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.text().await?;

    assert!(
        body.contains(ACTION_DENIED),
        "в журнале видно отклонённый доступ: {body}"
    );
    assert!(
        !body.contains(&stranger.to_string()) && !body.contains(&admin.to_string()),
        "идентификаторы в ответе должны быть замаскированы: {body}"
    );
    assert!(
        body.contains("u_"),
        "замаскированный идентификатор присутствует: {body}"
    );
    assert_eq!(app.audit_rows(admin, ACTION_AUDIT).await?, 1);

    app.cleanup(admin).await?;
    app.cleanup(stranger).await?;
    Ok(())
}

#[tokio::test]
async fn empty_allowlist_closes_admin_routes_for_everyone() -> Result<(), Box<dyn Error>> {
    let somebody = unique_uid();
    // Allowlist не задан вовсе — по умолчанию закрыто для всех.
    let Some(app) = live_app(&[]).await? else {
        return Ok(());
    };
    app.cleanup(somebody).await?;

    let response = app
        .get("/api/v1/admin/stats", Some(&app.init_data(somebody)?))
        .await?;
    assert_eq!(
        response.status(),
        StatusCode::FORBIDDEN,
        "без списка операторов админка закрыта"
    );
    assert_eq!(app.audit_rows(somebody, ACTION_DENIED).await?, 1);

    app.cleanup(somebody).await?;
    Ok(())
}

#[test]
fn allowlist_merges_both_configuration_sources() {
    // Поля выставляются здесь явно, а не через окружение процесса: список
    // операторов может быть задан переменной `ADMIN_TELEGRAM_IDS` в среде прогона
    // (гейт её выставляет), и испытание не должно от неё зависеть.
    let mut empty = config(&database_url(), &[]);
    empty.admin_tg_ids.clear();
    empty.admin_tg_id = None;
    assert!(
        Allowlist::from_config(&empty).is_empty(),
        "без настройки список пуст — админка закрыта"
    );

    let mut single = config(&database_url(), &[]);
    single.admin_tg_ids.clear();
    single.admin_tg_id = Some(555);
    let allowlist = Allowlist::from_config(&single);
    assert_eq!(allowlist.len(), 1);
    assert!(
        allowlist.contains(555),
        "одиночный ADMIN_TG_ID — тоже оператор"
    );

    // Оба источника складываются, а совпадение не удваивается: `ADMIN_TG_ID=555`
    // вместе со списком `555,777` даёт двух операторов, а не трёх.
    let mut both = config(&database_url(), &[]);
    both.admin_tg_ids = vec![555, 777];
    both.admin_tg_id = Some(555);
    let allowlist = Allowlist::from_config(&both);
    assert_eq!(allowlist.len(), 2, "дубликат схлопывается");
    assert!(allowlist.contains(555) && allowlist.contains(777));
    assert!(!allowlist.contains(999), "чужой идентификатор не проходит");
}

#[test]
fn admin_list_flag_parses_comma_separated_ids() {
    // Флаг и переменная названы одинаково (`ADMIN_TELEGRAM_IDS`); значение
    // передаётся через `=`, иначе clap считает отрицательный идентификатор ещё
    // одним флагом — на этом спотыкались испытания, пока идентификаторы были
    // отрицательными.
    let parsed = Config::parse_from([
        "plannir",
        "--database-url",
        &database_url(),
        "--redis-url",
        UNREACHABLE_REDIS,
        "--telegram-bot-token",
        TOKEN,
        "--admin-telegram-ids=-123456789,-987654321",
    ]);
    assert_eq!(parsed.admin_tg_ids, vec![-123_456_789, -987_654_321]);
}
