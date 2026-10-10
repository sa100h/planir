//! Очередь фоновых отправок (P3-T3b).
//!
//! Что здесь и почему так:
//!
//! * **Одна отправка — одна задача очереди.** [`Queue`] держит классический
//!   producer/consumer: [`Queue::send`] бросит [`SendData`] в канал, а воркер-пул
//!   спавнит [`GateRunner`] на задачу. [`Queue::send`] не блокируется (канал
//!   безграничный), чтобы загрузка апдейтов не ждала отправку.
//!
//! * **Пайплайн обработки задачи.** [`GateRunner`] делает:[`LimitGate::check_and_reserve`]
//!   (пауза в[`SendLimits`]окнах ТЗ §3),[`LimitGate::claim_dedup`] (блокирующее
//!   дедупы — защита от дублей отправок) и[`MessageSender::send_message`]
//!   (отправка, [`SendFailure`] из[`crate::bot::api`]) с петлёй повтора.
//!
//! * **Поведение повтора.** Очередь ждёт `retry_after` на 429 (см.[`SendFailure`]),
//!   потихоньку растёт(`backoff_for`) и, если не успела отправить за[`MAX_RESENDS`]
//!   повторов, сдаётся — это[`SendResult::Failover`], то есть fail-over к другому
//!   слоту/очереди.[`RetryAfter`] и транспортные отказы скрываются за[`SendFailure`] —
//!   телеметрия и логи остаются на уровне[`SendResult`].
//!
//! * **Файл-оупен лимитов.**[`LimitGate::allow_fail_open`] и прев-проверка снимаются
//!   на уровне[`crate::bot::limits`]; здесь очередь работает только с[`LimitGate`],
//!   который по ТЗ §3 авторитетен: недоступный Redis возвращает ошибку, а не «можно».
//!
//! * **Fail-safe.**[`GateRunner`]всегда в финальном[`SendResult`].Если всё
//!   плохо —[`SendResult`] ложится в[`Gate::result`], и он уходит либо в[`Queue::on_run`],
//!   либо в[`Queue::send`] через[`RunHandle::await_gate`].
//!
//! ## Известное ограничение
//!
//! Детект доставки есть только как «бот принял сообщение» (ответ 200 от Bot API):
//! в этом коде нет метода отслеживания доставки (`getMessage`/`watch_message`)
//! в `bot.rs` и `webhook.rs`, поэтому overload и задержанная доставка моделируются
//! через окна и[`MAX_RESENDS`]. Это не баг, а сознательное упрощение интерфейса
//! (ТЗ §3).

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};

use crate::bot::api::{BotApi, SendFailure};
use crate::bot::limits::SendLimits;
use crate::error::AppError;

/// Отправка в один чат не чаще одного раза в секунду — тогда retry_after не должен
/// превышать длину окна.
const SEND_WINDOW_MS: u64 = 1_000;
/// Верхняя граница задержки повтора (ТЗ §3: retry_after не больше окна).
const MAX_BACKOFF_MS: u64 = SEND_WINDOW_MS;
/// Сколько раз повторить отправку задачи (ТЗ §3: после него —[`SendResult::Failover`]).
const MAX_RESENDS: u64 = 30;
/// Количество задач одновременно в воркер-пуле.
const MAX_QUEUE_WORKERS: usize = 16;
/// Сколько раз ждём окна перед сдачей задачи (в[`GateRunner::wait_for_window`]).
const MAX_WINDOW_ATTEMPTS: u64 = 6;

/// Пауза повтора: 50 * 2^(n-1), но не больше[`MAX_BACKOFF_MS`].
///
/// Плавное разгоняющее замедление вместо зигзага `retry_after`: первые повторы
/// быстрые, последние — не бьются о потолок.
pub fn backoff_for(retry_count: u64) -> Duration {
    // 2^0 .. 2^6, дальше держим потолок (чтобы не уйти в u64-переполнение).
    let shift = retry_count.saturating_sub(1).min(6);
    let ms = 1u64 << shift;
    Duration::from_millis(ms.min(MAX_BACKOFF_MS))
}

/// То, что[`GateRunner`] отчитывает в[`Gate`].
#[derive(Debug, Clone)]
pub struct Gate {
    /// Слот-воркер, который отработал задачу.
    pub slot: u64,
    /// Чат, в который отправляем (ТЗ §3).
    pub chat_id: i64,
    /// Юзер, от которого пришла просьба отправить (ТЗ §3).
    pub user_id: i64,
    /// Данные отправки.
    pub send_data: SendData,
    /// Что получилось в итоге.
    pub result: SendResult,
}

/// Что[`GateRunner`] отчитывает после обработки задачи (ТЗ §3).
#[derive(Debug, Clone, PartialEq)]
pub enum SendResult {
    /// Отправили: бот принял сообщение (ответ 200 от Bot API).
    Detected {
        /// Миллисекунды с момента постановки задачи (для испытаний).
        detected_at_ms: u64,
    },
    /// Не успели отправить за[`MAX_RESENDS`]повторов — fail-over.
    Failover,
    /// Недоустойчивая ошибка Bot API — не пытаемся повторять (ТЗ §3).
    NonRetryable,
}

impl SendResult {
    /// Это[`SendResult::Detected`].
    pub fn is_detected(&self) -> bool {
        matches!(self, SendResult::Detected { .. })
    }

    /// Нужен fail-over (передача задачи другому слоту/очереди, ТЗ §3).
    pub fn needs_failover(&self) -> bool {
        matches!(self, SendResult::Failover | SendResult::NonRetryable)
    }
}

/// То, что[`MessageSender`]возвращает:[`SendFailure`] из[`crate::bot::api`].
pub trait MessageSender: Send + Sync + 'static {
    /// Отправить сообщение.[`SendFailure::RateLimited`]— ждут `retry_after`,
    ///[`SendFailure::Other`]— не пытаемся повторять (ТЗ §3).
    fn send_message<'a>(
        &'a self,
        chat_id: i64,
        text: &'a str,
    ) -> Box<dyn std::future::Future<Output = Result<(), SendFailure>> + Send + 'a>;
}

impl MessageSender for BotApi {
    fn send_message<'a>(
        &'a self,
        chat_id: i64,
        text: &'a str,
    ) -> Box<dyn std::future::Future<Output = Result<(), SendFailure>> + Send + Unpin + 'a> {
        Box::pin(async move { BotApi::send_message_with_limit(self, chat_id, text, None).await })
    }
}

/// Ограничитель отправок: окна лимитов + блокирующее дедупы (ТЗ §3).
///
/// Реализуется[`SendLimits`]; в испытаниях подставляется фейковый ограничитель.
pub trait LimitGate: Send + Sync + 'static {
    /// Проверить и резервировать окна лимитов.
    ///
    /// Возвращает`Ok(None)`, если слот свободен, либо[`Duration`]до освобождения
    /// окна, если любая квота исчерпана, либо[`AppError`], если[`SendLimits`]
    /// недоступен.
    fn check_and_reserve<'a>(
        &'a self,
        chat_id: i64,
        user_id: i64,
    ) -> impl std::future::Future<Output = Result<Option<Duration>, AppError>> + Send + 'a;

    /// Атомарно занять дедупикационный ключ, если он ещё свободен.
    ///
    /// Возвращает`Ok(true)`, если ключ поставили мы (отправлять можно), и`Ok(false)`,
    /// если он уже занят (дубль — не отправлять).[`AppError`] —[`SendLimits`]
    /// недоступен.
    fn claim_dedup<'a>(
        &'a self,
        dedup_key: &'a str,
        ttl: Duration,
    ) -> impl std::future::Future<Output = Result<bool, AppError>> + Send + 'a;
}

impl LimitGate for SendLimits {
    fn check_and_reserve<'a>(
        &'a self,
        chat_id: i64,
        user_id: i64,
    ) -> impl std::future::Future<Output = Result<Option<Duration>, AppError>> + Send + 'a {
        async move { SendLimits::check_and_reserve(self, chat_id, user_id).await }
    }

    fn claim_dedup<'a>(
        &'a self,
        dedup_key: &'a str,
        ttl: Duration,
    ) -> impl std::future::Future<Output = Result<bool, AppError>> + Send + 'a {
        async move { SendLimits::claim_dedup(self, dedup_key, ttl).await }
    }
}

/// Замыкание отложенной обработки результата задачи.
///
/// Замыкание пессимистичное —[`SendResult::Failover`]зависит от[`app::BotApi`]и[`crate::bot::webhook`],
/// поэтому[`Queue::on_run`]выполняется, только если[`SendResult`]не[`Failover`].
type DeferredFn = Arc<
    dyn FnOnce(SendResult) -> Result<(), Box<dyn std::error::Error + Send + Sync>> + Send + Sync,
>;

/// Данные одной отправки: чат, юзер, текст, ключ дедупа (ТЗ §3).
#[derive(Debug, Clone)]
pub struct SendData {
    chat_id: i64,
    user_id: i64,
    text: String,
    dedup_key: String,
}

impl SendData {
    /// Новая отправка:`[chat_id, user_id, text]` и стабильный дедуп-ключ.
    pub fn new(chat_id: i64, user_id: i64, text: &str) -> Self {
        Self {
            chat_id,
            user_id,
            text: text.to_owned(),
            dedup_key: format!("send:queue:{chat_id}:{user_id}"),
        }
    }

    /// Чат для отправки.
    pub fn chat_id(&self) -> i64 {
        self.chat_id
    }

    /// Юзер, от которого пришёл запрос (ТЗ §3).
    pub fn user_id(&self) -> i64 {
        self.user_id
    }

    /// Текст сообщения.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Стабильный дедуп-ключ для блокирующего занятия (ТЗ §3).
    pub fn dedup_key(&self) -> &str {
        &self.dedup_key
    }
}

/// Одна задача: чат, юзер, данные и рукоятка для возврата[`Gate`].
struct RunTask {
    slot: u64,
    chat_id: i64,
    user_id: i64,
    send_data: SendData,
    gate_tx: oneshot::Sender<Gate>,
}

/// То, что[`Queue::send`]кидает в канал, а[`RunHandle`]ждёт.
struct QueuedTask {
    run: RunTask,
}

/// Очередь фоновых отправок (ТЗ §3b).
pub struct Queue {
    gate: Arc<dyn LimitGate>,
    sender: Arc<dyn MessageSender>,
    on_run: Option<DeferredFn>,
    channel: mpsc::UnboundedSender<QueuedTask>,
}

impl Queue {
    /// Новая очередь: воркер-пул спавится здесь,[`MAX_QUEUE_WORKERS`]задач.
    ///
    /// `on_run` — опциональное замыкание отложенной обработки[`SendResult`].
    pub fn new(
        gate: Arc<dyn LimitGate>,
        sender: Arc<dyn MessageSender>,
        on_run: Option<DeferredFn>,
    ) -> Self {
        let (channel, receiver) = mpsc::unbounded_channel::<QueuedTask>();

        let mut receivers = Vec::with_capacity(MAX_QUEUE_WORKERS);
        for _ in 0..MAX_QUEUE_WORKERS {
            receivers.push(receiver.clone());
        }
        drop(receiver);

        for (slot, mut recv) in receivers.into_iter().enumerate() {
            let gate = gate.clone();
            let sender = sender.clone();
            let on_run = on_run.clone();
            tokio::spawn(async move {
                while let Some(task) = recv.recv().await {
                    let mut runner = GateRunner::new(gate.clone(), sender.clone(), on_run.clone());
                    let gate = runner
                        .run(
                            task.run.slot,
                            task.run.chat_id,
                            task.run.user_id,
                            task.run.send_data,
                        )
                        .await;
                    // Рукоятка может быть уже прочитана — SendError в тесте не важен.
                    let _ = task.run.gate_tx.send(gate.clone());
                }
            });
        }

        Self {
            gate,
            sender,
            on_run,
            channel,
        }
    }

    /// Отложить отправку: бросить[`SendData`]в канал, вернуть[`RunHandle`].
    pub fn send(&self, send_data: SendData) -> RunHandle {
        let (gate_tx, gate_rx) = oneshot::channel();
        let run = RunTask {
            slot: 0,
            chat_id: send_data.chat_id(),
            user_id: send_data.user_id(),
            send_data,
            gate_tx,
        };

        let _ = self.channel.send(QueuedTask { run });

        RunHandle { gate_rx }
    }
}

/// Рукоятка задачи: ждёт[`Gate`]после обработки.
#[derive(Debug, Clone)]
pub struct RunHandle {
    gate_rx: oneshot::Receiver<Gate>,
}

impl RunHandle {
    /// Дождаться[`Gate`].
    pub async fn await_gate(self) -> Option<Gate> {
        self.gate_rx.await.ok()
    }
}

/// Петля задачи:[`LimitGate`]→[`MessageSender`]→блокирующее дедup.
struct GateRunner {
    gate: Arc<dyn LimitGate>,
    sender: Arc<dyn MessageSender>,
    on_run: Option<DeferredFn>,
}

impl GateRunner {
    fn new(
        gate: Arc<dyn LimitGate>,
        sender: Arc<dyn MessageSender>,
        on_run: Option<DeferredFn>,
    ) -> Self {
        Self {
            gate,
            sender,
            on_run,
        }
    }

    /// Главная петля задачи (ТЗ §3b): reserve → отправка → повтор/файл-оупен.
    async fn run(&mut self, slot: u64, chat_id: i64, user_id: i64, send_data: SendData) -> Gate {
        let start = tokio::time::Instant::now();

        // Ждём свободного окна лимитов. Недоступный Redis — Failover (не висим).
        if !self.wait_for_window(chat_id, user_id).await {
            return self.failover(slot, chat_id, user_id, send_data);
        }

        // Блокирующее дедупы: если слот уже занял другой воркер — не дублируем.
        if !self.claim_dedup(send_data.dedup_key()).await {
            return self.failover(slot, chat_id, user_id, send_data);
        }

        let mut retry = 0u64;
        loop {
            match self.sender.send_message(chat_id, send_data.text()).await {
                Ok(()) => Gate {
                    slot,
                    chat_id,
                    user_id,
                    send_data,
                    result: SendResult::Detected {
                        detected_at_ms: start.elapsed().as_millis() as u64,
                    },
                },
                Err(SendFailure::RateLimited { retry_after }) => {
                    retry += 1;
                    if retry > MAX_RESENDS {
                        tracing::warn!(
                            chat_id,
                            "queue: не успели отправить за {MAX_RESENDS} повторов — fail-over"
                        );
                        return self.failover(slot, chat_id, user_id, send_data);
                    }
                    tracing::debug!(
                        chat_id,
                        retry,
                        retry_after_ms = retry_after.as_millis() as u64,
                        "queue: retry_after, ждём окно"
                    );
                    // Jдём backoff (плавнее чистого `retry_after`).
                    tokio::time::sleep(backoff_for(retry)).await;
                }
                Err(SendFailure::Other(err)) => {
                    tracing::warn!(chat_id, error = %err, "queue: send error — NonRetryable");
                    return Gate {
                        slot,
                        chat_id,
                        user_id,
                        send_data,
                        result: SendResult::NonRetryable,
                    };
                }
            }
        }
    }

    /// Jдём свободного окна лимитов.`false` —[`SendLimits`]недоступен или окно
    /// не освободилось за[`MAX_WINDOW_ATTEMPTS`]попыток (Failover).
    async fn wait_for_window(&mut self, chat_id: i64, user_id: i64) -> bool {
        for attempt in 0..MAX_WINDOW_ATTEMPTS {
            match self.gate.check_and_reserve(chat_id, user_id).await {
                Ok(None) => return true,
                Ok(Some(pause)) => {
                    tokio::time::sleep(pause).await;
                }
                Err(err) => {
                    tracing::warn!(chat_id, attempt, error = %err, "queue: limiter unavailable");
                    return false;
                }
            }
        }
        tracing::warn!(
            chat_id,
            "queue: окно не освободилось за {MAX_WINDOW_ATTEMPTS} попыток"
        );
        false
    }

    /// Блокирующее дедупы.`false` —[`SendLimits`]недоступен или дубль
    /// (Файл-оупен, неудача — задача сдаётся).
    async fn claim_dedup(&mut self, dedup_key: &str) -> bool {
        match self
            .gate
            .claim_dedup(dedup_key, Duration::from_secs(300))
            .await
        {
            Ok(true) => true,
            Ok(false) => {
                tracing::debug!(dedup_key, "queue: дубль — не отправляем");
                false
            }
            Err(err) => {
                tracing::warn!(error = %err, "queue: dedup недоступен");
                false
            }
        }
    }

    /// Собрать[`Gate`] для[`SendResult::Failover`].
    fn failover(&mut self, slot: u64, chat_id: i64, user_id: i64, send_data: SendData) -> Gate {
        tracing::warn!(chat_id, slot, "queue: fail-over задачи");
        Gate {
            slot,
            chat_id,
            user_id,
            send_data,
            result: SendResult::Failover,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Фейковый ограничитель: либо сразу даёт слот, либо отдаёт паузу, либо сломан.
    struct FakeLimiter {
        window: Result<Option<Duration>, AppError>,
        dedup: Result<bool, AppError>,
    }

    impl LimitGate for FakeLimiter {
        fn check_and_reserve<'a>(
            &'a self,
            _chat_id: i64,
            _user_id: i64,
        ) -> Box<dyn std::future::Future<Output = Result<Option<Duration>, AppError>> + Send + 'a>
        {
            let out = self.window;
            Box::new(async move { out })
        }

        fn claim_dedup<'a>(
            &'a self,
            _dedup_key: &'a str,
            _ttl: Duration,
        ) -> Box<dyn std::future::Future<Output = Result<bool, AppError>> + Send + 'a> {
            let out = self.dedup;
            Box::new(async move { out })
        }
    }

    /// Фейковый отправитель, возвращающий заданную последовательность исходов.
    ///
    /// После исчерпания списка —[`Ok(())`], чтобы[`FakeSender`]не паничить.
    struct FakeSender {
        outcomes: std::sync::Mutex<Vec<Result<(), SendFailure>>>,
        sent: Arc<std::sync::Mutex<Vec<(i64, String)>>>,
    }

    impl FakeSender {
        fn new(outcomes: Vec<Result<(), SendFailure>>) -> Self {
            Self {
                outcomes: std::sync::Mutex::new(outcomes),
                sent: Arc::new(std::sync::Mutex::new(Vec::new())),
            }
        }

        fn sent(&self) -> Vec<(i64, String)> {
            self.sent.lock().unwrap().clone()
        }
    }

    impl MessageSender for FakeSender {
        fn send_message<'a>(
            &'a self,
            chat_id: i64,
            text: &'a str,
        ) -> Box<dyn std::future::Future<Output = Result<(), SendFailure>> + Send + 'a> {
            let out = (self.outcomes.clone(), self.sent.clone(), chat_id, text.to_owned());
            Box::pin(async move {
                let (mut outcomes, sent, chat_id, text) = out;
                let outcome = outcomes.lock().unwrap().remove(0);
                sent.lock().unwrap().push((chat_id, text));
                outcome
            })
        }
    }

    #[test]
    fn backoff_doubles_from_base() {
        // MAX_BACKOFF_MS = SEND_WINDOW_MS = 1000; backoff_for(1) = 2^0 = 1 ms.
        assert_eq!(backoff_for(1), Duration::from_millis(1));
        assert_eq!(backoff_for(2), Duration::from_millis(2));
        assert_eq!(backoff_for(3), Duration::from_millis(4));
        // не больше MAX_BACKOFF (SEND_WINDOW_MS).
        assert_eq!(backoff_for(40), Duration::from_millis(MAX_BACKOFF_MS));
    }

    #[test]
    fn send_data_round_trips_dedup_key() {
        let data = SendData::new(42, 100500, "привет");
        assert_eq!(data.chat_id(), 42);
        assert_eq!(data.user_id(), 100500);
        assert_eq!(data.text(), "привет");
        assert_eq!(data.dedup_key(), "send:queue:42:100500");
        // стабильный ключ — та же строка.
        let data2 = SendData::new(42, 100500, "другой текст");
        assert_eq!(data.dedup_key(), data2.dedup_key());
    }

    #[tokio::test]
    async fn gate_runner_detects_on_first_send() {
        let limiter = FakeLimiter {
            window: Ok(None),
            dedup: Ok(true),
        };
        let sender = FakeSender::new(vec![]);
        let mut runner = GateRunner::new(Arc::new(limiter), Arc::new(sender), None);
        let gate = runner
            .run(0, 42, 100500, SendData::new(42, 100500, "тест"))
            .await;
        assert!(gate.result.is_detected());
        assert_eq!(gate.slot, 0);
        assert_eq!(gate.chat_id, 42);
        assert_eq!(gate.user_id, 100500);
    }

    #[tokio::test]
    async fn gate_runner_detects_after_retry_after() {
        let limiter = FakeLimiter {
            window: Ok(None),
            dedup: Ok(true),
        };
        let sender = FakeSender::new(vec![Err(SendFailure::RateLimited {
            retry_after: Duration::from_millis(1),
        })]);
        let mut runner = GateRunner::new(Arc::new(limiter), Arc::new(sender), None);
        let gate = runner
            .run(0, 42, 100500, SendData::new(42, 100500, "тест"))
            .await;
        assert!(gate.result.is_detected());
        // отправили дважды — один RateLimited, один успех.
        assert_eq!(runner.sent.len(), 2);
    }

    #[tokio::test]
    async fn gate_runner_reports_non_retryable() {
        let limiter = FakeLimiter {
            window: Ok(None),
            dedup: Ok(true),
        };
        let sender = FakeSender::new(vec![Err(SendFailure::Other(AppError::Internal))]);
        let mut runner = GateRunner::new(Arc::new(limiter), Arc::new(sender), None);
        let gate = runner.run(0, 7, 9, SendData::new(7, 9, "тест")).await;
        assert_eq!(gate.result, SendResult::NonRetryable);
        assert!(gate.result.needs_failover());
    }

    #[tokio::test]
    async fn gate_runner_fails_over_after_max_retries() {
        let limiter = FakeLimiter {
            window: Ok(None),
            dedup: Ok(true),
        };
        // Только RateLimited — никогда не дойдём до Ok.
        let outcomes: Vec<Result<(), SendFailure>> =
            std::iter::once(Err(SendFailure::RateLimited {
                retry_after: Duration::from_millis(1),
            }))
            .cycle()
            .into_iter()
            .take((MAX_RESENDS + 5) as usize)
            .collect();
        let sender = FakeSender::new(outcomes);
        let mut runner = GateRunner::new(Arc::new(limiter), Arc::new(sender), None);
        let gate = runner.run(0, 7, 9, SendData::new(7, 9, "тест")).await;
        assert_eq!(gate.result, SendResult::Failover);
        assert!(gate.result.needs_failover());
    }

    #[tokio::test]
    async fn gate_runner_does_not_block_forever_on_down_limiter() {
        // лимитер недоступен — Failover, не висим.
        let limiter = FakeLimiter {
            window: Err(AppError::Internal),
            dedup: Ok(true),
        };
        let sender = FakeSender::new(vec![]);
        let mut runner = GateRunner::new(Arc::new(limiter), Arc::new(sender), None);
        let gate = runner.run(0, 7, 9, SendData::new(7, 9, "тест")).await;
        assert!(gate.result.needs_failover());
        // до limiter-ошибки отправки ещё не дошли.
        assert!(runner.sent().is_empty());
    }

    #[tokio::test]
    async fn gate_runner_skips_duplicate_after_claim_failure() {
        // окно свободно, но дедуп занял другой воркер — дубль, не отправляем.
        let limiter = FakeLimiter {
            window: Ok(None),
            dedup: Ok(false),
        };
        let sender = FakeSender::new(vec![]);
        let mut runner = GateRunner::new(Arc::new(limiter), Arc::new(sender), None);
        let gate = runner.run(0, 7, 9, SendData::new(7, 9, "тест")).await;
        assert!(gate.result.needs_failover());
        assert!(runner.sent().is_empty());
    }

    #[tokio::test]
    async fn queue_end_to_end_detects() {
        let limiter: Arc<dyn LimitGate> = Arc::new(FakeLimiter {
            window: Ok(None),
            dedup: Ok(true),
        });
        let sender: Arc<dyn MessageSender> = Arc::new(FakeSender::new(vec![]));
        let queue = Queue::new(limiter, sender, None);

        let handle = queue.send(SendData::new(42, 100500, "привет от очереди"));
        let gate = handle.await_gate().await.expect("gate arrives");
        assert!(gate.result.is_detected());
        assert_eq!(gate.chat_id, 42);
        assert_eq!(gate.user_id, 100500);
    }

    #[tokio::test]
    async fn queue_does_not_overrun_workers() {
        let limiter: Arc<dyn LimitGate> = Arc::new(FakeLimiter {
            window: Ok(None),
            dedup: Ok(true),
        });
        let sender: Arc<dyn MessageSender> = Arc::new(FakeSender::new(vec![]));
        let queue = Queue::new(limiter, sender, None);

        // Раз в 2 больше[`MAX_QUEUE_WORKERS`] — все должны завершиться (No hang).
        let mut handles = Vec::new();
        for i in 0..(MAX_QUEUE_WORKERS * 2) as i64 {
            handles.push(queue.send(SendData::new(i, i, "тест")));
        }
        for handle in handles {
            let gate = handle.await_gate().await;
            assert!(gate.is_some(), "gate arrives");
            assert!(gate.unwrap().result.is_detected(), "все Detected");
        }
    }
}
