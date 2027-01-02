//! Лимиты на пользователя (P1-T3): скользящее окно на Redis.
//!
//! Защита от флуда и выжигания квоты бота. Ключ — `rl:{subject}:{scope}`,
//! `subject` — `uid:{telegram_id}` для авторизованного запроса либо `anon:{ip}`.
//!
//! Окно — сортированное множество меток времени в Redis: одним Lua-скриптом
//! снимаются устаревшие отметки, считается занятость и добавляется текущий
//! запрос. Скрипт, а не `INCR`+`EXPIRE` по отдельности, — иначе между счётчиком
//! и выставлением TTL есть окно гонки, и ключ может остаться вечным.
//!
//! ## Квоты (ТЗ, P1-T3)
//!
//! | область | лимит | окно |
//! |---|---|---|
//! | `voice` | 10 | 5 мин |
//! | `api` | 200 | 5 мин |
//! | `tasks-write` | 60 | 1 мин |
//! | `feedback` | 10 | сутки |
//! | `pwa-start` | 10 | час |
//! | `pwa-status` | 1000 | час |
//! | `pwa-code-fallback` | 5 | час |
//! | `text-intake` | 20 | 5 мин |
//!
//! ## Fail-open
//!
//! Недоступный Redis не превращает сервис в тыкву: если проверка не уложилась в
//! [`CHECK_TIMEOUT`], запрос пропускается, а в лог уходит `tracing::error!` с
//! явным признаком `ratelimit_fail_open=true`. Осознанный размен: на время аварии
//! кеша лимиты не работают, зато сервис продолжает обслуживать людей.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use redis::Script;
use redis::aio::MultiplexedConnection;

use crate::error::AppError;
use crate::state::AppState;

/// Таймаут проверки лимита: не уложились — пропускаем запрос (fail-open).
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(2);

/// Префикс ключей лимитера.
pub const KEY_PREFIX: &str = "rl";

/// Область лимита (своя квота на каждую).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Распознавание голоса: 10 запросов / 5 мин.
    Voice,
    /// Обычный API Mini App: 200 запросов / 5 мин.
    Api,
    /// Изменяющие операции над задачами: 60 запросов / 1 мин.
    TasksWrite,
    /// Заявки обратной связи (0.5.0-1, §6.1 ТЗ): 10 заявок / сутки.
    Feedback,
    /// PWA: старт входа по коду (0.6.0-1): 10 / час по IP.
    PwaStart,
    /// PWA: опрос статуса запроса (0.6.0-1): 1000 / час по IP.
    PwaStatus,
    /// PWA: неудачные попытки ввода кода 6 цифр (0.6.0-1): 5 / час на пользователя.
    PwaCodeFallback,
    /// Текстовый захват в боте (0.8.0-1, §3.1): 20 сообщений / 5 мин.
    TextIntake,
}

impl Scope {
    /// Все области — для испытаний и документации.
    pub const ALL: [Self; 8] = [
        Self::Voice,
        Self::Api,
        Self::TasksWrite,
        Self::Feedback,
        Self::PwaStart,
        Self::PwaStatus,
        Self::PwaCodeFallback,
        Self::TextIntake,
    ];

    /// Имя области в ключе и в логах.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Voice => "voice",
            Self::Api => "api",
            Self::TasksWrite => "tasks-write",
            Self::Feedback => "feedback",
            Self::PwaStart => "pwa-start",
            Self::PwaStatus => "pwa-status",
            Self::PwaCodeFallback => "pwa-code-fallback",
            Self::TextIntake => "text-intake",
        }
    }

    /// Квота области.
    pub fn quota(self) -> Quota {
        match self {
            Self::Voice => Quota {
                limit: 10,
                window: Duration::from_secs(5 * 60),
            },
            Self::Api => Quota {
                limit: 200,
                window: Duration::from_secs(5 * 60),
            },
            Self::TasksWrite => Quota {
                limit: 60,
                window: Duration::from_secs(60),
            },
            Self::Feedback => Quota {
                limit: 10,
                window: Duration::from_secs(86_400),
            },
            Self::PwaStart => Quota {
                limit: 10,
                window: Duration::from_secs(3_600),
            },
            Self::PwaStatus => Quota {
                limit: 1000,
                window: Duration::from_secs(3_600),
            },
            Self::PwaCodeFallback => Quota {
                limit: 5,
                window: Duration::from_secs(3_600),
            },
            Self::TextIntake => Quota {
                limit: 20,
                window: Duration::from_secs(5 * 60),
            },
        }
    }

    /// Ключ лимита: `rl:{subject}:{scope}`.
    pub fn key(self, subject: &str) -> String {
        format!("{KEY_PREFIX}:{subject}:{}", self.as_str())
    }
}

/// Квота: сколько запросов и за какое окно.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quota {
    /// Предел запросов в окне.
    pub limit: u32,
    /// Длина окна.
    pub window: Duration,
}

/// Решение лимитера.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Запрос учтён; `remaining` — сколько ещё осталось в окне.
    Allowed {
        /// Остаток квоты после этого запроса.
        remaining: u32,
    },
    /// Квота исчерпана; `retry_after` — когда освободится ближайший слот.
    Limited {
        /// Через сколько можно повторить.
        retry_after: Duration,
    },
    /// Redis недоступен — запрос пропущен (fail-open, факт залогирован).
    FailOpen,
}

/// Проверить и учесть запрос `subject` в области `scope`.
///
/// Запрос учитывается только при [`Decision::Allowed`]; при превышении и при
/// fail-open счётчик не растёт.
pub async fn check(state: &AppState, scope: Scope, subject: &str) -> Decision {
    check_with(state.redis_client(), scope, subject).await
}

/// Проверить и учесть запрос `subject` в области `scope` через прямой клиент Redis.
///
/// Общая логика [`check`], принимающая `redis::Client` отдельно — чтобы боту
/// (у которого нет `AppState`) не приходилось его собирать ради лимитера.
pub async fn check_with(client: &redis::Client, scope: Scope, subject: &str) -> Decision {
    match tokio::time::timeout(CHECK_TIMEOUT, evaluate(client, scope, subject)).await {
        Ok(Ok(decision)) => decision,
        Ok(Err(err)) => {
            tracing::error!(
                ratelimit_fail_open = true,
                scope = scope.as_str(),
                error = %err,
                "лимит не проверен — запрос пропущен (fail-open)"
            );
            Decision::FailOpen
        }
        Err(_) => {
            tracing::error!(
                ratelimit_fail_open = true,
                scope = scope.as_str(),
                timeout_ms = CHECK_TIMEOUT.as_millis() as u64,
                "redis не ответил за таймаут — запрос пропущен (fail-open)"
            );
            Decision::FailOpen
        }
    }
}

/// Запрос к Redis и разбор ответа скрипта.
async fn evaluate(
    client: &redis::Client,
    scope: Scope,
    subject: &str,
) -> Result<Decision, AppError> {
    let mut conn = client.get_multiplexed_async_connection().await?;
    let quota = scope.quota();
    let now_ms = unix_millis();
    // Уникальный участник множества: две отметки в одну миллисекунду не должны
    // схлопнуться в одну (`ZADD` с одинаковым member перезаписывает).
    let member = uuid::Uuid::new_v4().to_string();

    let (allowed, used, retry_after_ms): (i64, i64, i64) = Script::new(SLIDING_WINDOW)
        .key(scope.key(subject))
        .arg(quota.limit)
        .arg(quota.window.as_millis() as u64)
        .arg(now_ms)
        .arg(member)
        .invoke_async(&mut conn)
        .await?;

    let decision = decide(quota, allowed, used, retry_after_ms);
    log_decision(scope, subject, decision);
    Ok(decision)
}

/// Решение по ответу скрипта (чистая функция — покрыта испытаниями без Redis).
fn decide(quota: Quota, allowed: i64, used: i64, retry_after_ms: i64) -> Decision {
    if allowed == 1 {
        let used = used.clamp(0, i64::from(quota.limit)) as u32;
        Decision::Allowed {
            remaining: quota.limit.saturating_sub(used),
        }
    } else {
        let millis = retry_after_ms.clamp(0, i64::from(u32::MAX)) as u64;
        Decision::Limited {
            retry_after: Duration::from_millis(millis),
        }
    }
}

/// Метрика hit/miss (ТЗ P1-T3): событие в лог с `scope` и `uid`.
fn log_decision(scope: Scope, subject: &str, decision: Decision) {
    match decision {
        Decision::Allowed { remaining } => tracing::debug!(
            scope = scope.as_str(),
            uid = subject,
            remaining,
            "rate limit miss"
        ),
        Decision::Limited { retry_after } => tracing::warn!(
            scope = scope.as_str(),
            uid = subject,
            retry_after_secs = retry_after_secs(retry_after),
            "rate limit hit"
        ),
        Decision::FailOpen => {}
    }
}

/// `Retry-After` в секундах: округление вверх и минимум одна секунда.
pub fn retry_after_secs(retry_after: Duration) -> u64 {
    retry_after.as_millis().div_ceil(1000).max(1) as u64
}

/// Текущее время в миллисекундах Unix (`0` при сломанных часах).
fn unix_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

/// Скользящее окно одним скриптом: чистка, подсчёт, учёт запроса, TTL.
const SLIDING_WINDOW: &str = r"
local key = KEYS[1]
local limit = tonumber(ARGV[1])
local window_ms = tonumber(ARGV[2])
local now_ms = tonumber(ARGV[3])
local member = ARGV[4]
redis.call('ZREMRANGEBYSCORE', key, '-inf', now_ms - window_ms)
local used = redis.call('ZCARD', key)
local allowed = 0
if used < limit then
  redis.call('ZADD', key, now_ms, member)
  used = used + 1
  allowed = 1
end
redis.call('PEXPIRE', key, window_ms)
local retry_after_ms = window_ms
if allowed == 0 then
  local oldest = redis.call('ZRANGE', key, 0, 0, 'WITHSCORES')
  if oldest[2] ~= nil then
    retry_after_ms = (tonumber(oldest[2]) + window_ms) - now_ms
  end
end
return {allowed, used, retry_after_ms}
";

/// Проверить состояние Redis (для диагностики и испытаний).
///
/// # Ошибки
/// `AppError::NotReady` — Redis недоступен.
pub async fn ping(conn: &mut MultiplexedConnection) -> Result<bool, AppError> {
    let pong: String =
        match tokio::time::timeout(CHECK_TIMEOUT, redis::cmd("PING").query_async(conn)).await {
            Ok(Ok(pong)) => pong,
            Ok(Err(err)) => return Err(AppError::Cache(err)),
            Err(_) => return Err(AppError::NotReady("redis: таймаут ответа")),
        };
    Ok(pong == "PONG")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotas_match_specification() {
        assert_eq!(Scope::Voice.quota().limit, 10);
        assert_eq!(Scope::Voice.quota().window, Duration::from_secs(300));
        assert_eq!(Scope::Api.quota().limit, 200);
        assert_eq!(Scope::Api.quota().window, Duration::from_secs(300));
        assert_eq!(Scope::TasksWrite.quota().limit, 60);
        assert_eq!(Scope::TasksWrite.quota().window, Duration::from_secs(60));
        assert_eq!(Scope::Feedback.quota().limit, 10);
        assert_eq!(Scope::Feedback.quota().window, Duration::from_secs(86_400));
        // 0.8.0-1: текстовый захват в боте.
        assert_eq!(Scope::TextIntake.quota().limit, 20);
        assert_eq!(Scope::TextIntake.quota().window, Duration::from_secs(300));
    }

    #[test]
    fn keys_are_namespaced_by_subject_and_scope() {
        assert_eq!(Scope::Voice.key("uid:42"), "rl:uid:42:voice");
        assert_eq!(Scope::Api.key("anon:10.0.0.1"), "rl:anon:10.0.0.1:api");
        assert_eq!(Scope::TasksWrite.key("uid:1"), "rl:uid:1:tasks-write");
        assert_eq!(Scope::Feedback.key("uid:1"), "rl:uid:1:feedback");
        assert_eq!(Scope::TextIntake.key("uid:42"), "rl:uid:42:text-intake");
    }

    /// 0.8.0-1: `Scope::ALL` содержит `TextIntake` и ровно 8 областей.
    #[test]
    fn all_scopes_include_text_intake() {
        assert_eq!(Scope::ALL.len(), 8);
        assert!(Scope::ALL.contains(&Scope::TextIntake));
        assert_eq!(
            Scope::ALL
                .iter()
                .filter(|s| **s == Scope::TextIntake)
                .count(),
            1,
            "TextIntake встречается ровно один раз"
        );
    }

    /// 0.8.0-1: все области имеют непустое имя в ключе Redis.
    #[test]
    fn all_scope_names_are_distinct() {
        let mut names: Vec<&str> = Scope::ALL.iter().map(|s| s.as_str()).collect();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count, "имена областей уникальны");
    }

    #[test]
    fn decision_uses_script_answer() {
        let quota = Scope::Voice.quota();
        assert_eq!(decide(quota, 1, 1, 0), Decision::Allowed { remaining: 9 });
        assert_eq!(decide(quota, 1, 10, 0), Decision::Allowed { remaining: 0 });
        assert_eq!(
            decide(quota, 0, 10, 4_500),
            Decision::Limited {
                retry_after: Duration::from_millis(4_500)
            }
        );
        // Мусорные значения не ломают решение.
        assert_eq!(decide(quota, 1, -5, 0), Decision::Allowed { remaining: 10 });
        assert_eq!(
            decide(quota, 0, 10, -1),
            Decision::Limited {
                retry_after: Duration::ZERO
            }
        );
    }

    #[test]
    fn retry_after_rounds_up_to_whole_seconds() {
        assert_eq!(retry_after_secs(Duration::from_millis(1)), 1);
        assert_eq!(retry_after_secs(Duration::from_millis(1_000)), 1);
        assert_eq!(retry_after_secs(Duration::from_millis(1_001)), 2);
        assert_eq!(retry_after_secs(Duration::ZERO), 1);
        assert_eq!(retry_after_secs(Duration::from_secs(300)), 300);
    }
}
