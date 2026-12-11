//! P3-T1 · испытания приёма апдейтов Telegram (webhook) на живом сервисе.
//!
//! Проверяется настоящий путь: `axum` → маршрут `/webhook/<hex12>` → проверка
//! `secret_token` → разбор `Update` (teloxide) → дедуп `update_id` в Redis →
//! обработчик апдейтов. Никаких моков вебхука: мок-сервер (`httpmock`) стоит
//! только там, где он и нужен — на стороне Bot API (`setWebhook`,
//! `getWebhookInfo`), потому что в тестах у нас нет настоящего токена бота.
//!
//! Роль «бизнес-обработчика» исполняет [`RecordingHandler`]: он считает вызовы
//! и, если PostgreSQL доступен, пишет настоящую строку в `tasks` — так AC
//! «не создаёт задач» проверяется по данным, а не только по счётчику.
//! Команды, которые действительно создают задачи из апдейта, — предмет P3-T2.
//!
//! Redis нужен живой (дедуп — часть проверяемого поведения); PostgreSQL для
//! большей части испытаний достаточно ленивого пула (`connect_lazy`), живой
//! нужен только там, где проверяется запись задачи. Если Redis недоступен —
//! испытание печатает причину и пропускается (AGENTS.md: без стенда `cargo test`
//! не падает; `#[ignore]` в репозитории запрещён).
//!
//! ```text
//! $ DATABASE_URL='postgres:///planner?host=/var/run/postgresql&user=$USER' \
//!   REDIS_URL='redis://127.0.0.1:6379' cargo test --test webhook_security
//! ```

use std::error::Error;
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use axum::http::StatusCode;
use clap::Parser as _;
use plannir::bot::webhook::{SECRET_HEADER, UpdateHandler, WebhookApi, dedup_key};
use plannir::config::{Config, Secret};
use plannir::shutdown::Shutdown;
use plannir::state::AppState;
use serde_json::{Value, json};
use sqlx::postgres::{PgPool, PgPoolOptions};
use teloxide::types::Update;
use tokio::net::TcpListener;
use uuid::Uuid;

/// Скрытый путь и секрет — фикстуры: настоящих значений в репозитории нет (§12 ТЗ).
const PATH_TOKEN: &str = "0123456789ab";
const SECRET: &str = "fixture-webhook-secret-42";
/// Токен бота — тоже фикстура (как в `tests/tasks_api.rs`).
const TOKEN: &str = "123456:TEST-FIXTURE-TOKEN";
const PUBLIC_URL: &str = "https://planner.example.com";

/// Разные испытания берут разными `update_id`, чтобы отметки дедупа не мешали
/// друг другу даже при параллельном прогоне.
const UPDATE_ID_FAKE: u32 = 900_100_001;
const UPDATE_ID_MALFORMED: u32 = 900_100_002;
const UPDATE_ID_PATHS: u32 = 900_100_003;
const UPDATE_ID_DUP: u32 = 900_100_004;
const UPDATE_ID_DISTINCT_A: u32 = 900_100_005;
const UPDATE_ID_DISTINCT_B: u32 = 900_100_006;
const UPDATE_ID_DRAIN: u32 = 900_100_007;
const UPDATE_ID_REJECTED: u32 = 900_100_008;

/// Telegram id пользователя-фикстуры в теле апдейта (отрицательные — свободны).
const TG_USER: i64 = -900_100_000;

/// Пользователи для проверок записи в `tasks` — у каждого испытания свой, иначе
/// параллельный прогон считал бы чужие строки.
const TG_USER_FAKE: i64 = -900_100_001;
const TG_USER_DUP: i64 = -900_100_004;

fn redis_url() -> String {
    // Пустое значение — это «не задано»: иначе Client::open("") падает
    // с InvalidClientConfig и испытание валится вместо пропуска с причиной.
    std::env::var("REDIS_URL")
        .ok()
        .map(|url| url.trim().to_owned())
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| "redis://127.0.0.1:1".to_owned())
}

fn database_url() -> String {
    if let Ok(url) = std::env::var("DATABASE_URL") {
        return url;
    }
    let user = std::env::var("PG_USER")
        .unwrap_or_else(|_| std::env::var("USER").unwrap_or_else(|_| "postgres".to_string()));
    let password = std::env::var("PG_PASSWORD").unwrap_or_default();
    format!("postgres://{user}:{password}@127.0.0.1:5432/planner")
}

/// Тело настоящего апдейта Telegram: личное сообщение с `/start`.
fn update_body(update_id: u32) -> Value {
    json!({
        "update_id": update_id,
        "message": {
            "message_id": update_id % 100_000,
            "date": 1_760_000_000,
            "chat": { "id": TG_USER, "type": "private" },
            "from": {
                "id": TG_USER,
                "is_bot": false,
                "first_name": "Проверка",
                "language_code": "ru"
            },
            "text": "/start"
        }
    })
}

/// Обработчик-двойник: считает вызовы и (при живом PostgreSQL) пишет задачу.
///
/// Запись в `tasks` — тот самый «побочный эффект», которого не должно быть у
/// поддельного или повторного апдейта; поэтому неверный секрет и дубль
/// проверяются по числу строк в таблице, а не только по счётчику в памяти.
struct RecordingHandler {
    seen: Mutex<Vec<u32>>,
    started: AtomicBool,
    processed: AtomicUsize,
    delay: Duration,
    pool: Option<PgPool>,
    user_id: Uuid,
}

impl RecordingHandler {
    fn new(delay: Duration, pool: Option<PgPool>, user_id: Uuid) -> Self {
        Self {
            seen: Mutex::new(Vec::new()),
            started: AtomicBool::new(false),
            processed: AtomicUsize::new(0),
            delay,
            pool,
            user_id,
        }
    }

    fn seen(&self) -> Vec<u32> {
        self.seen.lock().expect("мьютекс не отравлен").clone()
    }

    fn processed(&self) -> usize {
        self.processed.load(Ordering::SeqCst)
    }
}

impl UpdateHandler for RecordingHandler {
    fn handle(&self, update: Update) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(async move {
            self.seen
                .lock()
                .expect("мьютекс не отравлен")
                .push(update.id.0);
            self.started.store(true, Ordering::SeqCst);

            // Долгая обработка: нужна испытанию дренажа при остановке.
            if !self.delay.is_zero() {
                tokio::time::sleep(self.delay).await;
            }

            if let Some(pool) = &self.pool
                && let Err(err) = sqlx::query("INSERT INTO tasks (user_id, title) VALUES ($1, $2)")
                    .bind(self.user_id)
                    .bind(format!("задача из апдейта {}", update.id.0))
                    .execute(pool)
                    .await
            {
                eprintln!("[тест] задача из апдейта не записана: {err}");
            }

            self.processed.fetch_add(1, Ordering::SeqCst);
        })
    }
}

/// Стенд испытания: живой HTTP-сервер, обработчик, сигнал остановки.
struct Harness {
    addr: SocketAddr,
    client: reqwest::Client,
    handler: Arc<RecordingHandler>,
    shutdown: Shutdown,
    /// Живой PostgreSQL (если доступен) — для проверок записи в `tasks`.
    pool: Option<PgPool>,
    user_id: Uuid,
}

impl Harness {
    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    /// Отправить апдейт с указанным секретом (`None` — без заголовка).
    async fn post_update(&self, update_id: u32, secret: Option<&str>) -> (StatusCode, Value) {
        let mut request = self
            .client
            .post(self.url(&format!("/webhook/{PATH_TOKEN}")))
            .json(&update_body(update_id));
        if let Some(secret) = secret {
            request = request.header(SECRET_HEADER, secret);
        }
        let response = request.send().await.expect("запрос отправлен");
        let status = response.status();
        let body = response.json::<Value>().await.unwrap_or(Value::Null);
        (status, body)
    }

    /// Отправить произвольное (в том числе битое) тело.
    async fn post_raw(&self, path: &str, secret: Option<&str>, body: &str) -> StatusCode {
        let mut request = self.client.post(self.url(path)).body(body.to_owned());
        if let Some(secret) = secret {
            request = request.header(SECRET_HEADER, secret);
        }
        request.send().await.expect("запрос отправлен").status()
    }

    /// Сколько задач записано в БД для пользователя-фикстуры.
    async fn task_rows(&self) -> Option<i64> {
        let pool = self.pool.as_ref()?;
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM tasks WHERE user_id = $1")
            .bind(self.user_id)
            .fetch_one(pool)
            .await
            .ok()
    }
}

/// Конфигурация сервиса с настроенным webhook-ом (или без него).
fn config(with_webhook: bool) -> Config {
    let redis = redis_url();
    let mut args = vec![
        "plannir",
        "--database-url",
        "postgres://localhost/planner",
        "--redis-url",
        redis.as_str(),
    ];
    if with_webhook {
        args.extend_from_slice(&[
            "--webhook-path-token",
            PATH_TOKEN,
            "--webhook-secret-token",
            SECRET,
            "--webhook-public-url",
            PUBLIC_URL,
        ]);
    }
    Config::parse_from(args)
}

/// Поднять роутер приложения на эфемерном порту.
async fn spawn(
    config: Config,
    pool: PgPool,
    redis: redis::Client,
    handler: Arc<RecordingHandler>,
) -> Result<(SocketAddr, Shutdown), Box<dyn Error>> {
    let state = AppState::with_updates(config, pool, redis, handler);
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let shutdown = state.shutdown().clone();

    tokio::spawn(async move {
        if let Err(err) = axum::serve(listener, plannir::http::router(state)).await {
            eprintln!("[тест] сервер остановлен: {err}");
        }
    });

    Ok((addr, shutdown))
}

/// Стенд с живым Redis; `None` — стенда нет, испытание пропускается.
///
/// `db_user` — telegram id пользователя, под которым обработчик пишет задачу:
/// `Some` включает живые проверки записи в `tasks`, `None` — только счётчик.
async fn harness(delay: Duration, db_user: Option<i64>) -> Result<Option<Harness>, Box<dyn Error>> {
    let redis = redis::Client::open(redis_url())?;
    match tokio::time::timeout(
        Duration::from_secs(2),
        redis.get_multiplexed_async_connection(),
    )
    .await
    {
        Ok(Ok(_)) => {}
        Ok(Err(err)) => {
            eprintln!("[пропуск] Redis недоступен ({}): {err}", redis_url());
            return Ok(None);
        }
        Err(_) => {
            eprintln!("[пропуск] Redis не ответил за 2 с ({})", redis_url());
            return Ok(None);
        }
    }

    let url = database_url();
    let mut pool: Option<PgPool> = None;
    if db_user.is_some() {
        match PgPoolOptions::new()
            .max_connections(2)
            .acquire_timeout(Duration::from_secs(3))
            .connect(&url)
            .await
        {
            Ok(live) => pool = Some(live),
            Err(err) => eprintln!(
                "[тест] PostgreSQL недоступен ({url}): {err}; проверки записи в tasks пропускаются"
            ),
        }
    }
    // Даже без живого PostgreSQL состояние собирается: ленивый пул не соединяется.
    let app_pool = match &pool {
        Some(pool) => pool.clone(),
        None => PgPoolOptions::new().connect_lazy(&url)?,
    };

    let user_id = match (&pool, db_user) {
        (Some(pool), Some(tg_user_id)) => {
            let profile = plannir::users::repo::ensure_user(pool, tg_user_id).await?;
            // Повторный прогон обязан видеть чистую историю: иначе счётчик строк
            // в `tasks` включает задачи прошлых запусков.
            sqlx::query("DELETE FROM tasks WHERE user_id = $1")
                .bind(profile.id)
                .execute(pool)
                .await?;
            profile.id
        }
        _ => Uuid::nil(),
    };

    let handler = Arc::new(RecordingHandler::new(delay, pool.clone(), user_id));
    let (addr, shutdown) = spawn(config(true), app_pool, redis, Arc::clone(&handler)).await?;

    Ok(Some(Harness {
        addr,
        client: reqwest::Client::new(),
        handler,
        shutdown,
        pool,
        user_id,
    }))
}

/// TTL отметки дедупа в Redis: `-2` — ключа нет, `-1` — без срока жизни.
async fn dedup_ttl(update_id: u32) -> Option<i64> {
    let client = redis::Client::open(redis_url()).ok()?;
    let mut conn = client.get_multiplexed_async_connection().await.ok()?;
    redis::cmd("TTL")
        .arg(dedup_key(update_id))
        .query_async(&mut conn)
        .await
        .ok()
}

/// Убрать отметку дедупа, чтобы повторный прогон испытания был чистым.
async fn clear_dedup(update_id: u32) {
    if let Ok(client) = redis::Client::open(redis_url())
        && let Ok(mut conn) = client.get_multiplexed_async_connection().await
    {
        let _: Result<i64, _> = redis::cmd("DEL")
            .arg(dedup_key(update_id))
            .query_async(&mut conn)
            .await;
    }
}

/// Дождаться условия: опрос с мелким шагом (без гонок «уведомление до подписки»).
async fn wait_until(mut condition: impl FnMut() -> bool, timeout: Duration) -> bool {
    let deadline = tokio::time::Instant::now() + timeout;
    while tokio::time::Instant::now() < deadline {
        if condition() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    condition()
}

#[tokio::test]
async fn fake_webhook_without_or_with_wrong_secret_is_403_and_creates_nothing() {
    let Some(harness) = harness(Duration::ZERO, Some(TG_USER_FAKE))
        .await
        .expect("стенд")
    else {
        return;
    };
    clear_dedup(UPDATE_ID_FAKE).await;

    let (status, body) = harness.post_update(UPDATE_ID_FAKE, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "без заголовка: {body}");
    assert_eq!(body["error"]["code"], "forbidden");
    assert!(
        body["error"].get("consentUrl").is_none(),
        "403 webhook-а — не про согласие: ссылки на политику в теле быть не должно"
    );
    assert!(
        !body.to_string().contains(SECRET),
        "секрет не отражается в ответе"
    );

    for wrong in [
        "fixture-webhook-secret-4",
        "fixture-webhook-secret-43",
        "другой-бот",
    ] {
        let (status, _) = harness.post_update(UPDATE_ID_FAKE, Some(wrong)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "неверный секрет: {wrong}");
    }

    assert_eq!(
        harness.handler.seen(),
        Vec::<u32>::new(),
        "отклонённые запросы не доходят до обработчика"
    );
    if let Some(rows) = harness.task_rows().await {
        assert_eq!(rows, 0, "поддельный webhook не создаёт задач");
    }
    assert_eq!(
        dedup_ttl(UPDATE_ID_FAKE).await,
        Some(-2),
        "отклонённый запрос не отмечает update_id: повтор доставки должен пройти"
    );
}

#[tokio::test]
async fn secret_is_checked_before_the_body_is_parsed() {
    let Some(harness) = harness(Duration::ZERO, None).await.expect("стенд") else {
        return;
    };
    clear_dedup(UPDATE_ID_MALFORMED).await;

    // Битое тело + неверный секрет: проверка заголовка идёт первой, поэтому 403,
    // а не 400 — поддельный запрос не заставляет сервис разбирать JSON.
    let status = harness
        .post_raw(
            &format!("/webhook/{PATH_TOKEN}"),
            Some("wrong-secret"),
            "{ это не JSON",
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // С верным секретом то же тело — уже 400 и понятный код.
    let (status, body) = {
        let response = harness
            .client
            .post(harness.url(&format!("/webhook/{PATH_TOKEN}")))
            .header(SECRET_HEADER, SECRET)
            .body("{ это не JSON")
            .send()
            .await
            .expect("запрос отправлен");
        let status = response.status();
        (
            status,
            response.json::<Value>().await.unwrap_or(Value::Null),
        )
    };
    assert_eq!(status, StatusCode::BAD_REQUEST, "битый JSON: {body}");
    assert_eq!(body["error"]["code"], "malformed_body");
    assert_eq!(harness.handler.processed(), 0);
}

#[tokio::test]
async fn only_the_hidden_path_is_accepted() {
    let Some(harness) = harness(Duration::ZERO, None).await.expect("стенд") else {
        return;
    };
    clear_dedup(UPDATE_ID_PATHS).await;

    // Случайный hex12 вместо настроенного — маршрута нет.
    let (status, _) = {
        let response = harness
            .client
            .post(harness.url("/webhook/000000000000"))
            .header(SECRET_HEADER, SECRET)
            .json(&update_body(UPDATE_ID_PATHS))
            .send()
            .await
            .expect("запрос отправлен");
        (response.status(), ())
    };
    assert_eq!(status, StatusCode::NOT_FOUND, "чужой скрытый путь");

    for path in ["/webhook", "/webhook/", "/webhook/0123456789ab/extra"] {
        let status = harness.post_raw(path, Some(SECRET), "{}").await;
        assert_eq!(status, StatusCode::NOT_FOUND, "путь {path}");
    }

    // GET на маршрут приёма апдейтов не поддерживается.
    let status = harness
        .client
        .get(harness.url(&format!("/webhook/{PATH_TOKEN}")))
        .send()
        .await
        .expect("запрос отправлен")
        .status();
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);

    // Настроенный путь с верным секретом — 200.
    let (status, _) = harness.post_update(UPDATE_ID_PATHS, Some(SECRET)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(wait_until(|| harness.handler.processed() == 1, Duration::from_secs(2)).await);
}

#[tokio::test]
async fn duplicate_update_id_is_processed_once() {
    let Some(harness) = harness(Duration::ZERO, Some(TG_USER_DUP))
        .await
        .expect("стенд")
    else {
        return;
    };
    clear_dedup(UPDATE_ID_DUP).await;

    let (first, first_body) = harness.post_update(UPDATE_ID_DUP, Some(SECRET)).await;
    assert_eq!(first, StatusCode::OK, "{first_body}");
    assert!(wait_until(|| harness.handler.processed() == 1, Duration::from_secs(2)).await);

    // Повторная доставка того же update_id: 200 (иначе Telegram будет повторять
    // вечно), но обработки нет.
    let (second, second_body) = harness.post_update(UPDATE_ID_DUP, Some(SECRET)).await;
    assert_eq!(second, StatusCode::OK, "{second_body}");
    tokio::time::sleep(Duration::from_millis(150)).await;

    assert_eq!(
        harness.handler.seen(),
        vec![UPDATE_ID_DUP],
        "апдейт обработан один раз"
    );
    assert_eq!(harness.handler.processed(), 1);

    let ttl = dedup_ttl(UPDATE_ID_DUP).await.expect("TTL отметки дедупа");
    assert!(
        (1..=120).contains(&ttl),
        "отметка дедупа должна жить ≤ 120 с, получено {ttl}"
    );

    if let Some(rows) = harness.task_rows().await {
        assert_eq!(rows, 1, "повторный апдейт не создаёт вторую задачу");
    }
}

#[tokio::test]
async fn distinct_update_ids_are_both_processed() {
    let Some(harness) = harness(Duration::ZERO, None).await.expect("стенд") else {
        return;
    };
    clear_dedup(UPDATE_ID_DISTINCT_A).await;
    clear_dedup(UPDATE_ID_DISTINCT_B).await;

    let (a, _) = harness
        .post_update(UPDATE_ID_DISTINCT_A, Some(SECRET))
        .await;
    let (b, _) = harness
        .post_update(UPDATE_ID_DISTINCT_B, Some(SECRET))
        .await;
    assert_eq!((a, b), (StatusCode::OK, StatusCode::OK));
    assert!(
        wait_until(|| harness.handler.processed() == 2, Duration::from_secs(2)).await,
        "разные update_id обрабатываются оба: дедуп не должен глушить лишнее"
    );
    assert_eq!(harness.handler.seen().len(), 2);
}

#[tokio::test]
async fn shutdown_drains_in_flight_update_and_rejects_new_ones() {
    let Some(harness) = harness(Duration::from_millis(400), None)
        .await
        .expect("стенд")
    else {
        return;
    };
    clear_dedup(UPDATE_ID_DRAIN).await;
    clear_dedup(UPDATE_ID_REJECTED).await;

    let (status, _) = harness.post_update(UPDATE_ID_DRAIN, Some(SECRET)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        wait_until(
            || harness.handler.started.load(Ordering::SeqCst),
            Duration::from_secs(2)
        )
        .await,
        "обработчик обязан начать работу"
    );

    // Остановка: начатый апдейт доводится, новый — не принимается.
    harness.shutdown.trigger();
    let (status, body) = harness.post_update(UPDATE_ID_REJECTED, Some(SECRET)).await;
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "во время остановки новые апдейты не берём: {body}"
    );
    assert_eq!(body["error"]["code"], "not_ready");
    assert_eq!(
        harness.handler.seen(),
        vec![UPDATE_ID_DRAIN],
        "отклонённый апдейт не дошёл до обработчика"
    );
    assert_eq!(
        dedup_ttl(UPDATE_ID_REJECTED).await,
        Some(-2),
        "отклонённый апдейт не отмечен: Telegram повторит его после перезапуска"
    );

    assert!(
        harness.shutdown.wait_idle(Duration::from_secs(5)).await,
        "дренаж обязан дождаться начатой обработки"
    );
    assert_eq!(
        harness.handler.processed(),
        1,
        "начатый апдейт доведён до конца"
    );
}

#[tokio::test]
async fn accepted_update_answers_within_the_latency_budget() {
    // ТЗ §7: ответ 200 — быстрее 100 мс. Измеряется полный путь ответа:
    // проверка секрета → разбор `Update` → дедуп в Redis → запуск обработки.
    // Тело — настоящее сообщение Telegram (~300 байт), как в жизни.
    let Some(harness) = harness(Duration::ZERO, None).await.expect("стенд") else {
        return;
    };

    const WARMUP: u32 = 3;
    const REQUESTS: u32 = 100;
    const FIRST_ID: u32 = 900_200_000;

    // Прогрев: первая пара запросов измеряет установку соединения, а не приём.
    for offset in 0..WARMUP {
        let update_id = FIRST_ID + offset;
        clear_dedup(update_id).await;
        let (status, _) = harness.post_update(update_id, Some(SECRET)).await;
        assert_eq!(status, StatusCode::OK);
    }

    let mut samples = Vec::with_capacity(REQUESTS as usize);
    for offset in WARMUP..WARMUP + REQUESTS {
        let update_id = FIRST_ID + offset;
        clear_dedup(update_id).await;
        let started = std::time::Instant::now();
        let (status, _) = harness.post_update(update_id, Some(SECRET)).await;
        assert_eq!(status, StatusCode::OK);
        samples.push(started.elapsed());
    }

    samples.sort();
    let p50 = samples[samples.len() / 2];
    let p95 = samples[samples.len() * 95 / 100];
    let max = samples[samples.len() - 1];
    eprintln!("webhook: апдейтов {REQUESTS}, p50 {p50:?}, p95 {p95:?}, max {max:?}");

    assert!(
        p95 < Duration::from_millis(100),
        "бюджет ТЗ §7 — p95 < 100 мс, получено {p95:?}"
    );
    assert!(
        wait_until(
            || harness.handler.processed() == (WARMUP + REQUESTS) as usize,
            Duration::from_secs(5)
        )
        .await,
        "все принятые апдейты должны дойти до обработчика"
    );
}

#[tokio::test]
async fn webhook_is_not_mounted_without_configuration() {
    let redis = redis::Client::open(redis_url()).expect("клиент Redis");
    if tokio::time::timeout(
        Duration::from_secs(2),
        redis.get_multiplexed_async_connection(),
    )
    .await
    .is_err()
    {
        eprintln!("[пропуск] Redis недоступен ({})", redis_url());
        return;
    }

    let pool = PgPoolOptions::new()
        .connect_lazy(&database_url())
        .expect("ленивый пул");
    let handler = Arc::new(RecordingHandler::new(Duration::ZERO, None, Uuid::nil()));
    // Конфигурация БЕЗ webhook-переменных: маршрута быть не должно.
    let (addr, _shutdown) = spawn(config(false), pool, redis, Arc::clone(&handler))
        .await
        .expect("сервер поднят");

    let client = reqwest::Client::new();
    let status = client
        .post(format!("http://{addr}/webhook/{PATH_TOKEN}"))
        .header(SECRET_HEADER, SECRET)
        .json(&update_body(UPDATE_ID_PATHS))
        .send()
        .await
        .expect("запрос отправлен")
        .status();
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "без WEBHOOK_PATH_TOKEN/SECRET маршрут не монтируется"
    );
    assert_eq!(handler.processed(), 0);
}

#[tokio::test]
async fn set_webhook_sends_secret_limits_and_update_types() {
    let server = httpmock::MockServer::start();
    let mock = server.mock(|when, then| {
        when.method(httpmock::Method::POST)
            .path(format!("/bot{TOKEN}/setWebhook"))
            .json_body_includes(
                json!({
                    "url": format!("{PUBLIC_URL}/webhook/{PATH_TOKEN}"),
                    "secret_token": SECRET,
                    "max_connections": 40,
                    "allowed_updates": ["message", "edited_message", "callback_query", "my_chat_member"],
                    "drop_pending_updates": false,
                })
                .to_string(),
            );
        then.status(200)
            .json_body(json!({ "ok": true, "result": true }));
    });

    let api = WebhookApi::with_base(Secret::new(TOKEN), server.base_url());
    api.set_webhook(
        &format!("{PUBLIC_URL}/webhook/{PATH_TOKEN}"),
        &Secret::new(SECRET),
        false,
    )
    .await
    .expect("setWebhook выполнен");

    mock.assert();
    assert_eq!(mock.calls(), 1);
}

#[tokio::test]
async fn set_webhook_surfaces_bot_api_failure() {
    let server = httpmock::MockServer::start();
    server.mock(|when, then| {
        when.method(httpmock::Method::POST)
            .path(format!("/bot{TOKEN}/setWebhook"));
        then.status(200).json_body(json!({
            "ok": false,
            "error_code": 400,
            "description": "Bad Request: bad webhook: Failed to resolve host"
        }));
    });

    let api = WebhookApi::with_base(Secret::new(TOKEN), server.base_url());
    let result = api
        .set_webhook(
            &format!("{PUBLIC_URL}/webhook/{PATH_TOKEN}"),
            &Secret::new(SECRET),
            false,
        )
        .await;
    assert!(result.is_err(), "ok=false обязан стать ошибкой");
}

#[tokio::test]
async fn get_webhook_info_is_parsed_and_checked_for_cleanliness() {
    let url = format!("{PUBLIC_URL}/webhook/{PATH_TOKEN}");
    let server = httpmock::MockServer::start();

    // «Чистый» webhook: тот же адрес, пустая очередь, без ошибок доставки.
    let clean_mock = server.mock(|when, then| {
        when.method(httpmock::Method::GET)
            .path(format!("/bot{TOKEN}/getWebhookInfo"));
        then.status(200).json_body(json!({
            "ok": true,
            "result": {
                "url": url,
                "has_custom_certificate": false,
                "pending_update_count": 0,
                "max_connections": 40,
                "allowed_updates": ["message", "callback_query"]
            }
        }));
    });

    let api = WebhookApi::with_base(Secret::new(TOKEN), server.base_url());
    let info = api
        .get_webhook_info()
        .await
        .expect("getWebhookInfo выполнен");
    clean_mock.assert();

    assert_eq!(info.pending_update_count, 0);
    assert!(info.last_error_message.is_none());
    assert_eq!(info.max_connections, Some(40));
    assert!(
        plannir::bot::webhook::is_clean(&info, &url),
        "getWebhookInfo чист → exit-критерий P3 выполнен для этого стенда"
    );
    assert!(!plannir::bot::webhook::is_clean(
        &info,
        "https://other.example.com/webhook/x"
    ));
}
