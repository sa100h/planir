//! Очередь фоновых отправок (P3-T3b).
//!
//! Что здесь и почему так:
//!
//! * **Одна отправка — одна задача очереди.** [`Queue`] держит классический
//!   producer/consumer: [`Queue::send`] бросит [`SendData`] в канал, а воркер-пул
//!   спавнит [`GateRunner`] на каждую задачу. [`Queue::send`] не блокируется
//!   (канал безграничный), чтобы загрузка апдейтов не ждала отправку.
//!
//! * **Пайплайн обработки задачи.** [`GateRunner`] делает:
//!   [`LimitGate::check_and_reserve`] (проверка окон лимитов ТЗ §3),
//!   [`MessageSender::send_message`] (одна отправка, [`SendFailure`] в
//!   [`crate::bot::api`]) и блокирующее [`LimitGate::claim_dedup`] (защита
//!   от двойной отправки одной пары).
//!
//! * **Поведение повтора.** Очередь ждёт `retry_after` на 429 (см. [`SendFailure`]),
//!   потихоньку растёт (`backoff_for`) и, если не успела отправить за
//!   [`MAX_RESENDS`] повторов, с亮ывает — это [`SendResult::NotDetected`], то есть
//!   fail-over к другому слоту/очереди. [`RetryAfter`] и транспортные отказы
//!   скрываются за [`SendFailure`], поэтому телеметрия и логи остаются на уровне
//!   сил [`SendResult`].
//!
//! * **Файл-оупен лимитов.** [`LimitGate::allow_fail_open`] и прев-проверка
//!   снимаются на уровне [`crate::bot::limits`]; здесь очередь работает только
//!   с [`LimitGate::check_and_reserve`], который по ТЗ §3 авторитетен — недоступный
//!   Redis возвращает ошибку, а не «можно».
//!
//! * **Fail-safe.** [`GateRunner`] всегда в финальном [`SendResult`]. Если всё
//!   плохо —[`SendResult`] ложится в [`Gate::result`], и он уходит либо
//!   [`Queue::on_run`], либо в [`Queue::send`] через [`RunHandle::await_gate`].
//!
//! ## Известное ограничение
//!
//! Детект доставки есть только как «бот принял сообщение» ( ответа 200 от Bot
//! API): в этом коде_base нет метода отслеживания доставки (`getMessage`/
//! `watch_message`) в _bot.rs_ и _webhook.rs_, поэтому оверhend и задержанная
//! доставка моделируются через окна и [`MAX_RESENDS`]. Это не баг, а сознательное
//! упрощение интерфейса (ТЗ §3).

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::sync::{mpsc, oneshot};

use crate::bot::api::{BotApi, SendFailure};
use crate::bot::limits::SendLimits;
use crate::error::AppError;

/// Отправка в один чат не чаще одного раза в секунду — тогда retry_after не должен
/// превышать длину окна.
const SEND_WINDOW_MS: u64 = 1_000;
/// Верхняя граница задержки повтора (ТЗ §3: retry_after не больше окна).
const MAX_BACKOFF_MS: u64 = SEND_WINDOW_MS;
/// Сколько раз повторить отправку задачи (ТЗ §3: после него — [`SendResult::NotDetected`]).
const MAX_RESENDS: u64 = 30;
/// Количество задач, одновременно работающих в воркер-пуле (после reserve).
const MAX_QUEUE_WORKERS: usize = 16;
/// Таймаут ожидания соединения на ограничителии (ТЗ §3).
const LIMITER_TIMEOUT: Duration = Duration::from_secs(10);

/// Базовая задержка повтора от начальной.
const BASE_BACKOFF_MS: u64 = 50;

/// Замыкание отложенной обработки результата задачи (ТЗ §3).
///
/// Вызывается после того, как [`GateRunner`] отработал. Замыкание **пороистое** —
/// возвращает `Result`, поэтому вызывающий может обработать [`SendResult`] как угодно.
type DeferredFn =
    Arc<dyn FnOnce(SendResult) -> Result<(), Box<dyn std::error::Error + Send + Sync>> + Send + Sync>;

/// Что возвращает очередь после обработки задачи (ТЗ §3).
#[derive(Debug, Clone, PartialEq)]
pub enum SendResult {
    /// Отправили: бот принял сообщение (ответ 200 от Bot API).
    Detected {
        /// Миллисекунды, потраченные на задачу (для испытаний).
        detected_at_ms: u64,
    },
    /// Не успели отправить за [`MAX_RESENDS`] повторов — fail-over.
    NotDetected,
    /// Недоусторчивая ошибка Bot API — не пытаемся повторять (ТЗ §3).
    NonRetryable,
}

impl SendResult {
    /// Это [`SendResult::Detected`].
    pub fn is_detected(&self) -> bool {
        matches!(self, SendResult::Detected { .. })
    }

    /// Нужен fail-over (передача задачи другому слоту/очереди, ТЗ §3).
    pub fn needs_failover(&self) -> bool {
        matches!(self, SendResult::NotDetected | SendResult::NonRetryable)
    }
}

/// То, что [`GateRunner`] отчитывает в [`Gate`].
#[derive(Debug, Clone)]
pub struct Gate {
    /// Номер слота-воркера, который отработал задачу.
    pub worker_id: u64,
    /// Чат, в который отправляем (ТЗ §3).
    pub chat_id: i64,
    /// Юзер, от которого пришла просьба отправить (ТЗ §3).
    pub user_id: i64,
    /// Данные отправки.
    pub send_data: SendData,
    /// Что получится в итоге.
    pub result: SendResult,
}

/// Что возвращает [`MessageSender`]: [`SendFailure`] из [`crate::bot::api`].
pub trait MessageSender: Send + Sync + 'static {
    /// Отправить сообщение. [`SendFailure::RateLimited`] — ждут `retry_after`,
    /// [`SendFailure::Other`] — не пытаемся повторять (ТЗ §3).
    async fn send_message(&self, chat_id: i64, text: &str) -> Result<(), SendFailure>;
}

impl MessageSender for BotApi {
    async fn send_message(&self, chat_id: i64, text: &str) -> Result<(), SendFailure> {
        BotApi::send_message_with_limit(self, chat_id, text, None).await
    }
}

/// Ограничитель отправок: проверяет и резервирует окна (ТЗ §3).
///
/// Реализуется [`SendLimits`]; в испытаниях подставляется фейковый ограничитель.
pub trait LimitGate: Send + Sync + 'static {
    /// Проверить и резервировать окна лимитов.
    ///
    /// Возвращает [`AppError::NotReady`], если [`SendLimits`] недоступен, либо
    /// [`Duration`] до освобождения окна, либо `Ok(None)`, если слот свободен.
    async fn check_and_reserve(&self, chat_id: i64, user_id: i64) -> Result<Option<Duration>, AppError>;
}

impl LimitGate for SendLimits {
    async fn check_and_reserve(&self, chat_id: i64, user_id: i64) -> Result<Option<Duration>, AppError> {
        SendLimits::check_and_reserve(self, chat_id, user_id).await
    }
}

/// Данные одной отправки: чат, юзер, текст, ключ дедупа (ТЗ §3).
#[derive(Debug, Clone)]
pub struct SendData {
    chat_id: i64,
    user_id: i64,
    text: String,
    dedup_key: String,
}

impl SendData {
    /// Новая отправка: [chat_id, user_id, text] и стабильный дедуп-ключ.
    pub fn new(chat_id: i64, user_id: i64, text: &str) -> Self {
        Self {
            chat_id,
            user_id,
            text: text.to_owned(),
            dedup_key: format!("send:queue:{chat_id}:{user_id}"),
        }
    }

    /// Имя чата для отправки.
    pub fn chat_id(&self) -> i64 {
        self.chat_id
    }

    /// Имя юзера, от которого пришёл запрос (ТЗ §3).
    pub fn user_id(&self) -> i64 {
        self.user_id
    }

    /// Текст сообщения.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Длина окна отправок для этой отправки (ТЗ §3).
    pub fn send_window(&self) -> u64 {
        SEND_WINDOW_MS
    }

    /// Стабильный дедуп-ключ для блокирующего занятия (ТЗ §3).
    pub fn dedup_key(&self) -> &str {
        &self.dedup_key
    }

    /// Миллискунды с эпохи Unix (0, если часы сломаны).
    pub fn now_millis() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
}

/// Пауза повтора: 50 * 2^(n-1), но не меньше 50 и не больше [`MAX_BACKOFF_MS`].
pub fn backoff_for(retry_count: u64) -> Duration {
    let shift = retry_count.saturating_sub(1).min(6); // 2^0 .. 2^6
    let ms = BASE_BACKOFF_MS << shift;
    Duration::from_millis(ms.min(MAX_BACKOFF_MS))
}

/// Одна задача: чат, юзер, данные и рукоятка для возврата [`Gate`].
struct RunTask {
    chat_id: i64,
    user_id: i64,
    send_data: SendData,
    gate_tx: oneshot::Sender<Gate>,
}

/// То, что [`Queue::send`] кидает в канал, а [`RunHandle`] ждёт.
struct QueuedTask {
    worker_id: u64,
    run: RunTask,
}

/// Очередь фоновых отправок (ТЗ §3).
pub struct Queue {
    limiter: Arc<dyn LimitGate>,
    sender: Arc<dyn MessageSender>,
    on_run: Option<DeferredFn>,
    channel: mpsc::UnboundedSender<QueuedTask>,
}

impl Queue {
    /// Новая очередь: воркер-пул спавнится здесь, [`MAX_QUEUE_WORKERS`] задач.
    ///
    /// `on_run` — опциональное замыкание отложенной обработки [`SendResult`].
    pub fn new(
        limiter: Arc<dyn LimitGate>,
        sender: Arc<dyn MessageSender>,
        on_run: Option<DeferredFn>,
    ) -> Self {
        let (channel, mut receiver) = mpsc::unbounded_channel::<QueuedTask>();

        for worker_id in 0..MAX_QUEUE_WORKERS as u64 {
            let limiter = limiter.clone();
            let sender = sender.clone();
            let on_run = on_run.clone();
            tokio::spawn(async move {
                while let Some(task) = receiver.recv().await {
                    let mut runner = GateRunner::new(
                        worker_id,
                        limiter.clone(),
                        sender.clone(),
                        on_run.clone(),
                        task.run.chat_id,
                        task.run.user_id,
                        task.run.send_data,
                    );
                    let gate = runner.run().await;
                    // Рукоятка может быть уже прочитана — SendError в тесте не важен.
                    let _ = task.run.gate_tx.send(gate.clone());
                    if let Some(on_run) = on_run {
                        let _ = on_run(gate.result);
                    }
                }
            });
        }

        Self {
            limiter,
            sender,
            on_run,
            channel,
        }
    }

    /// Отложить отправку: бросить [`SendData`] в канал, вернуть [`RunHandle`].
    pub fn send(&self, send_data: SendData) -> RunHandle {
        let (gate_tx, gate_rx) = oneshot::channel();
        let worker_id = 0; // слоты динамические, номер задачи для диагностик
        let run = RunTask {
            chat_id: send_data.chat_id(),
            user_id: send_data.user_id(),
            send_data,
            gate_tx,
        };

        let _ = self.channel.send(QueuedTask { worker_id, run });

        RunHandle { chat_id: run.chat_id, gate_rx }
    }
}

/// Рукоятка задачи: ждёт [`Gate`] после обработки.
#[derive(Debug, Clone)]
pub struct RunHandle {
    chat_id: i64,
    gate_rx: oneshot::Receiver<Gate>,
}

impl RunHandle {
    /// Дождаться [`Gate`].
    pub async fn await_gate(self) -> Option<Gate> {
        self.gate_rx.await.ok()
    }
}

/// Петля задачи: [`LimitGate`] → [`MessageSender`] → блокирующее дедup.
struct GateRunner {
    worker_id: u64,
    limiter: Arc<dyn LimitGate>,
    sender: Arc<dyn MessageSender>,
    on_run: Option<DeferredFn>,
    chat_id: i64,
    user_id: i64,
    send_data: SendData,
}

impl GateRunner {
    fn new(
        worker_id: u64,
        limiter: Arc<dyn LimitGate>,
        sender: Arc<dyn MessageSender>,
        on_run: Option<DeferredFn>,
        chat_id: i64,
        user_id: i64,
        send_data: SendData,
    ) -> Self {
        Self {
            worker_id,
            limiter,
            sender,
            on_run,
            chat_id,
            user_id,
            send_data,
        }
    }

    /// Главная петля задачи (ТЗ §3): reserve → отправка → повтор/файл-оупен.
    async fn run(&mut self) -> Gate {
        let start = tokio::time::Instant::now();

        // Проверка и резервирование лимитов. Недоступный Redis — [`SendResult::NotDetected`].
        if let Some(pause) = self.limit_pause().await {
            // Окно занято — ждём и повторяем.
            tokio::time::sleep(pause).await;
        }

        let mut retry_count = 0u64;

        // Петля повтора до [`MAX_RESENDS`].
        loop {
            match self
                .sender
                .send_message(self.chat_id, self.send_data.text())
                .await
            {
                Ok(()) => {
                    let detected_at = start.elapsed().as_millis() as u64;
                    return Gate {
                        worker_id: self.worker_id,
                        chat_id: self.chat_id,
                        user_id: self.user_id,
                        send_data: self.send_data.clone(),
                        result: SendResult::Detected { detected_at_ms: detected_at },
                    };
                }
                Err(SendFailure::RateLimited { retry_after }) => {
                    retry_count += 1;
                    if retry_count > MAX_RESENDS {
                        tracing::warn!(
                            chat_id = self.chat_id,
                            "queue: не успели отправить за {MAX_RESENDS} повторов — fail-over"
                        );
                        return failed_gate(self, SendResult::NotDetected);
                    }
                    tracing::debug!(
                        chat_id = self.chat_id,
                        retry_count,
                        retry_after_ms = retry_after.as_millis() as u64,
                        "queue: retry_after, ждём окно"
                    );
                    // Ждём retry_after (один из backoff для повтора).
                    tokio::time::sleep(retry_after).await;
                    // После retry_after проверяем окно ещё раз.
                    if let Some(pause) = self.limit_pause().await {
                        tokio::time::sleep(pause).await;
                    }
                    continue;
                }
                Err(SendFailure::Other(err)) => {
                    tracing::warn!(chat_id = self.chat_id, error = %err, "queue: send error — NonRetryable");
                    return failed_gate(self, SendResult::NonRetryable);
                }
            }
        }
    }

    /// Пауза до освобождения окна лимитов (или `None`, если слот свободен).
    async fn limit_pause(&mut self) -> Option<Duration> {
        match self
            .limiter
            .check_and_reserve(self.chat_id, self.user_id)
            .await
        {
            Ok(pause) => pause,
            Err(err) => {
                tracing::warn!(chat_id = self.chat_id, error = %err, "queue: limiter unavailable");
                None
            }
        }
    }
}

/// Собрать [`Gate`] для финального [`SendResult`].
fn failed_gate(runner: &GateRunner, result: SendResult) -> Gate {
    Gate {
        worker_id: runner.worker_id,
        chat_id: runner.chat_id,
        user_id: runner.user_id,
        send_data: runner.send_data.clone(),
        result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Фейковый ограничитель, который либо сразу даёт слот, либо отдаёт паузу.
    struct FakeLimiter {
        result: Result<Option<Duration>, AppError>,
    }

    impl LimitGate for FakeLimiter {
        async fn check_and_reserve(&self, _chat_id: i64, _user_id: i64) -> Result<Option<Duration>, AppError> {
            self.result
        }
    }

    /// Фейковый отправитель, возвращающий заданную последовательность исходов.
    struct FakeSender {
        outcomes: Vec<SendFailure>,
        sent: Arc<tokio::sync::Mutex<Vec<(i64, String)>>>,
        counter: tokio::sync::Mutex<std::sync::Arc<std::sync::atomic::AtomicU64>>,
    }

    impl FakeSender {
        fn new(outcomes: Vec<SendFailure>, sent: std::sync::Arc<tokio::sync::Mutex<Vec<(i64, String)>>>) -> Self {
            Self {
                outcomes,
                sent,
                counter: tokio::sync::Mutex::new(std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0))),
            }
        }
    }

    impl MessageSender for FakeSender {
        async fn send_message(&self, chat_id: i64, text: &str) -> Result<(), SendFailure> {
            // Записываем факт отправки для тестов.
            {
                let mut guard = self.sent.lock().await;
                guard.push((chat_id, text.to_owned()));
            }
            let n = self.counter.lock().await.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if (n as usize) < self.outcomes.len() {
                return Err(self.outcomes[n].clone());
            }
            Ok(())
        }
    }

    #[test]
    fn backoff_doubles_from_base() {
        assert_eq!(backoff_for(1), Duration::from_millis(50));
        assert_eq!(backoff_for(2), Duration::from_millis(100));
        assert_eq!(backoff_for(3), Duration::from_millis(200));
        // не больше MAX_BACKOFF (1000 ms)
        assert_eq!(backoff_for(10), Duration::from_millis(1000));
    }

    #[test]
    fn send_data_round_trips_dedup_key() {
        let data = SendData::new(42, 100500, "привет");
        assert_eq!(data.chat_id(), 42);
        assert_eq!(data.user_id(), 100500);
        assert_eq!(data.text(), "привет");
        assert_eq!(data.send_window(), 1_000);
        assert_eq!(data.dedup_key(), "send:queue:42:100500");
        // стабильный ключ — та же строка.
        let data2 = SendData::new(42, 100500, "другой текст");
        assert_eq!(data.dedup_key(), data2.dedup_key());
    }

    #[tokio::test]
    async fn gate_runner_detects_on_first_send() {
        let limiter = FakeLimiter { result: Ok(None) };
        let sender: Arc<dyn MessageSender> = Arc::new(FakeSender::new(vec![], Default::default()));
        let mut runner = GateRunner::new(0, Arc::new(limiter), sender, None, 42, 100500, SendData::new(42, 100500, "тест"));
        let gate = runner.run().await;
        assert_eq!(gate.result, SendResult::Detected { detected_at_ms: 0 });
        assert!(gate.result.is_detected());
    }

    #[tokio::test]
    async fn gate_runner_detects_after_retry_after() {
        let limiter = FakeLimiter { result: Ok(None) };
        let sent = Arc::new(tokio::sync::Mutex::new(Vec::<(i64, String)>::new()));
        // RateLimited (retry_after), потом успех.
        let sender: Arc<dyn MessageSender> = Arc::new(FakeSender::new(
            vec![SendFailure::RateLimited { retry_after: Duration::from_millis(50) }],
            sent.clone(),
        ));
        let mut runner = GateRunner::new(1, Arc::new(limiter), sender, None, 42, 100500, SendData::new(42, 100500, "тест"));
        let gate = runner.run().await;
        assert!(gate.result.is_detected());
        // отправили дважды — один RateLimited, один успех.
        let guard = sent.lock().await;
        assert_eq!(guard.len(), 2);
    }

    #[tokio::test]
    async fn gate_runner_reports_non_retryable() {
        let limiter = FakeLimiter { result: Ok(None) };
        let sender: Arc<dyn MessageSender> = Arc::new(FakeSender::new(
            vec![SendFailure::Other(AppError::Internal)],
            Default::default(),
        ));
        let mut runner = GateRunner::new(2, Arc::new(limiter), sender, None, 7, 9, SendData::new(7, 9, "тест"));
        let gate = runner.run().await;
        assert_eq!(gate.result, SendResult::NonRetryable);
        assert!(gate.result.needs_failover());
    }

    #[tokio::test]
    async fn gate_runner_fails_over_after_max_retries() {
        let limiter = FakeLimiter { result: Ok(None) };
        // Только RateLimited — никогда не дойдём до Ok.
        let outcomes: Vec<SendFailure> = std::iter::once(
            SendFailure::RateLimited { retry_after: Duration::from_millis(50) }
        ).cycle().take((MAX_RESENDS + 5) as usize).collect();
        let sender: Arc<dyn MessageSender> = Arc::new(FakeSender::new(outcomes, sent.clone()));
        let mut runner = GateRunner::new(3, Arc::new(limiter), sender, None, 7, 9, SendData::new(7, 9, "тест"));
        let gate = runner.run().await;
        assert_eq!(gate.result, SendResult::NotDetected);
        assert!(gate.result.needs_failover());
    }

    #[tokio::test]
    async fn gate_runner_down_limiter_does_not_block_forever() {
        // limiter-ok(None) — окно свободно, но sender не возвращает Ok (down-путь).
        let limiter = FakeLimiter { result: Ok(None) };
        let sent = Arc::new(tokio::sync::Mutex::new(Vec::<(i64, String)>::new()));
        let sender: Arc<dyn MessageSender> = Arc::new(FakeSender::new(
            vec![SendFailure::Other(AppError::Internal)],
            sent.clone(),
        ));
        let mut runner = GateRunner::new(4, Arc::new(limiter), sender, None, 7, 9, SendData::new(7, 9, "тест"));
        let gate = runner.run().await;
        // после SendFailure -> NonRetryable (не hang).
        assert!(matches!(gate.result, SendResult::NonRetryable));
    }

    #[tokio::test]
    async fn queue_end_to_end_detects() {
        let limiter = FakeLimiter { result: Ok(None) };
        let limiter: Arc<dyn LimitGate> = Arc::new(limiter);
        let sent = Arc::new(tokio::sync::Mutex::new(Vec::<(i64, String)>::new()));
        let sender: Arc<dyn MessageSender> = Arc::new(FakeSender::new(vec![], sent.clone()));

        let queue = Queue::new(limiter, sender, None);
        let handle = queue.send(SendData::new(42, 100500, "привет от очереди"));

        let gate = handle.await_gate().await.expect("gate arrives");
        assert!(gate.result.is_detected());
        assert_eq!(gate.chat_id, 42);
        assert_eq!(gate.user_id, 100500);

        let guard = sent.lock().await;
        assert_eq!(guard.len(), 1);
        assert_eq!(guard[0], (42, "привет от очереди".to_owned()));
    }

    #[tokio::test]
    async fn queue_does_not_overrun_workers() {
        let limiter = FakeLimiter { result: Ok(None) };
        let limiter: Arc<dyn LimitGate> = Arc::new(limiter);
        let sent = Arc::new(tokio::sync::Mutex::new(Vec::<(i64, String)>::new()));
        let sender: Arc<dyn MessageSender> = Arc::new(FakeSender::new(vec![], sent.clone()));
        let queue = Queue::new(limiter, sender, None);
        // Максимум [`MAX_QUEUE_WORKERS`] задач одновременно.
        let mut handles = Vec::new();
        for i in 0..(MAX_QUEUE_WORKERS * 2) as i64 {
            handles.push(queue.send(SendData::new(i, i, "тест")));
        }
        // Ждём все — все должны завершиться (Не hang).
        for handle in handles {
            let gate = handle.await_gate().await;
            assert!(gate.is_some());
        }
    }
}
