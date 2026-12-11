//! P6-T1b · испытания отправки напоминаний.
//!
//! Проверяют то, что происходит **после** постановки строки в очередь: обработчик
//! заново читает задачу (удалённая и завершённая не напоминают), проверяет
//! `notify_enabled`, разводит отправку джиттером, отдаёт её очереди отправки
//! (дедупликация и лимиты — её забота) и переводит отказ Bot API в ретраи
//! очереди. Плюс измерение глубины очереди и алерт оператору.
//!
//! Стенд живой: PostgreSQL (строки задач и очереди), Redis (дедупликация
//! отправки), Bot API — мок на `TcpListener` (как в `tests/bot_send.rs`: нужен
//! видимый счётчик запросов и управляемые ответы).
//!
//! Нет стенда — испытание печатает причину и пропускается (`#[ignore]` запрещён).

use std::error::Error;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Duration as ChronoDuration, Utc};
use plannir::bot::api::BotApi;
use plannir::bot::limits::SendLimits;
use plannir::bot::send::{SendConfig, SendQueue};
use plannir::calendar::sync::{AlertFuture, NotifyAlert};
use plannir::config::Secret;
use plannir::jobs::worker::{JobError, JobHandler};
use plannir::reminders::{
    DISPATCH_JITTER_SECS, DispatchOutcome, ReminderDispatchHandler, SkipReason, check_depth,
    dispatch_jitter, reminder_depth, reminder_key, reschedule,
};
use plannir::shutdown::Shutdown;
use plannir::tasks::domain::TaskStatus;
use plannir::tasks::repo as tasks_repo;
use serde_json::Value;
use sqlx::postgres::{PgPool, PgPoolOptions};
use uuid::Uuid;

/// Фикстурный токен: настоящих секретов в испытаниях нет.
const TOKEN: &str = "123456:TEST-FIXTURE-TOKEN";

/// Telegram-чат оператора в испытании алерта (пространство тестов).
const OPERATOR_TG_ID: i64 = 777_000_123;

// --- стенд -----------------------------------------------------------------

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

/// Адрес Redis; пустое значение — «не задано».
fn redis_url() -> String {
    std::env::var("REDIS_URL")
        .ok()
        .map(|url| url.trim().to_owned())
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| "redis://127.0.0.1:1".to_owned())
}

/// Пул к живому PostgreSQL с накатанными миграциями; `None` — стенда нет.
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
            return Ok(None);
        }
    };
    plannir::db::run_migrations(&pool).await?;
    Ok(Some(pool))
}

/// Клиент Redis для дедупликации отправки; `None` — стенда нет.
fn live_redis() -> Option<redis::Client> {
    let url = redis_url();
    match redis::Client::open(url.clone()) {
        Ok(client) => {
            if client.get_connection().is_err() {
                eprintln!("[пропуск] Redis недоступен: {url}");
                return None;
            }
            Some(client)
        }
        Err(err) => {
            eprintln!("[пропуск] Redis не разбирается: {err}");
            None
        }
    }
}

/// Уникальный `tg_user_id` испытания (отрицательный — настоящие id положительны).
fn unique_uid() -> i64 {
    let random = Uuid::new_v4().as_u128() % 1_000_000_000;
    -((random as i64) + 1)
}

/// Пользователь с согласием и заданной включённостью уведомлений.
async fn ensure_user(pool: &PgPool, tg_user_id: i64, notify: bool) -> Result<Uuid, Box<dyn Error>> {
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO users (tg_user_id, consent_at, notify_enabled) VALUES ($1, now(), $2) \
         ON CONFLICT (tg_user_id) DO UPDATE SET notify_enabled = EXCLUDED.notify_enabled \
         RETURNING id",
    )
    .bind(tg_user_id)
    .bind(notify)
    .fetch_one(pool)
    .await?;
    Ok(id)
}

/// Задача со сроком (и, значит, напоминанием) — строкой в БД, как её оставляет
/// репозиторий задач: `remind_at` считает `task_from_row`-путь планирования.
async fn ensure_task(
    pool: &PgPool,
    user_id: Uuid,
    title: &str,
    due_in_hours: i64,
) -> Result<Uuid, Box<dyn Error>> {
    let due = Utc::now() + ChronoDuration::hours(due_in_hours);
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO tasks (user_id, title, due_at, remind_at, status) \
         VALUES ($1, $2, $3, $3, 'todo') RETURNING id",
    )
    .bind(user_id)
    .bind(title)
    .bind(due)
    .fetch_one(pool)
    .await?;
    Ok(id)
}

/// Поставить напоминание штатным планированием и вернуть его нагрузку из очереди.
async fn enqueue_reminder(
    pool: &PgPool,
    user_id: Uuid,
    task_id: Uuid,
) -> Result<Value, Box<dyn Error>> {
    let task = tasks_repo::get(pool, user_id, task_id)
        .await?
        .ok_or("задача не найдена")?;
    let outcome = reschedule(pool, user_id, &task, 0, true).await?;
    assert!(
        outcome.is_scheduled(),
        "напоминание не поставлено: {outcome:?}"
    );

    let payload: Value = sqlx::query_scalar(
        "SELECT payload FROM jobs WHERE kind = 'reminder.send' AND payload->>'task_id' = $1",
    )
    .bind(task_id.to_string())
    .fetch_one(pool)
    .await?;
    Ok(payload)
}

// --- мок Bot API -----------------------------------------------------------

/// Ответ мок-бота: HTTP-код и тело.
#[derive(Clone)]
struct Reply {
    status: u16,
    body: String,
}

impl Reply {
    /// `{"ok":true,"result":…}` — как у настоящего `sendMessage`.
    fn ok() -> Self {
        Self {
            status: 200,
            body: r#"{"ok":true,"result":{"message_id":1,"date":0,"chat":{"id":1,"type":"private"},"text":""}}"#.to_string(),
        }
    }

    /// Отказ Bot API: для очереди отправки это временный сбой.
    fn server_error() -> Self {
        Self {
            status: 500,
            body: r#"{"ok":false,"error_code":500,"description":"Internal Server Error"}"#
                .to_string(),
        }
    }
}

/// Мок Bot API: помнит путь и тело каждого запроса.
struct MockBot {
    base: String,
    log: Arc<Mutex<Vec<(String, String)>>>,
}

impl MockBot {
    /// Поднять мок; `replies` — ответы по порядку, последний повторяется.
    fn start(replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("порт для мока bot api");
        let port = listener.local_addr().expect("адрес мока").port();
        let log: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let log_in_thread = Arc::clone(&log);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let replies = replies.clone();
                let log = Arc::clone(&log_in_thread);
                std::thread::spawn(move || serve(stream, &replies, &log));
            }
        });
        Self {
            base: format!("http://127.0.0.1:{port}"),
            log,
        }
    }

    /// Сколько запросов пришло.
    fn hits(&self) -> usize {
        self.log.lock().expect("лог мока").len()
    }

    /// Тело последнего запроса (там же текст сообщения).
    fn last_body(&self) -> String {
        self.log
            .lock()
            .expect("лог мока")
            .last()
            .map(|(_path, body)| body.clone())
            .unwrap_or_default()
    }

    /// Очередь отправки поверх этого мока и живого Redis.
    fn queue(&self, redis: redis::Client, shutdown: Shutdown) -> SendQueue {
        let api = BotApi::with_base(Secret::new(TOKEN), self.base.clone());
        SendQueue::new(api, SendLimits::new(redis), shutdown, SendConfig::default())
    }
}

/// Обслужить одно соединение: прочитать запрос, записать его, ответить.
fn serve(mut stream: TcpStream, replies: &[Reply], log: &Arc<Mutex<Vec<(String, String)>>>) {
    let Ok(reader_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(reader_stream);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() {
        return;
    }
    let path = request_line
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .to_string();
    let mut content_length = 0_usize;
    loop {
        let mut header = String::new();
        match reader.read_line(&mut header) {
            Ok(0) => break,
            Ok(_) => {
                if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                    content_length = value.trim().parse().unwrap_or(0);
                }
                if header.trim().is_empty() {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    let mut body = String::new();
    if content_length > 0 {
        let mut raw = vec![0_u8; content_length];
        let _ = reader.read_exact(&mut raw);
        body = String::from_utf8_lossy(&raw).into_owned();
    }

    let index = {
        let mut log = log.lock().expect("лог мока");
        log.push((path, body));
        log.len().saturating_sub(1)
    };
    let reply = replies
        .get(index.min(replies.len().saturating_sub(1)))
        .cloned()
        .unwrap_or_else(Reply::ok);
    let response = format!(
        "HTTP/1.1 {} OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
        reply.status,
        reply.body.len(),
        reply.body
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

/// Канал алертов, который запоминает, что ему сказали (двойник очереди бота).
#[derive(Default)]
struct RecordingAlert {
    seen: Mutex<Vec<(i64, Uuid, String)>>,
}

impl NotifyAlert for RecordingAlert {
    fn alert<'a>(&'a self, tg_user_id: i64, user_id: Uuid, text: String) -> AlertFuture<'a> {
        Box::pin(async move {
            self.seen
                .lock()
                .expect("записи алертов")
                .push((tg_user_id, user_id, text));
            Ok(())
        })
    }
}

// --- испытания -------------------------------------------------------------

/// Напоминание уходит один раз: повторный запуск того же напоминания гасит
/// дедупликация очереди отправки (ключ — задача и момент).
#[tokio::test]
async fn напоминание_уходит_один_раз() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let Some(redis) = live_redis() else {
        return Ok(());
    };
    let bot = MockBot::start(vec![Reply::ok()]);
    let uid = unique_uid();
    let user_id = ensure_user(&pool, uid, true).await?;
    let task_id = ensure_task(&pool, user_id, "позвонить в банк", 3).await?;
    let payload = enqueue_reminder(&pool, user_id, task_id).await?;

    let handler = ReminderDispatchHandler::new(
        pool.clone(),
        Some(Arc::new(bot.queue(redis, Shutdown::new()))),
    )
    .with_jitter(Duration::ZERO);

    let first = handler.dispatch(payload.clone()).await?;
    assert_eq!(first, DispatchOutcome::Sent, "первая отправка должна уйти");
    assert_eq!(bot.hits(), 1, "в Bot API должен уйти один запрос");
    assert!(
        bot.last_body().contains("позвонить в банк"),
        "в сообщении должен быть заголовок задачи: {}",
        bot.last_body()
    );

    let second = handler.dispatch(payload).await?;
    assert_eq!(
        second,
        DispatchOutcome::AlreadySent,
        "повтор того же напоминания не должен уходить в Telegram"
    );
    assert_eq!(bot.hits(), 1, "второго запроса к Bot API быть не должно");
    Ok(())
}

/// Удалённая задача не напоминает: строку очереди воркер уже взял, поэтому
/// отмену догоняет повторная проверка задачи.
#[tokio::test]
async fn удалённая_задача_не_отправляет() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let Some(redis) = live_redis() else {
        return Ok(());
    };
    let bot = MockBot::start(vec![Reply::ok()]);
    let uid = unique_uid();
    let user_id = ensure_user(&pool, uid, true).await?;
    let task_id = ensure_task(&pool, user_id, "купить лампочку", 2).await?;
    let payload = enqueue_reminder(&pool, user_id, task_id).await?;

    sqlx::query("DELETE FROM tasks WHERE id = $1")
        .bind(task_id)
        .execute(&pool)
        .await?;

    let handler = ReminderDispatchHandler::new(
        pool.clone(),
        Some(Arc::new(bot.queue(redis, Shutdown::new()))),
    )
    .with_jitter(Duration::ZERO);
    let outcome = handler.dispatch(payload).await?;
    assert_eq!(
        outcome,
        DispatchOutcome::Skipped(SkipReason::Deleted),
        "задача удалена — отправлять нечего"
    );
    assert_eq!(bot.hits(), 0, "в Bot API не должно уйти ничего");
    Ok(())
}

/// Завершённая и отменённая задача не напоминает.
#[tokio::test]
async fn завершённая_задача_не_отправляет() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let Some(redis) = live_redis() else {
        return Ok(());
    };
    let bot = MockBot::start(vec![Reply::ok()]);
    let uid = unique_uid();
    let user_id = ensure_user(&pool, uid, true).await?;
    let task_id = ensure_task(&pool, user_id, "оплатить хостинг", 4).await?;
    let payload = enqueue_reminder(&pool, user_id, task_id).await?;

    sqlx::query("UPDATE tasks SET status = 'done' WHERE id = $1")
        .bind(task_id)
        .execute(&pool)
        .await?;

    let handler = ReminderDispatchHandler::new(
        pool.clone(),
        Some(Arc::new(bot.queue(redis, Shutdown::new()))),
    )
    .with_jitter(Duration::ZERO);
    let outcome = handler.dispatch(payload).await?;
    assert_eq!(
        outcome,
        DispatchOutcome::Skipped(SkipReason::Terminal(TaskStatus::Done)),
        "завершённая задача не напоминает"
    );
    assert_eq!(bot.hits(), 0);
    Ok(())
}

/// Выключенные уведомления — не отправка, а тихое завершение строки.
#[tokio::test]
async fn выключенные_уведомления_не_отправляют() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let Some(redis) = live_redis() else {
        return Ok(());
    };
    let bot = MockBot::start(vec![Reply::ok()]);
    let uid = unique_uid();
    let user_id = ensure_user(&pool, uid, true).await?;
    let task_id = ensure_task(&pool, user_id, "написать маме", 5).await?;
    let payload = enqueue_reminder(&pool, user_id, task_id).await?;

    sqlx::query("UPDATE users SET notify_enabled = false WHERE id = $1")
        .bind(user_id)
        .execute(&pool)
        .await?;

    let handler = ReminderDispatchHandler::new(
        pool.clone(),
        Some(Arc::new(bot.queue(redis, Shutdown::new()))),
    )
    .with_jitter(Duration::ZERO);
    let outcome = handler.dispatch(payload).await?;
    assert_eq!(
        outcome,
        DispatchOutcome::Skipped(SkipReason::NotificationsOff)
    );
    assert_eq!(bot.hits(), 0);
    Ok(())
}

/// Отказ Bot API — временный: строка уходит в ретраи очереди, а не теряется.
#[tokio::test]
async fn отказ_bot_api_уходит_в_ретраи() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let Some(redis) = live_redis() else {
        return Ok(());
    };
    let bot = MockBot::start(vec![Reply::server_error()]);
    let uid = unique_uid();
    let user_id = ensure_user(&pool, uid, true).await?;
    let task_id = ensure_task(&pool, user_id, "сдать отчёт", 6).await?;
    let payload = enqueue_reminder(&pool, user_id, task_id).await?;

    let handler = ReminderDispatchHandler::new(
        pool.clone(),
        Some(Arc::new(bot.queue(redis, Shutdown::new()))),
    )
    .with_jitter(Duration::ZERO);
    let err = handler
        .dispatch(payload)
        .await
        .expect_err("отказ отправки должен быть ошибкой обработчика");
    assert!(
        matches!(err, JobError::Transient(_)),
        "отказ Bot API должен быть временным (ретрай), получено {err:?}"
    );
    assert_eq!(bot.hits(), 1, "попытка отправки была");
    Ok(())
}

/// Обработчик очереди получает ту же работу, что и прямой вызов: вид
/// `reminder.send` зарегистрирован и умеет обрабатывать нагрузку.
#[tokio::test]
async fn обработчик_вида_reminder_send_обрабатывает_нагрузку() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let Some(redis) = live_redis() else {
        return Ok(());
    };
    let bot = MockBot::start(vec![Reply::ok()]);
    let uid = unique_uid();
    let user_id = ensure_user(&pool, uid, true).await?;
    let task_id = ensure_task(&pool, user_id, "проверить отчёт", 7).await?;
    let payload = enqueue_reminder(&pool, user_id, task_id).await?;

    let handler = ReminderDispatchHandler::new(
        pool.clone(),
        Some(Arc::new(bot.queue(redis, Shutdown::new()))),
    )
    .with_jitter(Duration::ZERO);
    handler.handle(payload).await?;
    assert_eq!(bot.hits(), 1, "через JobHandler отправка тоже уходит");
    Ok(())
}

/// Джиттер: тот же ключ — то же ожидание, значения внутри границы.
#[test]
fn джиттер_детерминирован_и_в_границах() {
    let key = reminder_key(
        Uuid::parse_str("11111111-2222-3333-4444-555555555555").expect("uuid"),
        DateTime::from_timestamp(1_700_000_000, 0).expect("метка"),
    );
    let first = dispatch_jitter(&key, DISPATCH_JITTER_SECS);
    let again = dispatch_jitter(&key, DISPATCH_JITTER_SECS);
    assert_eq!(first, again, "ожидание не должно меняться между попытками");
    assert!(
        first < Duration::from_secs(DISPATCH_JITTER_SECS),
        "ожидание должно быть меньше границы, получено {first:?}"
    );

    let other = dispatch_jitter(&format!("{key}:другая"), DISPATCH_JITTER_SECS);
    assert!(
        other < Duration::from_secs(DISPATCH_JITTER_SECS),
        "и у другого ключа — внутри границы"
    );
    assert_eq!(
        dispatch_jitter(&key, 0),
        Duration::ZERO,
        "нулевая граница — без ожидания"
    );

    // Разные ключи расходятся: иначе «разброс» был бы украшением.
    let distinct = (0..32)
        .map(|i| dispatch_jitter(&format!("{key}:{i}"), DISPATCH_JITTER_SECS))
        .collect::<std::collections::HashSet<_>>();
    assert!(
        distinct.len() > 1,
        "ожидания разных напоминаний должны отличаться"
    );
}

/// Джиттер откладывается: обработчик ждёт вычисленный джиттер, прежде чем
/// отдать отправку очереди, то есть напоминание не уходит раньше разброса.
///
/// Здесь — **реальные** (монотонные) часы с допуском, а не `start_paused = true`.
/// С виртуальными часами `elapsed()` — виртуальное время, но внутри
/// `dispatch()` идёт настоящий Redis (дедупликация, окно лимитов) и HTTP Bot
/// API: пока рантайм «запаркован» на реальном сетевом ожидании, авто-подъём
/// виртуальных часов раздувает `elapsed` до минут (в CI замечено `42471s` при
/// ожидании `19s`), и точное `assert_eq!(elapsed, expected)` падало. Точное
/// значение джиттера по всему диапазону закрепляет детерминированный чистый
/// тест `джиттер_детерминирован_и_в_границах`; здесь проверяем **механизм** —
/// что обработчик действительно дожидается свой джиттер и не уходит раньше.
///
/// Джиттер сознательно мал (2 с), а не полный [`DISPATCH_JITTER_SECS`]: на
/// реальных часах обработчик бы проспал до 59 с, и двадцать приёмочных
/// прогонов не уложились бы в лимит CI `test`. `with_jitter` для этого и
/// существует («испытания берут меньшую»).
#[tokio::test]
async fn джиттер_откладывает_отправку() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let Some(redis) = live_redis() else {
        return Ok(());
    };
    let bot = MockBot::start(vec![Reply::ok()]);
    let uid = unique_uid();
    let user_id = ensure_user(&pool, uid, true).await?;
    let task_id = ensure_task(&pool, user_id, "выпить таблетку", 8).await?;
    let payload = enqueue_reminder(&pool, user_id, task_id).await?;
    let key = payload["job_id"].as_str().unwrap_or_default().to_owned();

    // Та же граница, что обработчик передаст `dispatch_jitter` — значит мы
    // сравниваем с ровно тем сном, что он совершит.
    let jitter = Duration::from_secs(2);
    let expected = dispatch_jitter(&key, jitter.as_secs().max(1));

    let handler = ReminderDispatchHandler::new(
        pool.clone(),
        Some(Arc::new(bot.queue(redis, Shutdown::new()))),
    )
    .with_jitter(jitter);
    let started = tokio::time::Instant::now();
    let outcome = handler.dispatch(payload).await?;
    let elapsed = started.elapsed();

    assert_eq!(outcome, DispatchOutcome::Sent);
    // Нижняя граница: таймер не вернётся раньше джиттера, а монотонное время
    // только идёт — значит обработчик дождался свой джиттер (не ушёл раньше).
    // Верхняя — допуск на настоящий Redis/HTTP-трафик и зернистость таймера;
    // точное значение джиттера здесь не гоняется (за ним чистый тест выше).
    let headroom = Duration::from_secs(8);
    assert!(
        elapsed >= expected,
        "отправка не должна уйти раньше джиттера: ждало {elapsed:?}, джиттер {expected:?}"
    );
    assert!(
        elapsed <= expected + headroom,
        "отправка не должна заметно превышать джиттер: ждало {elapsed:?}, джиттер {expected:?}"
    );
    assert_eq!(bot.hits(), 1);
    Ok(())
}

/// Глубина очереди считается по виду `reminder.send`, а при переполнении
/// оператор получает алерт (и не получает, когда очередь в норме).
#[tokio::test]
async fn глубина_очереди_и_алерт_оператору() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };
    let uid = unique_uid();
    let user_id = ensure_user(&pool, uid, true).await?;

    // Абсолютные числа в общей таблице `jobs` не проверяем (AGENTS.md: в ней
    // живут строки других испытаний) — считаем прирост.
    let before = reminder_depth(&pool).await?;
    for i in 0..3 {
        let task_id = ensure_task(&pool, user_id, &format!("задача {i}"), 9).await?;
        enqueue_reminder(&pool, user_id, task_id).await?;
    }
    let after = reminder_depth(&pool).await?;
    // Прирост, а не абсолют: в `jobs` пишут и другие испытания (AGENTS.md).
    assert!(
        after >= before + 3,
        "глубина должна вырасти не меньше чем на три напоминания: было {before}, стало {after}"
    );

    let quiet = RecordingAlert::default();
    // Порог заведомо выше глубины — алерта нет (запас в 1000 строк: соседние
    // испытания тоже пишут в `jobs` и не должны делать это утверждение ложным).
    let calm = check_depth(&pool, Some(&quiet), Some(OPERATOR_TG_ID), after + 1_000).await?;
    assert!(
        !calm.alerted,
        "при глубине не выше порога алерта быть не должно"
    );
    assert!(quiet.seen.lock().expect("алерты").is_empty());

    // Порог ниже глубины — алерт уходит оператору.
    let loud = check_depth(&pool, Some(&quiet), Some(OPERATOR_TG_ID), before + 2).await?;
    assert!(loud.alerted, "переполнение должно дать алерт");
    let level = loud.depth / 1_000 * 1_000;
    let seen = quiet.seen.lock().expect("алерты");
    assert_eq!(seen.len(), 1, "ровно одно сообщение оператору");
    let (chat_id, user, text) = &seen[0];
    assert_eq!(*chat_id, OPERATOR_TG_ID, "алерт идёт в чат оператора");
    assert_eq!(
        *user,
        Uuid::nil(),
        "адресат в ключе дедупликации — оператор"
    );
    assert!(
        text.contains("Очередь напоминаний"),
        "в тексте должен быть предмет алерта: {text}"
    );
    assert!(
        text.contains(&level.to_string()),
        "в тексте должен быть уровень глубины {level}: {text}"
    );
    Ok(())
}
