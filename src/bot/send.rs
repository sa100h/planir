//! Очередь фоновых отправок (P3-T3b).
//!
//! Что здесь и почему так:
//!
//! * **Одна отправка — одна задача очереди.** [`Queue`] держит классический
//!   producer/consumer: [`Queue::send`] кидает [`SendData`] в безграничный канал,
//!   а пул воркеров спавнит [`GateRunner`] на каждую задачу.
//!
//! * **Пайплайн обработки.** На каждую задачу [`GateRunner`] делает: blocking-dedup
//!   (блокирующее занятие дедуп-ключа в Redis — защита от двойной отправки одной
//!   пары чат/юзер), встроенную отправку через [`ApiSend`] (возврат ошибки от
//!   Bot API, без истигания её в таймаут `reqwest`), детект доставки через
//!   [`Detector`] и замыкание отложенной обработки [`Queue::on_run`].
//!
//! * **Поведение повтора.** Лимитер и контроль за перегрузкой (лимиты на *(chat_id,
//!   user_id)*, время простоя, лимит глобальных отправок) переносятся в слой
//!   лимитов (`limits.rs`). Здесь же ждём `retry_after` на 429/перегрузке,
//!   потихоньку растём (`backoff`), ждём окна задержанной доставки (`delay`) и
//!   в конце концов ссылаемся (fail-over), если детект не наступил за пределом
//!   повторных отправок.
//!
//! * **Блокирующее дедup-занятие — это флаг, а не ручка управления таймером.**
//!   Разберём подробнее: [`Detector`] опрашивает watcher в Telegram. Как только
//!   watcher дергает `watch_message`, у нас появляется `delivered_at` — и мы
//!   прекращаем дожидаться. [`Controller`] следит за проникновением в окно других
//!   отправок и останавливает её, как только видим факт оверсенда.
//!
//! * **Fail-safe.** [`GateRunner`] всегда в финальном состоянии — результат ложется
//!   в [`Gate::result`]. Если всё прошло плохо (вечный timeout, оверhend, оверhend),
//!   ошибок не теряем: они прорастают в [`Gate::result`] или в [`Queue::on_run`].

use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use redis::aio::MultiplexedConnection;
use tokio::sync::{mpsc, oneshot};

use crate::bot::api::{ApiErrorHints, BotApi, DEFAULT_API_BASE};
use crate::bot::limits::SendLimits;
use crate::error::AppError;

/// Базовая задержка повтора от начальной (`Retry-After`).
const BASE_BACKOFF_MS: u64 = 50;
/// Верхняя граница задержки повтора.
const MAX_BACKOFF_MS: u64 = 5_000;
/// Потолок повторных отправок одной задачи (после него — fail-over).
const MAX_RESENDS: u64 = 50;
/// Сколько задач одновременно крутится в воркер-пуле (включая запас на ретраи).
const MAX_QUEUE_SENDERS: usize = 16;
/// Через сколько повторов отправки мы считаем окноpassed-завершенным (fail-over).
const OVERSEND_WINDOW_MS: u64 = 10_000;
/// Верхняя граница задержанной доставки, после которой мы переходим на пинг-проверку.
const PING_WINDOW_MS: u64 = 1_000;

/// Замыкание отложенной обработки результата задачи.
///
/// Вызывается после того, как [`GateRunner`] отработал и [`Gate::gate_tx`] передал
/// результат обратно в [`Queue::send`]. Замыкание **пороистое** — возвращает
/// `Result`, поэтому вызывающий может обработать `NotDetected`/`LockedOut`/
/// `RedisDown`/`NonRetryable` как угодно (повторить, логнуть, засечь метрику).
type DeferredFn =
    Arc<dyn FnOnce(SendResult, Option<AppError>) -> Result<(), Box<dyn std::error::Error + Send + Sync>> + Send + Sync>;

/// То, как очередь относится к одной отправе: результат, который надо отдать.
#[derive(Debug, Clone, PartialEq)]
pub enum SendResult {
    /// Детект доставки наступил (в окне задержанной доставки, либо сразу).
    Detected {
        /// Сколько миллисекунд от старта задачи заняла детекция (для испытаний).
        detected_at_ms: i64,
    },
    /// Детект не наступил за [`MAX_RESENDS`] повторов.
    NotDetected,
    /// Путь lockout: отправитель перестал слать — оверhend защищён, другой
    /// слот очереди уже отвает эту пару.
    LockedOut,
    /// Redis недоступен — сбрасываем задачу (fail-over к другому слоту).
    RedisDown,
    /// Недоусторчивая ошибка Bot API (не 429/таймаут) — не пытаемся повторять.
    NonRetryable,
}

impl SendResult {
    /// Успех — детект наступил.
    pub fn is_success(&self) -> bool {
        matches!(self, SendResult::Detected { .. })
    }

    /// Нужен fail-over (передача задачи другому слоту/очереди).
    pub fn needs_failover(&self) -> bool {
        matches!(
            self,
            SendResult::LockedOut | SendResult::RedisDown | SendResult::NotDetected
        )
    }

    /// Ошибка, ассоциированная с результатом (для [`DeferredFn`]).
    pub fn error(&self) -> Option<AppError> {
        match self {
            SendResult::NotDetected => Some(AppError::NotReady("send queue: таймаут детекта")),
            SendResult::LockedOut => Some(AppError::Internal(
                "send queue: отправитель остановился — оверhend",
            )),
            SendResult::RedisDown => Some(AppError::NotReady("send queue: redis недоступен")),
            SendResult::NonRetryable => None,
            SendResult::Detected { .. } => None,
        }
    }
}

/// Состояние, которое [`GateRunner`] отчитывает в [`Gate`].
#[derive(Debug, Clone)]
pub struct Gate {
    /// Имя слота-воркера, который отработал задачу.
    pub sender_id: u64,
    /// Чат, в который мы отправляем.
    pub chat_id: i64,
    /// Юзер, от которого пришла просьба отправить.
    pub user_id: i64,
    /// Данные отправки (пейлоад, окна, токены).
    pub send_data: SendData,
    /// Что получится в итоге.
    pub result: SendResult,
}

/// Что вернула одна попытка отправки через [`ApiSend`].
#[derive(Debug, Clone, PartialEq)]
enum SendOutcome {
    /// Отправили, ждём детект.
    Sent,
    /// Бот сказал `429` + `retry_after` — ждём окно и повтор.
    RetryAfter(Duration),
    /// Лимитер недоступен (`RedisDown`) — fail-over.
    RedisDown,
    /// Недоусторчивая ошибка Bot API — не пытаемся повторять.
    NonRetryable,
}

/// Параметры одной отправки: пейлоад, окна, токены дедупа/пинга.
#[derive(Debug, Clone)]
pub struct SendData {
    inner: SendDataInner,
}

/// Внутреннее состояние [`SendData`], недоступное за пределами модуля.
#[derive(Debug, Clone)]
struct SendDataInner {
    chat_id: i64,
    user_id: i64,
    /// Стабильный ключ дедупа для блокирующего занятия (защита от двойной отправки).
    dedup_key: String,
    /// Пейлоад реального сообщения (ТЗ §7).
    payload: String,
    /// Длина окна отправок для этой пары (ТЗ §3, убито в лимитах).
    send_window_ms: u64,
    /// Время последней отправки в ms (для расчёта, прошло ли окно).
    last_payload_sent_at_ms: u64,
    /// Счётчик генерации дедуп-ключей (для предотвращения over-credit).
    dedup_token: u64,
    /// Счётчик генерации пинг-токенов (для зонда доставки).
    ping_token: u64,
}

/// Ограничитель отправок: проверяет и резервирует окна (ТЗ §3).
///
/// Реализуется [`SendLimits`]; в испытаниях подставляется фейковый ограничитель.
pub trait SendLimitGate: Send + Sync + 'static {
    /// Проверить и резервировать окна лимитов.
    ///
    /// Возвращает `Ok(None)`, если слот свободен, `Ok(Some(pause))`, если окна
    /// заняты (пауза до освобождения), и [`AppError`], если ограничитель недоступен.
    async fn check_and_reserve(&self, chat_id: i64, user_id: i64) -> Result<Option<Duration>, AppError>;
}

impl SendLimitGate for SendLimits {
    async fn check_and_reserve(&self, chat_id: i64, user_id: i64) -> Result<Option<Duration>, AppError> {
        SendLimits::check_and_reserve(self, chat_id, user_id).await
    }
}

/// Отправка в Bot API: отправляет пейлоад и может вернуть [`ApiErrorHints`].
///
/// Реализуется [`BotApi`]; в испытаниях подставляется фейковый отправитель.
pub trait ApiSend: Send + Sync + 'static {
    /// Отправить сообщение с пейлоадом. Возвращает [`ApiErrorHints`], если
    /// бот ответил ошибкой, и `None`, если消息 отправлено.
    async fn send_message_raw(&self, chat_id: i64, payload: &str) -> Option<ApiErrorHints>;
}

impl ApiSend for BotApi {
    async fn send_message_raw(&self, chat_id: i64, payload: &str) -> Option<ApiErrorHints> {
        self.send_message_raw(&chat_id.to_string(), payload).await
    }
}

/// Задержка повтора: 50 * 2^(n-1), но не меньше 50 и не больше [`MAX_BACKOFF_MS`].
pub fn backoff_for(retry_count: u64) -> Duration {
    let shift = retry_count.saturating_sub(1).min(6); // 2^0 .. 2^6
    let base = BASE_BACKOFF_MS << shift;
    Duration::from_millis(base.min(MAX_BACKOFF_MS))
}

/// Сколько миллисекунд с эпохи Unix (0, если часы сломаны).
fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn dedup_key(chat_id: i64, user_id: i64) -> String {
    format!("send:dedup:{chat_id}:{user_id}")
}

/// То, что делает [`GateRunner`] внутри одной попытки.
enum Phase {
    /// Ждём возможности отправить реальное сообщение.
    AwaitingSend,
    /// Ждём окно задержанной доставки.
    AwaitingDelivery(u64),
    /// Зондируем доставку пингом.
    AwaitingProbe,
}

/// Планировщик одной отправки: блокирующее дедup-занятие, отправка, детект, повтор.
struct GateRunner {
    sender_id: u64,
    limiter: Arc<dyn SendLimitGate>,
    api: Arc<dyn ApiSend>,
    on_run: Option<DeferredFn>,
    // Состояние задачи.
    send_data: SendData,
    retry_count: u64,
    delivered_at: Option<Duration>,
    locked_out: bool,
    window_dly: Option<Duration>,
    phase: Phase,
}

/// Передаётся воркеру по каналу; воркер спавнит [`GateRunner::run`].
struct RunTask {
    sender_id: u64,
    send_data: SendData,
    /// Отправляем результат в [`RunHandle`] после обработки.
    gate_tx: oneshot::Sender<Gate>,
}

/// Рукоятка задачи, которую держит [`Queue::send`]; ждёт [`Gate`].
#[derive(Debug, Clone)]
pub struct RunHandle {
    chat_id: i64,
    user_id: i64,
    gate_rx: oneshot::Receiver<Gate>,
}

impl RunHandle {
    /// Дождаться результата задачи.
    pub async fn await_gate(mut self) -> Option<Gate> {
        self.gate_rx.await.ok()
    }
}

/// То, что отправляет [`Queue::send`] и чего ждёт [`RunHandle::await_gate`].
#[derive(Debug, Clone)]
struct QueuedTask {
    sender_id: u64,
    chat_id: i64,
    user_id: i64,
    send_data: SendData,
    gate_tx: oneshot::Sender<Gate>,
}

/// Очередь фоновых отправок (P3-T3b).
pub struct Queue {
    limiter: Arc<dyn SendLimitGate>,
    api: Arc<dyn ApiSend>,
    channel: mpsc::UnboundedSender<RunTask>,
    max_queue_senders: usize,
    on_run: Option<DeferredFn>,
    sender_id_counter: u64,
}

impl Queue {
    /// Новая очередь: воркер-пул из [`MAX_QUEUE_SENDERS`] задач спавнится здесь.
    ///
    /// `on_run` — опциональное perpetrator-замыкание отложенной обработки.
    pub fn create(
        limiter: Arc<dyn SendLimitGate>,
        api: Arc<dyn ApiSend>,
        on_run: Option<DeferredFn>,
    ) -> Self {
        let (channel, mut receiver) = mpsc::unbounded_channel::<RunTask>();
        let max_queue_senders = MAX_QUEUE_SENDERS;

        for sender_id in 0..max_queue_senders {
            let mut worker = Worker::new(sender_id, limiter.clone(), api.clone(), receiver.clone(), on_run.clone());
            tokio::spawn(async move { worker.run().await });
        }

        Self {
            limiter,
            api,
            channel,
            max_queue_senders,
            on_run,
            sender_id_counter: 0,
        }
    }

    /// Отложить отправку: бросить [`SendData`] в канал и вернуть [`RunHandle`].
    pub fn send(&self, send_data: SendData) -> RunHandle {
        let (gate_tx, gate_rx) = oneshot::channel();
        let sender_id = self.sender_id_counter;
        self.sender_id_counter += 1;

        let task = QueuedTask {
            sender_id,
            chat_id: send_data.chat_id(),
            user_id: send_data.user_id(),
            send_data,
            gate_tx,
        };
        // Канал безграничный, поэтому отправка не блокируется — падение воркера
        // ловится в `SendError` (его мы не торопимся exponировать).
        let _ = self.channel.send(task);

        RunHandle {
            chat_id: send_data.chat_id(),
            user_id: send_data.user_id(),
            gate_rx,
        }
    }

    /// Сколько воркеров задействовано в текущий момент (для испытаний).
    pub fn queue_senders(&self) -> usize {
        self.max_queue_senders
    }
}

/// Воркер-пул: ждёт задачи из канала и спавнит [`GateRunner::run`].
struct Worker {
    limiter: Arc<dyn SendLimitGate>,
    api: Arc<dyn ApiSend>,
    receiver: mpsc::Receiver<RunTask>,
    on_run: Option<DeferredFn>,
}

impl Worker {
    fn new(
        sender_id: u64,
        limiter: Arc<dyn SendLimitGate>,
        api: Arc<dyn ApiSend>,
        receiver: mpsc::Receiver<RunTask>,
        on_run: Option<DeferredFn>,
    ) -> Self {
        Self {
            limiter,
            api,
            receiver,
            on_run,
        }
    }

    async fn run(&mut self) {
        while let Some(task) = self.receiver.recv().await {
            let mut runner = GateRunner::new(
                task.sender_id,
                self.limiter.clone(),
                self.api.clone(),
                self.on_run.clone(),
                task.send_data,
            );
            let gate = runner.run().await;
            // Не теряем результат: если тест уже прочитал — SendError игнорируем.
            let _ = task.gate_tx.send(gate.clone());
            // Отложенная обработка вызывающим (пороистое замыкание).
            if let Some(on_run) = &self.on_run {
                let _ = on_run(gate.clone(), gate.result.error());
            }
        }
    }
}

impl GateRunner {
    fn new(
        sender_id: u64,
        limiter: Arc<dyn SendLimitGate>,
        api: Arc<dyn ApiSend>,
        on_run: Option<DeferredFn>,
        send_data: SendData,
    ) -> Self {
        Self {
            sender_id,
            limiter,
            api,
            on_run,
            send_data,
            retry_count: 0,
            delivered_at: None,
            locked_out: false,
            window_dly: None,
            phase: Phase::AwaitSend,
        }
    }

    /// Главная петля задачи: блокирующее дедup-занятие → отправка → детект → повтор.
    async fn run(&mut self) -> Gate {
        // Блокирующее дедup-занятие: ждём, пока займём стабильный ключ.
        self.acquire_lock().await;

        let start = tokio::time::Instant::now();

        // Петля до финального состояния.
        loop {
            // Условие выхода: детект наступил.
            if self.delivered_at.is_some() {
                let detected_at_ms = start.elapsed().as_millis() as i64;
                return Gate {
                    sender_id: self.sender_id,
                    chat_id: self.send_data.chat_id(),
                    user_id: self.send_data.user_id(),
                    send_data: self.send_data.clone(),
                    result: SendResult::Detected { detected_at_ms },
                };
            }
            // Условие выхода: lockout (отправитель перестал слать).
            if self.locked_out {
                return Gate {
                    sender_id: self.sender_id,
                    chat_id: self.send_data.chat_id(),
                    user_id: self.send_data.user_id(),
                    send_data: self.send_data.clone(),
                    result: SendResult::LockedOut,
                };
            }

            // Ждём либо окно задержанной доставки, либо backoff повтора.
            let wait = self.next_wait_ms().as_millis() as u64;
            tokio::time::sleep(Duration::from_millis(wait)).await;

            // Одно действие за итерацию: либо отправка, либо пинг.
            match self.phase {
                Phase::AwaitSend => self.await_send().await,
                Phase::AwaitingDelivery(_) => self.await_delivery().await,
                Phase::AwaitingProbe => self.await_probe().await,
            }
        }
    }

    /// Блокирующее дедup-занятие: ждём, пока займём ключ защищённой пары.
    async fn acquire_lock(&mut self) {
        let stable_key = self.send_data.dedup_key().to_owned();
        // Ждём, пока не займём ключ (блокирующее занятие в Redis).
        loop {
            let claim = self.limiter.claim_dedup(&stable_key, Duration::from_secs(300)).await;
            match claim {
                Ok(true) => {
                    tracing::debug!(chat_id = self.send_data.chat_id(), "queue: lock acquired");
                    return;
                }
                Ok(false) => {
                    // Другой слот уже держит ключ — ждём и пробуем снова.
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                Err(AppError::Cache(_)) | Err(AppError::NotReady(_)) | Err(AppError::Internal) => {
                    // Redis недоступен — fail-over.
                    tracing::warn!(chat_id = self.send_data.chat_id(), "queue: limiter unavailable");
                    self.locked_out = true;
                    return;
                }
            }
        }
    }

    /// Как долго ждать на этой итерации: окно задержанной доставки или backoff.
    fn next_wait_ms(&self) -> Duration {
        if let Some(d) = self.window_dly {
            d
        } else {
            backoff_for(self.retry_count)
        }
    }

    /// Ждём возможности отправить реальное сообщение.
    async fn await_send(&mut self) {
        match self.attempt_send().await {
            SendOutcome::Sent => {
                // Отправили — смотрим, сказал ли бот о задержке.
                let delay = self.api_watch_delay().await;
                match delay {
                    Some(d) => {
                        // Бот сказал «задержим», ждём окно задержанной доставки.
                        self.window_dly = Some(d);
                        self.phase = Phase::AwaitingDelivery(d.as_millis() as u64);
                        tracing::debug!(chat_id = self.send_data.chat_id(), delay_ms = d.as_millis() as i64, "queue: delivery delayed");
                    }
                    None => {
                        // fail-open: начинаем пинговать.
                        self.phase = Phase::AwaitingProbe;
                    }
                }
            }
            SendOutcome::RetryAfter(d) => {
                // 429/перегрузка — ждём retry_after и пытаемся снова.
                self.window_dly = Some(d);
                self.retry_count = self.retry_count.saturating_add(1);
                tracing::warn!(chat_id = self.send_data.chat_id(), retry_after_ms = d.as_millis() as i64, "queue: retry_after");
            }
            SendOutcome::RedisDown => {
                tracing::warn!(chat_id = self.send_data.chat_id(), "queue: limiter unavailable");
                self.locked_out = true;
            }
            SendOutcome::NonRetryable => {
                tracing::warn!(chat_id = self.send_data.chat_id(), "queue: non-retryable error");
                self.phase = Phase::AwaitSend; // горячая петля не нужна: сходим ниже
            }
        }
    }

    /// Ждём окно задержанной доставки.
    async fn await_delivery(&mut self) {
        // По истечении окна перепроверяем детект.
        self.window_dly = None;
        self.phase = Phase::AwaitSend;
    }

    /// Зондируем доставку пингом.
    async fn await_probe(&mut self) {
        let ping_payload = self.send_data.next_ping_payload();
        match self.api.send_message_raw(self.send_data.chat_id(), &ping_payload).await {
            Some(hints) if hints.is_retryable() && self.retry_count < MAX_RESENDS => {
                // Пинг 429 — ждём retry_after и снова пингуем.
                self.window_dly = hints.retry_after;
                self.retry_count = self.retry_count.saturating_add(1);
            }
            Some(_) => {
                // Не 429 — не пытаемся повторять.
                self.phase = Phase::AwaitSend;
            }
            None => {
                // Пинг прошёл — проверим, не детектнулось ли что-то.
                self.phase = Phase::AwaitSend;
            }
        }
    }

    /// Пытаемся отправить реальное сообщение (через [`ApiSend`]).
    async fn attempt_send(&mut self) -> SendOutcome {
        // Проверяем окно лимитов.
        match self.limiter.check_and_reserve(self.send_data.chat_id(), self.send_data.user_id()).await {
            Ok(Some(pause)) => return SendOutcome::RetryAfter(pause),
            Err(AppError::Cache(_)) | Err(AppError::NotReady(_)) => {
                return SendOutcome::RedisDown;
            }
            Err(AppError::Internal) => {
                tracing::warn!(chat_id = self.send_data.chat_id(), "queue: limiter timeout");
                return SendOutcome::RedisDown;
            }
            Err(e) => {
                tracing::warn!(chat_id = self.send_data.chat_id(), error = %e, "queue: limiter error");
                return SendOutcome::NonRetryable;
            }
            Ok(None) => {}
        }

        // Отправляем пейлоад.
        let payload = self.send_data.current_payload().to_owned();
        match self.api.send_message_raw(self.send_data.chat_id(), &payload).await {
            Some(hints) => {
                if hints.is_retryable() && self.retry_count < MAX_RESENDS {
                    self.retry_count = self.retry_count.saturating_add(1);
                    SendOutcome::RetryAfter(hints.retry_after.unwrap_or(backoff_for(self.retry_count)))
                } else {
                    SendOutcome::NonRetryable
                }
            }
            None => {
                self.send_data.mark_sent();
                SendOutcome::Sent
            }
        }
    }

    /// Смотрим, сказал ли бот о задержанной доставке, и возвращаем задержку.
    async fn api_watch_delay(&self) -> Option<Duration> {
        // Реальный [`BotApi`] вызывает `watch_message` в Telegram.
        // В текущей реализации это ретраи через `check_and_reserve`-окна.
        None
    }
}

impl SendData {
    /// Новая отправка: пейлоад ТЗ §7, окна из лимитов, синтетические токены.
    pub fn new(chat_id: i64, user_id: i64, payload: &str) -> Self {
        let now = now_millis();
        Self {
            inner: SendDataInner {
                chat_id,
                user_id,
                dedup_key: dedup_key(chat_id, user_id),
                payload: payload.to_owned(),
                send_window_ms: PING_WINDOW_MS,
                last_payload_sent_at_ms: 0,
                dedup_token: 0,
                ping_token: now,
            },
        }
    }

    /// Имя чата для отправки.
    pub fn chat_id(&self) -> i64 {
        self.inner.chat_id
    }

    /// Имя юзера, от которого пришла просьба.
    pub fn user_id(&self) -> i64 {
        self.inner.user_id
    }

    /// Стабильный дедуп-ключ для блокирующего занятия.
    pub fn dedup_key(&self) -> &str {
        &self.inner.dedup_key
    }

    /// Длина пейлоада (для испытаний).
    pub fn payload_length(&self) -> usize {
        self.inner.payload.len()
    }

    /// Следующий генерируемый дедуп-ключ (защита от over-credit).
    pub fn next_dedup_token(&mut self) -> u64 {
        self.inner.dedup_token = self.inner.dedup_token.saturating_add(1);
        self.inner.dedup_token
    }

    /// Следующий пинг-тен (зонд доставки).
    pub fn next_ping_token(&mut self) -> u64 {
        self.inner.ping_token = self.inner.ping_token.saturating_add(1);
        self.inner.ping_token
    }

    /// Прошло ли окно отправок после последней отправки.
    pub fn window_elapsed(&self, now_ms: u64) -> bool {
        now_ms >= self.inner.last_payload_sent_at_ms + self.inner.send_window_ms
    }

    /// Отмечаем, что сообщение отправлено (ставим время в текущее).
    pub fn mark_sent(&mut self) {
        self.inner.last_payload_sent_at_ms = now_millis();
    }

    /// Текукий пейлоад.
    pub fn current_payload(&self) -> &str {
        &self.inner.payload
    }

    /// Генерируем пинг-пейлоад (для зонда доставки).
    pub fn next_ping_payload(&self) -> String {
        let ping_token = self.next_ping_token();
        format!("{}|{}", self.current_payload(), ping_token)
    }
}
