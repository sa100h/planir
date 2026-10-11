//! P3-T3b · испытания очереди отправки (mock Bot API + живой Redis).
//!
//! Проверяется поведение очереди, а не «вызвался ли метод»:
//! 1. без `429` отправка идёт ровно один раз;
//! 2. повтор с тем же ключом дедупликации в Telegram не уходит;
//! 3. `429` с `parameters.retry_after` → пауза не короче указанной и повтор,
//!    причём за время паузы запросов к боту **не больше двух** (нет busy-loop);
//! 4. окно чата 1/с откладывает вторую отправку минимум на секунду;
//! 5. недоступный Redis → fail-open: отправка всё равно происходит;
//! 6. при остановке новые отправки не берутся и в Telegram не ходят.
//!
//! Мок Bot API поднят на `std::net::TcpListener` вместо `httpmock`: нужны не
//! только «сколько запросов», но и **времена** запросов (сценарии 3 и 4 —
//! утверждения про секунды). Мок пишет время каждого запроса, отвечает по
//! сценарию и повторяет последний ответ, сколько бы раз его ни спросили.
//!
//! Redis нужен живой; без него испытания печатают причину и пропускаются
//! (`#[ignore]` в репозитории запрещён). PostgreSQL очереди не нужен.
//! Каждому испытанию — своя база Redis: ключ `send:global` глобален по своей
//! природе, и параллельные испытания мешали бы друг другу (AGENTS.md).

use std::error::Error;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use plannir::bot::api::BotApi;
use plannir::bot::limits::SendLimits;
use plannir::bot::send::{SendConfig, SendOutcome, SendQueue, SendRequest, dedup_key};
use plannir::config::Secret;
use plannir::shutdown::Shutdown;
use redis::Client;
use uuid::Uuid;

/// Фикстурный токен: настоящих секретов в испытаниях нет.
const TOKEN: &str = "123456:TEST-FIXTURE-TOKEN";

/// Заведомо недоступный Redis (loopback, закрытый порт).
const UNREACHABLE_REDIS: &str = "redis://127.0.0.1:6399";

/// Адрес Redis для испытаний (по умолчанию — локальный стенд).
fn redis_url() -> String {
    // Пустое значение — это «не задано»: иначе Client::open("") падает
    // с InvalidClientConfig и испытание валится вместо пропуска с причиной.
    std::env::var("REDIS_URL")
        .ok()
        .map(|url| url.trim().to_owned())
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| "redis://127.0.0.1:6379".to_string())
}

/// Счётчик баз этого файла.
///
/// Базы берутся **сверху** (12–15), а не с единицы: соседний набор `bot_limits.rs`
/// считает базы с единицы (1–11), и при общем пуле оба набора писали метки в один
/// и тот же `send:global`. Глобальное окно, выбитое соседом в полном прогоне,
/// закрывало отправку в моих испытаниях — измерено: `Error: Internal` в
/// `rate_limited_waits_retry_after_and_retries_without_busy_loop`, при этом
/// в одиночку файл был зелёный. Внутри файла базы могут повторяться: субъекты
/// лимита (чат и пользователь) уникальны, пересечение безвредно.
static NEXT_DB: AtomicU8 = AtomicU8::new(0);

/// Верхняя база диапазона, закреплённого за этим файлом.
const DB_TOP: u8 = 15;

/// Сколько баз закреплено за файлом.
const DB_SPAN: u8 = 4;

/// `REDIS_URL` с номером базы из диапазона этого файла.
fn redis_url_for_test() -> String {
    let step = NEXT_DB.fetch_add(1, Ordering::Relaxed) % DB_SPAN;
    format!("{}/{}", redis_url(), DB_TOP - step)
}

/// Лимитер на живом Redis либо `None` — пропуск с напечатанной причиной.
async fn live_limits() -> Option<SendLimits> {
    let url = redis_url_for_test();
    let client = match Client::open(url.clone()) {
        Ok(client) => client,
        Err(err) => {
            eprintln!("[пропуск] некорректный REDIS_URL: {err}");
            return None;
        }
    };
    let mut conn = match client.get_multiplexed_async_connection().await {
        Ok(conn) => conn,
        Err(err) => {
            eprintln!("[пропуск] Redis недоступен ({url}): {err}");
            eprintln!(
                "[пропуск] поднять стенд: podman run -d --name rl-redis -p 127.0.0.1:6379:6379 redis:7-alpine"
            );
            return None;
        }
    };
    if !matches!(
        redis::cmd("PING").query_async::<String>(&mut conn).await,
        Ok(pong) if pong == "PONG"
    ) {
        eprintln!("[пропуск] Redis не ответил PONG ({url})");
        return None;
    }
    Some(SendLimits::new(client))
}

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

    /// `429` с `parameters.retry_after` (тело, а не только заголовок).
    fn rate_limited(retry_after: u64) -> Self {
        Self {
            status: 429,
            body: format!(
                r#"{{"ok":false,"error_code":429,"parameters":{{"retry_after":{retry_after}}},"description":"Too many requests"}}"#
            ),
        }
    }
}

/// Мок Bot API: помнит время каждого запроса и отвечает по сценарию.
struct MockBot {
    base: String,
    log: Arc<Mutex<Vec<(String, Instant)>>>,
}

impl MockBot {
    /// Поднять мок. `replies` — ответы по порядку, последний повторяется.
    fn start(replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("порт для мока bot api");
        let port = listener.local_addr().expect("адрес мока").port();
        let log: Arc<Mutex<Vec<(String, Instant)>>> = Arc::new(Mutex::new(Vec::new()));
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

    /// Времена запросов в порядке прихода.
    fn times(&self) -> Vec<Instant> {
        self.log
            .lock()
            .expect("лог мока")
            .iter()
            .map(|(_path, at)| *at)
            .collect()
    }

    /// Очередь поверх этого мока и живого лимитера.
    fn queue(&self, limits: SendLimits, config: SendConfig, shutdown: Shutdown) -> SendQueue {
        let api = BotApi::with_base(Secret::new(TOKEN), self.base.clone());
        SendQueue::new(api, limits, shutdown, config)
    }
}

/// Обслужить одно соединение: прочитать запрос, записать время, ответить.
fn serve(mut stream: TcpStream, replies: &[Reply], log: &Arc<Mutex<Vec<(String, Instant)>>>) {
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
                let lower = header.to_ascii_lowercase();
                if let Some(value) = lower.strip_prefix("content-length:") {
                    content_length = value.trim().parse().unwrap_or(0);
                }
                if header.trim().is_empty() {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    if content_length > 0 {
        let mut body = vec![0_u8; content_length];
        let _ = reader.read_exact(&mut body);
    }

    let index = {
        let mut log = log.lock().expect("лог мока");
        log.push((path, Instant::now()));
        log.len().saturating_sub(1)
    };
    let reply = replies
        .get(index.min(replies.len().saturating_sub(1)))
        .cloned()
        .unwrap_or_else(Reply::ok);

    let response = format!(
        "HTTP/1.1 {} {}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
        reply.status,
        if reply.status == 200 { "OK" } else { "Error" },
        reply.body.len(),
        reply.body
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

/// Уникальный чат из UUID.
fn unique_id() -> i64 {
    let bytes = Uuid::new_v4().into_bytes();
    i64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ])
}

/// Ключ дедупликации, уникальный для испытания.
fn unique_key() -> String {
    format!("test:{}", Uuid::new_v4())
}

#[tokio::test]
async fn one_send_without_429_is_sent_once() -> Result<(), Box<dyn Error>> {
    let Some(limits) = live_limits().await else {
        return Ok(());
    };
    let bot = MockBot::start(vec![Reply::ok()]);
    let queue = bot.queue(limits, SendConfig::default(), Shutdown::new());

    let chat_id = unique_id();
    let user_id = unique_id();
    let started = Instant::now();
    let outcome = queue
        .send(SendRequest::new(chat_id, user_id, &unique_key(), "привет"))
        .await?;
    let elapsed = started.elapsed();

    assert_eq!(outcome, SendOutcome::Sent, "отправка без 429 — Sent");
    assert_eq!(bot.hits(), 1, "ровно один запрос к sendMessage");
    println!(
        "без 429: исход {outcome:?}, запросов {}, время {:.0} мс",
        bot.hits(),
        elapsed.as_secs_f64() * 1000.0
    );
    Ok(())
}

#[tokio::test]
async fn repeated_dedup_key_is_not_sent_twice() -> Result<(), Box<dyn Error>> {
    let Some(limits) = live_limits().await else {
        return Ok(());
    };
    let bot = MockBot::start(vec![Reply::ok()]);
    let queue = bot.queue(limits, SendConfig::default(), Shutdown::new());

    let chat_id = unique_id();
    let user_id = unique_id();
    let key = unique_key();
    let first = queue
        .send(SendRequest::new(chat_id, user_id, &key, "первое"))
        .await?;
    let second = queue
        .send(SendRequest::new(chat_id, user_id, &key, "повтор"))
        .await?;

    assert_eq!(first, SendOutcome::Sent, "первая отправка уходит");
    assert_eq!(second, SendOutcome::AlreadySent, "повтор — AlreadySent");
    assert_eq!(bot.hits(), 1, "в Telegram ушёл только один запрос");
    println!(
        "дедупликация: первый {first:?}, второй {second:?}, запросов {}",
        bot.hits()
    );
    Ok(())
}

#[tokio::test]
async fn rate_limited_waits_retry_after_and_retries_without_busy_loop() -> Result<(), Box<dyn Error>>
{
    let Some(limits) = live_limits().await else {
        return Ok(());
    };
    // Первый ответ — 429 с retry_after: 1, дальше успех.
    let bot = MockBot::start(vec![Reply::rate_limited(1), Reply::ok()]);
    let queue = bot.queue(limits, SendConfig::default(), Shutdown::new());

    let chat_id = unique_id();
    let user_id = unique_id();
    let started = Instant::now();
    let outcome = queue
        .send(SendRequest::new(
            chat_id,
            user_id,
            &unique_key(),
            "после 429",
        ))
        .await?;
    let elapsed = started.elapsed();

    let times = bot.times();
    let gap = times
        .get(1)
        .zip(times.first())
        .map(|(second, first)| second.duration_since(*first))
        .unwrap_or_default();

    assert_eq!(
        outcome,
        SendOutcome::Sent,
        "после паузы сообщение доставлено"
    );
    assert_eq!(bot.hits(), 2, "два запроса: 429 и повтор");
    assert!(
        gap >= Duration::from_secs(1),
        "повтор не раньше retry_after: между запросами {gap:?}"
    );
    assert!(
        elapsed >= Duration::from_secs(1),
        "ожидание заняло не меньше retry_after: {elapsed:?}"
    );
    println!(
        "429 → Sent: запросов {}, пауза между запросами {:.0} мс, всего {:.0} мс \
         (джиттер вверх: {:.0} мс)",
        bot.hits(),
        gap.as_secs_f64() * 1000.0,
        elapsed.as_secs_f64() * 1000.0,
        (gap.as_secs_f64() - 1.0).max(0.0) * 1000.0
    );
    Ok(())
}

#[tokio::test]
async fn exhausted_429_retries_return_error() -> Result<(), Box<dyn Error>> {
    let Some(limits) = live_limits().await else {
        return Ok(());
    };
    // Мок всегда отвечает 429: повторы должны кончиться явной ошибкой.
    let bot = MockBot::start(vec![Reply::rate_limited(1)]);
    let config = SendConfig {
        max_429_retries: 1,
        jitter: 0.0,
    };
    let queue = bot.queue(limits, config, Shutdown::new());

    let chat_id = unique_id();
    let user_id = unique_id();
    let started = Instant::now();
    let result = queue
        .send(SendRequest::new(chat_id, user_id, &unique_key(), "лимит"))
        .await;
    let elapsed = started.elapsed();

    assert!(result.is_err(), "исчерпание повторов — ошибка, не молчание");
    assert_eq!(bot.hits(), 2, "первая попытка и один повтор");
    println!(
        "429 всегда: ошибка {:?}, запросов {}, время {:.0} мс",
        result.err(),
        bot.hits(),
        elapsed.as_secs_f64() * 1000.0
    );
    Ok(())
}

#[tokio::test]
async fn chat_window_delays_second_send_by_a_second() -> Result<(), Box<dyn Error>> {
    let Some(limits) = live_limits().await else {
        return Ok(());
    };
    let bot = MockBot::start(vec![Reply::ok()]);
    let queue = bot.queue(limits, SendConfig::default(), Shutdown::new());

    // Один чат и один пользователь: второе сообщение обязано ждать окно 1/с.
    let chat_id = unique_id();
    let user_id = unique_id();
    let first_started = Instant::now();
    let first = queue
        .send(SendRequest::new(chat_id, user_id, &unique_key(), "первое"))
        .await?;
    let second = queue
        .send(SendRequest::new(chat_id, user_id, &unique_key(), "второе"))
        .await?;
    let times = bot.times();
    // Окно 1/с очередь отсчитывает от момента, когда первое сообщение **принято**
    // (то есть от вызова `send`, стоящего за `first_started`), а `times[0]` — момент,
    // когда первый запрос уже доехал до мока. На загруженном раннере между этими
    // моментами проходят сотни миллисекунд, и они вычитались из измеряемой разницы:
    // измерено на CI (run 38169284379) — «между запросами 583.761122ms» при
    // корректно работающем окне. Поэтому проверяем интервал от начала испытания до
    // прихода **второго** запроса: транспортная задержка первого только увеличивает
    // измеряемое значение и ложного падения дать не может.
    let from_start = times
        .get(1)
        .map(|second| second.duration_since(first_started))
        .unwrap_or_default();
    // Разница между вызовами мока — только для отчёта, утверждение по ней не строится.
    let gap = times
        .get(1)
        .zip(times.first())
        .map(|(second, first)| second.duration_since(*first))
        .unwrap_or_default();

    assert_eq!(first, SendOutcome::Sent);
    assert_eq!(second, SendOutcome::Sent, "второе сообщение не потеряно");
    assert_eq!(bot.hits(), 2);
    assert!(
        from_start >= Duration::from_secs(1),
        "окно чата 1/с: второе сообщение ушло через {from_start:?} после первого вызова \
         (между вызовами мока {gap:?})"
    );
    println!(
        "окно чата: запросов {}, второе ушло через {:.0} мс после первого вызова \
         (между вызовами мока {:.0} мс), всё испытание {:.0} мс",
        bot.hits(),
        from_start.as_secs_f64() * 1000.0,
        gap.as_secs_f64() * 1000.0,
        first_started.elapsed().as_secs_f64() * 1000.0
    );
    Ok(())
}

#[tokio::test]
async fn fail_open_when_redis_is_down() -> Result<(), Box<dyn Error>> {
    // Redis недоступен: лимиты и дедупликация не должны блокировать отправку.
    let Ok(client) = Client::open(UNREACHABLE_REDIS) else {
        eprintln!("[пропуск] некорректный адрес недоступного Redis");
        return Ok(());
    };
    let limits = SendLimits::new(client);
    let bot = MockBot::start(vec![Reply::ok()]);
    let queue = bot.queue(limits, SendConfig::default(), Shutdown::new());

    let started = Instant::now();
    let outcome = queue
        .send(SendRequest::new(
            unique_id(),
            unique_id(),
            &unique_key(),
            "fail-open",
        ))
        .await?;

    assert_eq!(outcome, SendOutcome::Sent, "без Redis отправка проходит");
    assert_eq!(bot.hits(), 1);
    println!(
        "fail-open (Redis {UNREACHABLE_REDIS}): {outcome:?}, запросов {}, время {:.0} мс",
        bot.hits(),
        started.elapsed().as_secs_f64() * 1000.0
    );
    Ok(())
}

#[tokio::test]
async fn stopped_queue_does_not_send() -> Result<(), Box<dyn Error>> {
    let Some(limits) = live_limits().await else {
        return Ok(());
    };
    let bot = MockBot::start(vec![Reply::ok()]);
    let shutdown = Shutdown::new();
    let queue = bot.queue(limits, SendConfig::default(), shutdown.clone());

    shutdown.trigger();
    let outcome = queue
        .send(SendRequest::new(
            unique_id(),
            unique_id(),
            &unique_key(),
            "не отправлять",
        ))
        .await?;

    assert_eq!(outcome, SendOutcome::Stopped, "после остановки — Stopped");
    assert_eq!(bot.hits(), 0, "в Telegram не ушло ничего");
    println!("остановка: исход {outcome:?}, запросов {}", bot.hits());
    Ok(())
}

#[test]
fn dedup_key_is_deterministic_and_distinct() {
    let key = dedup_key("reminder", 42, 7);
    assert_eq!(key, dedup_key("reminder", 42, 7), "ключ детерминирован");
    assert_ne!(key, dedup_key("reminder", 42, 8), "адресат различается");
    assert_ne!(key, dedup_key("reminder", 43, 7), "объект различается");
    assert_ne!(key, dedup_key("task", 42, 7), "вид различается");
    println!("ключ дедупликации: {key}");
}
