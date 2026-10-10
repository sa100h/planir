//! P3-T3b · очередь исходящей отправки поверх [`BotApi`].
//!
//! Зачем слой: Telegram ограничивает отправку (ТЗ §7 — ~30 сообщений/с глобально,
//! 1 сообщение/с в чат, 2 за 5 минут на пользователя) и на превышение отвечает
//! `429` с `parameters.retry_after`. Отправка «в лоб» в этом случае теряет
//! сообщение, а повтор в цикле без задержки (busy-loop) только продлевает лимит.
//!
//! Очередь решает три задачи:
//! 1. **Не теряет сообщения.** Занятое окно — это ожидание таймером
//!    (`tokio::time::sleep`), а не отказ; после паузы окно проверяется снова,
//!    пока не откроется (не более [`MAX_WAIT_ROUNDS`] раундов, иначе явная
//!    ошибка и запись в лог — «сообщение не отправлено» видно в метриках).
//! 2. **Уважает `retry_after`.** Пауза перед повтором не меньше указанной
//!    Telegram, с джиттером **вверх** (джиттер не может сделать паузу короче
//!    требуемой — за это Telegram продлевает лимит). Повторов не больше
//!    [`SendConfig::max_429_retries`].
//! 3. **Не отправляет дублей.** Дедупликация по ключу (Redis, TTL 5 минут):
//!    повторный вызов с тем же ключом не идёт в Telegram вообще.
//!
//! Порядок в [`SendQueue::send`]: остановка → дедупликация → ожидание окна →
//! отправка с повторами на `429` → метрики.
//!
//! Метрики — только через `tracing` (новых крейтов очередь не заводит):
//! `send_sent_total`, `send_deferred_total`, `send_rate_limited_total`,
//! `send_pause_ms`. В лог уходят `chat_id`, `user_id` и длительности; **текст
//! сообщения, токен и `dedup_key` не логируются** (СЗ §12).
//!
//! Без Redis лимиты работают fail-open: сначала быстрый прев-чек
//! ([`SendLimits::allow_fail_open`]), при недоступном Redis он возвращает
//! `None` и отправка не блокируется — недоступность кэша не должна
//! останавливать бота.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use teloxide::types::InlineKeyboardMarkup;

use crate::bot::api::{BotApi, SendFailure};
use crate::bot::limits::SendLimits;
use crate::error::AppError;
use crate::shutdown::Shutdown;

/// Сколько раундов ждать окно лимитов, прежде чем сдаться с явной ошибкой.
pub const MAX_WAIT_ROUNDS: u32 = 5;

/// TTL дедупликационного ключа: повтор в пределах пяти минут считается дублем.
pub const DEDUP_TTL: Duration = Duration::from_secs(300);

/// Значение по умолчанию для [`SendConfig::max_429_retries`].
pub const DEFAULT_MAX_429_RETRIES: u32 = 3;

/// Значение по умолчанию для [`SendConfig::jitter`].
pub const DEFAULT_JITTER: f64 = 0.2;

/// Минимальная пауза в раунде ожидания: даже если лимитер вернул ноль,
/// очередь не должна крутиться в холостом цикле.
const MIN_PAUSE: Duration = Duration::from_millis(50);

/// Настройки очереди.
#[derive(Debug, Clone, Copy)]
pub struct SendConfig {
    /// Сколько раз повторить отправку после `429` (не считая первой попытки).
    pub max_429_retries: u32,
    /// Доля джиттера: доля базовой паузы (0.2 — до +20 %).
    pub jitter: f64,
}

impl Default for SendConfig {
    fn default() -> Self {
        Self {
            max_429_retries: DEFAULT_MAX_429_RETRIES,
            jitter: DEFAULT_JITTER,
        }
    }
}

/// Одна заявка на отправку.
#[derive(Debug)]
pub struct SendRequest<'a> {
    /// Чат получателя.
    pub chat_id: i64,
    /// Пользователь-адресат (субъект лимита «2 сообщения за 5 минут»).
    pub user_id: i64,
    /// Ключ дедупликации: собирается [`dedup_key`].
    pub dedup_key: &'a str,
    /// Текст сообщения (в логи не попадает).
    pub text: &'a str,
    /// Клавиатура под сообщением, если нужна.
    pub keyboard: Option<&'a InlineKeyboardMarkup>,
}

impl<'a> SendRequest<'a> {
    /// Заявка без клавиатуры.
    pub fn new(chat_id: i64, user_id: i64, dedup_key: &'a str, text: &'a str) -> Self {
        Self {
            chat_id,
            user_id,
            dedup_key,
            text,
            keyboard: None,
        }
    }

    /// Добавить клавиатуру.
    pub fn with_keyboard(mut self, keyboard: &'a InlineKeyboardMarkup) -> Self {
        self.keyboard = Some(keyboard);
        self
    }
}

/// Чем закончилась попытка отправки.
#[derive(Debug, PartialEq, Eq)]
pub enum SendOutcome {
    /// Сообщение ушло в Telegram.
    Sent,
    /// Такой ключ дедупликации уже отправляли — в Telegram не ходили.
    AlreadySent,
    /// Бот останавливается: новые отправки не берутся.
    Stopped,
}

/// Детерминированный ключ дедупликации: вид уведомления, объект и адресат.
pub fn dedup_key(kind: &str, id: i64, uid: i64) -> String {
    format!("{kind}:{id}:{uid}")
}

/// Пауза с джиттером **вверх**: результат всегда не меньше базовой величины.
///
/// Вниз джиттерить нельзя: пауза короче `retry_after` от Telegram — это новый
/// `429` и продление лимита. Источник доли — наносекунды системных часов, чтобы
/// не заводить новый крейт ради случайности.
fn jittered(base: Duration, jitter: f64) -> Duration {
    let share = if jitter.is_finite() {
        jitter.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if share <= f64::EPSILON || base.is_zero() {
        return base;
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.subsec_nanos())
        .unwrap_or(0);
    let fraction = f64::from(nanos) / 1_000_000_000.0;
    base + base.mul_f64(share * fraction)
}

/// Исход ожидания окна лимитов.
enum WindowOutcome {
    /// Окно открыто и слот зарезервирован.
    Ready,
    /// Пришла остановка — сообщение не отправляем.
    Stopped,
}

/// Очередь исходящей отправки.
pub struct SendQueue {
    api: BotApi,
    limits: SendLimits,
    shutdown: Shutdown,
    config: SendConfig,
}

impl SendQueue {
    /// Собрать очередь из транспорта, лимитера, сигнала остановки и настроек.
    pub fn new(api: BotApi, limits: SendLimits, shutdown: Shutdown, config: SendConfig) -> Self {
        Self {
            api,
            limits,
            shutdown,
            config,
        }
    }

    /// Настройки очереди (для логов и испытаний).
    pub fn config(&self) -> SendConfig {
        self.config
    }

    /// Отправить сообщение, соблюдая лимиты и `retry_after`.
    ///
    /// # Ошибки
    /// `AppError::Internal` — окно лимитов не открылось за [`MAX_WAIT_ROUNDS`]
    /// раундов либо `429` не отпустил за [`SendConfig::max_429_retries`]
    /// повторов. Оба случая пишутся в лог с метрикой, поэтому «потерянное»
    /// сообщение видно снаружи, а не исчезает молча.
    pub async fn send(&self, req: SendRequest<'_>) -> Result<SendOutcome, AppError> {
        // (1) Остановка: новые отправки не берём.
        if self.shutdown.is_stopping() {
            tracing::info!(
                chat_id = req.chat_id,
                user_id = req.user_id,
                "остановка: отправка не взята"
            );
            return Ok(SendOutcome::Stopped);
        }

        // (2) Дедупликация: повтор с тем же ключом в Telegram не уходит.
        match self.limits.claim_dedup(req.dedup_key, DEDUP_TTL).await {
            Ok(true) => {}
            Ok(false) => {
                tracing::debug!(
                    chat_id = req.chat_id,
                    user_id = req.user_id,
                    "повтор по ключу дедупликации — отправка пропущена"
                );
                return Ok(SendOutcome::AlreadySent);
            }
            Err(err) => tracing::error!(
                error = %err,
                chat_id = req.chat_id,
                user_id = req.user_id,
                "дедупликация недоступна — отправка без неё"
            ),
        }

        // (3) Окно лимитов.
        match self.wait_for_window(req.chat_id, req.user_id).await? {
            WindowOutcome::Stopped => return Ok(SendOutcome::Stopped),
            WindowOutcome::Ready => {}
        }

        // (4)-(6) Отправка с повторами на 429 и метриками.
        self.deliver(req.chat_id, req.text, req.keyboard).await
    }

    /// Дождаться свободного окна лимитов.
    ///
    /// Сначала дешёвый прев-чек без записи (`allow_fail_open`): если окна заняты,
    /// паузу берём из него. Затем раунды `check_and_reserve` — она не только
    /// проверяет, но и резервирует слот, поэтому она же и решает, можно ли
    /// отправлять. Недоступный Redis — fail-open: недоступность кэша не должна
    /// останавливать отправку.
    async fn wait_for_window(&self, chat_id: i64, user_id: i64) -> Result<WindowOutcome, AppError> {
        if let Some(pause) = self.limits.allow_fail_open(chat_id, user_id).await
            && pause > Duration::ZERO
        {
            let pause = jittered(pause, self.config.jitter);
            tracing::info!(
                chat_id,
                user_id,
                pause_ms = pause.as_millis() as u64,
                send_pause_ms = pause.as_millis() as u64,
                "окно лимитов занято — ждём таймером"
            );
            tokio::time::sleep(pause).await;
        }

        let mut rounds = 0_u32;
        loop {
            // Остановка приходит и во время ожидания: проверяем каждый раунд.
            if self.shutdown.is_stopping() {
                tracing::info!(chat_id, user_id, "остановка во время ожидания окна");
                return Ok(WindowOutcome::Stopped);
            }
            match self.limits.check_and_reserve(chat_id, user_id).await {
                Ok(None) => return Ok(WindowOutcome::Ready),
                Ok(Some(pause)) => {
                    rounds += 1;
                    if rounds > MAX_WAIT_ROUNDS {
                        tracing::error!(
                            chat_id,
                            user_id,
                            rounds,
                            send_deferred_total = 1_u64,
                            "окно лимитов не открылось за отведённые раунды — сообщение не отправлено"
                        );
                        return Err(AppError::Internal);
                    }
                    let pause = jittered(pause.max(MIN_PAUSE), self.config.jitter);
                    tracing::warn!(
                        chat_id,
                        user_id,
                        round = rounds,
                        pause_ms = pause.as_millis() as u64,
                        send_pause_ms = pause.as_millis() as u64,
                        "ожидание окна лимитов"
                    );
                    // Только таймер: никаких «проверить и сразу повторить».
                    tokio::time::sleep(pause).await;
                }
                Err(err) => {
                    tracing::error!(
                        error = %err,
                        chat_id,
                        user_id,
                        "лимиты недоступны — отправка без них (fail-open)"
                    );
                    return Ok(WindowOutcome::Ready);
                }
            }
        }
    }

    /// Отправить сообщение, повторяя на `429` не больше допустимого.
    async fn deliver(
        &self,
        chat_id: i64,
        text: &str,
        keyboard: Option<&InlineKeyboardMarkup>,
    ) -> Result<SendOutcome, AppError> {
        let mut attempt = 0_u32;
        loop {
            match self
                .api
                .send_message_with_limit(chat_id, text, keyboard)
                .await
            {
                Ok(()) => {
                    tracing::info!(chat_id, send_sent_total = 1_u64, "сообщение отправлено");
                    return Ok(SendOutcome::Sent);
                }
                Err(SendFailure::RateLimited { retry_after }) => {
                    attempt += 1;
                    if attempt > self.config.max_429_retries {
                        tracing::error!(
                            chat_id,
                            attempts = attempt,
                            max_retries = self.config.max_429_retries,
                            retry_after_ms = retry_after.as_millis() as u64,
                            send_rate_limited_total = 1_u64,
                            "429: повторы исчерпаны — сообщение не отправлено"
                        );
                        return Err(AppError::Internal);
                    }
                    let pause = jittered(retry_after, self.config.jitter);
                    tracing::warn!(
                        chat_id,
                        attempt,
                        retry_after_ms = retry_after.as_millis() as u64,
                        pause_ms = pause.as_millis() as u64,
                        send_rate_limited_total = 1_u64,
                        send_pause_ms = pause.as_millis() as u64,
                        "Telegram ответил 429 — ждём retry_after и повторяем"
                    );
                    tokio::time::sleep(pause).await;
                }
                Err(SendFailure::Other(err)) => {
                    tracing::error!(chat_id, error = %err, "отправка не удалась");
                    return Err(err);
                }
            }
        }
    }
}
