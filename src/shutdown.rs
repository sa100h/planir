//! Остановка сервиса без потери принятой работы (P3-T1).
//!
//! ТЗ §7: `tokio::signal` + `axum::serve(...).with_graceful_shutdown(...)`,
//! «в процессе shutdown → не бросать новые jobs». `tokio-util` в утверждённый
//! список зависимостей (§4 ТЗ) не входит, поэтому токен остановки — свой, на
//! `tokio::sync::watch`: канал хранит **состояние** (идёт остановка, сколько
//! работы в полёте), а не событие, поэтому гонка «уведомление пришло до
//! подписки» невозможна — ожидающий дренаж всегда видит актуальный счётчик.
//!
//! Порядок событий: сигнал ОС → [`watch_os_signals`] → [`Shutdown::trigger`] →
//! `axum::serve` перестаёт принимать новые соединения, текущие запросы
//! доводятся → [`Shutdown::wait_idle`] ждёт задачи, которые обработчики успели
//! запустить (апдейты Telegram, P3-T1). Задача, взятая в работу до сигнала,
//! доводится до конца: её держит [`Guard`].

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use tokio::sync::watch;

/// Сколько ждём завершения начатой работы после сигнала остановки (ТЗ §7).
pub const DRAIN_TIMEOUT: Duration = Duration::from_secs(10);

/// Снимок состояния: идёт ли остановка и сколько работы в полёте.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Snapshot {
    stopping: bool,
    in_flight: u64,
}

/// Сигнал остановки и счётчик работы «в полёте».
///
/// Клонируется: одно состояние на процесс, ссылки — в состояние приложения и в
/// точку входа сервиса.
#[derive(Clone)]
pub struct Shutdown {
    inner: Arc<Inner>,
}

struct Inner {
    /// Источник правды — атомики; `state` лишь публикует снимок ожидающим.
    stopping: AtomicBool,
    in_flight: AtomicU64,
    state: watch::Sender<Snapshot>,
}

impl Default for Shutdown {
    fn default() -> Self {
        Self::new()
    }
}

impl Shutdown {
    /// Новое состояние: остановки нет, работы нет.
    pub fn new() -> Self {
        let (state, _rx) = watch::channel(Snapshot::default());
        Self {
            inner: Arc::new(Inner {
                stopping: AtomicBool::new(false),
                in_flight: AtomicU64::new(0),
                state,
            }),
        }
    }

    /// Токен для `axum::serve(...).with_graceful_shutdown(...)`.
    pub fn token(&self) -> StopToken {
        StopToken {
            rx: self.inner.state.subscribe(),
        }
    }

    /// Идёт ли остановка.
    pub fn is_stopping(&self) -> bool {
        self.inner.stopping.load(Ordering::SeqCst)
    }

    /// Сколько задач выполняется прямо сейчас.
    pub fn in_flight(&self) -> u64 {
        self.inner.in_flight.load(Ordering::SeqCst)
    }

    /// Взять задачу в работу: `None` — идёт остановка, новую работу не берём.
    ///
    /// Возвращённый [`Guard`] держит счётчик до своего `Drop`: именно он не даёт
    /// [`Shutdown::wait_idle`] объявить дренаж завершённым раньше времени.
    pub fn begin(&self) -> Option<Guard> {
        if self.is_stopping() {
            return None;
        }
        self.inner.in_flight.fetch_add(1, Ordering::SeqCst);
        // Сигнал мог прийти между проверкой и инкрементом: тогда отпускаем
        // задачу сами, иначе дренаж ждал бы работу, которую мы не начали.
        if self.is_stopping() {
            self.inner.release();
            return None;
        }
        self.inner.publish();
        Some(Guard {
            inner: Arc::clone(&self.inner),
        })
    }

    /// Объявить остановку: новые задачи не принимаются, [`StopToken`] срабатывает.
    ///
    /// Идемпотентно: повторный вызов ничего не меняет.
    pub fn trigger(&self) {
        if self.inner.stopping.swap(true, Ordering::SeqCst) {
            return;
        }
        self.inner.publish();
    }

    /// Дождаться, пока начатая работа завершится.
    ///
    /// `true` — дождались (или работы не было); `false` — истёк `timeout`, а
    /// работа осталась: это видно в логе как незавершённый дренаж.
    pub async fn wait_idle(&self, timeout: Duration) -> bool {
        let deadline = tokio::time::Instant::now() + timeout;
        let mut rx = self.inner.state.subscribe();
        loop {
            if rx.borrow_and_update().in_flight == 0 {
                return true;
            }
            if tokio::time::timeout_at(deadline, rx.changed())
                .await
                .is_err()
            {
                return rx.borrow_and_update().in_flight == 0;
            }
        }
    }
}

impl Inner {
    /// Отпустить задачу: счётчик вниз и публикация снимка ожидающим.
    fn release(&self) {
        self.in_flight.fetch_sub(1, Ordering::SeqCst);
        self.publish();
    }

    fn publish(&self) {
        let snapshot = Snapshot {
            stopping: self.stopping.load(Ordering::SeqCst),
            in_flight: self.in_flight.load(Ordering::SeqCst),
        };
        // `send_replace`, а не `send`: отправка не должна зависеть от того, есть
        // ли подписчик прямо сейчас (`send` с нулём получателей канал закрытым
        // не считает, но значение не обновляет — и дренаж, подписавшийся позже,
        // увидел бы нулевой счётчик и «завершился» бы мгновенно).
        self.state.send_replace(snapshot);
    }
}

/// Задача в работе: считает себя в счётчике дренажа до `Drop`.
#[must_use = "guard держит счётчик дренажа: без него работа не будет дождана"]
pub struct Guard {
    inner: Arc<Inner>,
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.inner.release();
    }
}

/// Токен остановки: future для `with_graceful_shutdown`.
pub struct StopToken {
    rx: watch::Receiver<Snapshot>,
}

impl StopToken {
    /// Остановка уже объявлена.
    pub fn is_stopped(&self) -> bool {
        self.rx.borrow().stopping
    }

    /// Дождаться сигнала остановки.
    pub async fn cancelled(&mut self) {
        loop {
            if self.rx.borrow_and_update().stopping {
                return;
            }
            if self.rx.changed().await.is_err() {
                // Отправитель живёт в `Shutdown`, который держит вызывающий:
                // закрытие канала означает лишь то, что ждать больше нечего.
                return;
            }
        }
    }
}

/// Дождаться SIGINT (`Ctrl+C`) или SIGTERM.
pub async fn wait_for_signal() {
    let interrupt = async {
        if tokio::signal::ctrl_c().await.is_ok() {
            tracing::info!("получен SIGINT — завершаемся");
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
                tracing::info!("получен SIGTERM — завершаемся");
            }
            Err(err) => tracing::error!(error = %err, "не удалось подписаться на SIGTERM"),
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = interrupt => {}
        _ = terminate => {}
    }
}

/// Подписаться на сигналы ОС в фоне: сигнал → [`Shutdown::trigger`].
pub fn watch_os_signals(shutdown: Shutdown) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        wait_for_signal().await;
        shutdown.trigger();
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn tokio_test<F: std::future::Future<Output = ()>>(test: F) {
        tokio::time::timeout(Duration::from_secs(5), test)
            .await
            .expect("испытание не должно подвисать");
    }

    #[test]
    fn fresh_state_is_running_and_idle() {
        let shutdown = Shutdown::new();
        assert!(!shutdown.is_stopping());
        assert_eq!(shutdown.in_flight(), 0);
        assert!(!shutdown.token().is_stopped());
    }

    #[test]
    fn guard_counts_work_and_releases_on_drop() {
        let shutdown = Shutdown::new();
        let guard = shutdown.begin().expect("до остановки работу берём");
        assert_eq!(shutdown.in_flight(), 1);
        drop(guard);
        assert_eq!(shutdown.in_flight(), 0);
    }

    #[test]
    fn trigger_refuses_new_work() {
        let shutdown = Shutdown::new();
        shutdown.trigger();
        assert!(shutdown.is_stopping());
        assert!(
            shutdown.begin().is_none(),
            "после остановки работу не берём"
        );
        assert_eq!(
            shutdown.in_flight(),
            0,
            "отказанная задача в счётчик не встаёт"
        );
    }

    #[test]
    fn trigger_is_idempotent_and_counts_one_started_task() {
        let shutdown = Shutdown::new();
        let guard = shutdown.begin().expect("работа взята до остановки");
        shutdown.trigger();
        shutdown.trigger();
        assert_eq!(
            shutdown.in_flight(),
            1,
            "начатая задача осталась в счётчике"
        );
        drop(guard);
        assert_eq!(shutdown.in_flight(), 0);
    }

    #[tokio::test]
    async fn token_resolves_after_trigger() {
        tokio_test(async {
            let shutdown = Shutdown::new();
            let mut token = shutdown.token();
            assert!(!token.is_stopped());
            shutdown.trigger();
            token.cancelled().await;
            assert!(token.is_stopped());
        })
        .await;
    }

    #[tokio::test]
    async fn wait_idle_returns_true_when_no_work() {
        tokio_test(async {
            let shutdown = Shutdown::new();
            assert!(shutdown.wait_idle(Duration::from_millis(50)).await);
        })
        .await;
    }

    #[tokio::test]
    async fn work_started_before_subscription_is_still_waited_for() {
        tokio_test(async {
            let shutdown = Shutdown::new();
            let _guard = shutdown.begin().expect("работа взята");
            // Подписчик дренажа появляется ПОСЛЕ начала работы (в сервисе так и
            // есть: сервер узнаёт об остановке раньше, чем доходит до ожидания).
            // Снимок состояния обязан быть актуальным и без подписчиков —
            // иначе дренаж «завершается» мгновенно с работой в полёте.
            assert!(
                !shutdown.wait_idle(Duration::from_millis(30)).await,
                "работа в полёте — дренаж не завершён"
            );
        })
        .await;
    }

    #[tokio::test]
    async fn wait_idle_waits_for_started_work() {
        tokio_test(async {
            let shutdown = Shutdown::new();
            let guard = shutdown.begin().expect("работа взята");
            let releaser = shutdown.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(50)).await;
                drop(guard);
                drop(releaser);
            });

            let started = tokio::time::Instant::now();
            assert!(shutdown.wait_idle(Duration::from_secs(1)).await);
            assert!(
                started.elapsed() >= Duration::from_millis(40),
                "дренаж обязан дождаться работы, а не вернуться сразу"
            );
        })
        .await;
    }

    #[tokio::test]
    async fn wait_idle_reports_unfinished_work_on_timeout() {
        tokio_test(async {
            let shutdown = Shutdown::new();
            let guard = shutdown.begin().expect("работа взята");
            assert!(
                !shutdown.wait_idle(Duration::from_millis(20)).await,
                "работа ещё идёт — дренаж не завершён"
            );
            drop(guard);
            assert!(shutdown.wait_idle(Duration::from_millis(50)).await);
        })
        .await;
    }
}
