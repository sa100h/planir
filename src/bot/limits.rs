//! Отправочные лимиты (P3-T3): Redis-backed gate на частоту отправок.
//!
//! Защита бота от выжигания своём опечатки/флуда и перегрузки Telegram Bot API:
//! чат, юзер и глобальный лимит проверяются одним атомарным Lua-скриптом.
//!
//! ## Квоты (ТЗ §3)
//!
//! | область | лимит | окно |
//! |---|---|---|
//! | чат | 1 | 1 с (1000 ms) |
//! | юзер | 2 | 5 мин (300 000 ms) |
//! | глобально | 30 | 1 с (1000 ms) |
//!
//! ## Схемы ключей
//!
//! | область | ключ | TTL |
//! |---|---|---|
//! | чат | `send:chat:{chat_id}` | = окно (максимум 1000 ms) |
//! | юзер | `send:user:{user_id}` | = окно (максимум 300 000 ms) |
//! | глобально | `send:global` | = окно (1000 ms) |
//!
//! TTL каждого ключа равен длине окна — вечных ключей нет (ТЗ §3).
//!
//! ## Fail-open
//!
//! `check_and_reserve` — авторитетная проверка: недоступный Redis отдаёт
//! [`AppError`], а не проглатывает превышение. Быстрый прев-чек
//! [`SendLimits::allow_fail_open`], наоборот, при недоступных Redis/соединении
//! возвращает `None` — сервис не встает колом на аварии кеша.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use redis::Script;
use redis::aio::MultiplexedConnection;

use crate::error::AppError;

/// Таймаут проверки и прев-проверки: не уложились — отдаём ошибку/`None`.
const CHECK_TIMEOUT: Duration = Duration::from_secs(2);

/// Префикс ключей лимитера.
const KEY_PREFIX: &str = "send";
/// Ключ глобального лимита (без привязки к чату/юзеру).
const GLOBAL_KEY: &str = "send:global";

/// Отправка в один чат: 1 в 1 с.
const CHAT_LIMIT: u64 = 1;
const CHAT_WINDOW_MS: u64 = 1_000;
/// Отправки от одного юзера: 2 в 5 мин.
const USER_LIMIT: u64 = 2;
const USER_WINDOW_MS: u64 = 300_000;
/// Отправки глобально за секунду: 30.
const GLOBAL_LIMIT: u64 = 30;
const GLOBAL_WINDOW_MS: u64 = 1_000;

/// Область лимита (своя квота на каждую).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitScope {
    /// Лимит на чат.
    Chat,
    /// Лимит на юзера.
    User,
    /// Глобальный лимит.
    Global,
}

impl LimitScope {
    /// Имя области в ключе и в логах.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::User => "user",
            Self::Global => "global",
        }
    }
}

/// Redis-backed gate на частоту отправок.
pub struct SendLimits {
    client: redis::Client,
}

impl SendLimits {
    /// Новый лимитер на клиенте Redis.
    pub fn new(client: redis::Client) -> Self {
        Self { client }
    }

    /// Соединение с Redis: создаётся по требованию, с таймаутом.
    ///
    /// # Ошибки
    /// `AppError::Cache` — ошибка драйвера; `AppError::NotReady` — таймаут.
    async fn connection(&self) -> Result<MultiplexedConnection, AppError> {
        match tokio::time::timeout(
            CHECK_TIMEOUT,
            self.client.get_multiplexed_async_connection(),
        )
        .await
        {
            Ok(Ok(conn)) => Ok(conn),
            Ok(Err(err)) => Err(AppError::Cache(err)),
            Err(_) => Err(AppError::NotReady("redis: таймаут подключения")),
        }
    }

    /// Проверить все три окна и, если свободно, зарезервировать по метке в каждом.
    ///
    /// Возвращает `None`, если отправка разрешена, или [`Duration`] до
    /// ближайшего освобождения (минимум по занятым окнам), если любая квота
    /// исчерпана.
    ///
    /// # Ошибки
    /// `AppError::Cache` — ошибка Redis; `AppError::Internal` — таймаут проверки.
    pub async fn check_and_reserve(
        &self,
        chat_id: i64,
        user_id: i64,
    ) -> Result<Option<Duration>, AppError> {
        let mut conn = self.connection().await?;
        let (chat_key, user_key, global_key) = (
            format!("{KEY_PREFIX}:chat:{chat_id}"),
            format!("{KEY_PREFIX}:user:{user_id}"),
            GLOBAL_KEY.to_string(),
        );
        // Уникальный участник множества: две метки в одну миллисекунду не должны
        // схлопнуться в одну (`ZADD` перезаписывает member).
        let member = uuid::Uuid::new_v4().to_string();

        let (allowed, pause_ms): (i64, i64) = match tokio::time::timeout(
            CHECK_TIMEOUT,
            Script::new(SEND_LIMITS)
                .key(&chat_key)
                .key(&user_key)
                .key(&global_key)
                .arg(CHAT_LIMIT)
                .arg(CHAT_WINDOW_MS)
                .arg(USER_LIMIT)
                .arg(USER_WINDOW_MS)
                .arg(GLOBAL_LIMIT)
                .arg(GLOBAL_WINDOW_MS)
                .arg(unix_millis())
                .arg(member)
                .invoke_async(&mut conn),
        )
        .await
        {
            Ok(Ok((allowed, pause_ms))) => (allowed, pause_ms),
            Ok(Err(e)) => return Err(AppError::Cache(e)),
            Err(_) => return Err(AppError::Internal),
        };
        let pause = Duration::from_millis(pause_ms.max(0) as u64);

        if allowed == 1 {
            tracing::debug!(chat_id, user_id, "отправка разрешена лимитами");
            Ok(None)
        } else {
            tracing::warn!(chat_id, user_id, pause_ms, "отправка ограничена лимитами");
            Ok(Some(pause))
        }
    }

    /// Атомарно занять дедупликационный ключ, если он ещё свободен.
    ///
    /// Возвращает `true`, если ключ поставили мы (отправлять можно), и `false`, если он
    /// уже занят (повтор — не отправлять). Служит защитой от дублей отправок.
    ///
    /// # Ошибки
    /// `AppError::Cache` — ошибка Redis; `AppError::Internal` — таймаут.
    pub async fn claim_dedup(&self, dedup_key: &str, ttl: Duration) -> Result<bool, AppError> {
        let mut conn = self.connection().await?;
        let key = format!("{KEY_PREFIX}:dedup:{dedup_key}");

        let claim: i64 = match tokio::time::timeout(
            CHECK_TIMEOUT,
            Script::new(CLAIM_DEDUP)
                .key(&key)
                .arg(ttl.as_millis() as i64)
                .invoke_async(&mut conn),
        )
        .await
        {
            Ok(Ok(claim)) => claim,
            Ok(Err(e)) => return Err(AppError::Cache(e)),
            Err(_) => return Err(AppError::Internal),
        };

        // Скрипт отдаёт 1/0, а не true/false: в RESP2 Lua-`false` приходит как nil,
        // и разбор ответа в `bool` падал бы на каждом повторном вызове (измерено на
        // живом Redis: `Value::Nil is not bool`). Число сравниваем явно.
        Ok(claim == 1)
    }

    /// Быстрый прев-чек без резервирования (fail-open).
    ///
    /// Не трогает счётчики: только смотрит, заняты ли окна прямо сейчас.
    /// Недоступный Redis или потеря соединения → `None` (файл-опен). Redis
    /// отвечает и окна не занято → `Some(Duration::ZERO)` — слот не учтён,
    /// потому что итоговой проверки-резерва ещё не было.
    pub async fn allow_fail_open(&self, chat_id: i64, user_id: i64) -> Option<Duration> {
        let mut conn = match tokio::time::timeout(CHECK_TIMEOUT, self.connection()).await {
            Ok(Ok(conn)) => conn,
            // недоступный Redis или таймаут подключения — открываем.
            _ => return None,
        };

        let (chat_key, user_key, global_key) = (
            format!("{KEY_PREFIX}:chat:{chat_id}"),
            format!("{KEY_PREFIX}:user:{user_id}"),
            GLOBAL_KEY.to_string(),
        );

        let result: Option<Result<(i64, i64), AppError>> =
            tokio::time::timeout(CHECK_TIMEOUT, async {
                Script::new(PEEK_LIMITS)
                    .key(&chat_key)
                    .key(&user_key)
                    .key(&global_key)
                    .arg(CHAT_LIMIT)
                    .arg(CHAT_WINDOW_MS)
                    .arg(USER_LIMIT)
                    .arg(USER_WINDOW_MS)
                    .arg(GLOBAL_LIMIT)
                    .arg(GLOBAL_WINDOW_MS)
                    .arg(unix_millis())
                    .invoke_async(&mut conn)
                    .await
                    .map_err(AppError::Cache)
            })
            .await
            .ok();

        // недоступный Redis или таймаут проверки → fail-open (ничего не резервируем).
        let Some(Ok((allowed, pause_ms))) = result else {
            tracing::debug!(
                chat_id,
                user_id,
                "fail-open: redis недоступен или таймаут проверки"
            );
            return None;
        };

        if allowed == 1 {
            Some(Duration::ZERO)
        } else {
            tracing::debug!(
                chat_id,
                user_id,
                pause_ms,
                "peek: окна заняты — предлагается задержка"
            );
            Some(Duration::from_millis(pause_ms.max(0) as u64))
        }
    }
}

/// Текущее время в миллисекундах Unix (`0` при сломанных часах).
fn unix_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

/// Отправить все три окна: почистить устаревшие метки, проверить занятость,
/// зарезервировать по метке в каждом окне и выставить TTL = окно.
const SEND_LIMITS: &str = r"
local chat_key = KEYS[1]
local user_key = KEYS[2]
local global_key = KEYS[3]

local chat_limit = tonumber(ARGV[1])
local chat_win = tonumber(ARGV[2])
local user_limit = tonumber(ARGV[3])
local user_win = tonumber(ARGV[4])
local global_limit = tonumber(ARGV[5])
local global_win = tonumber(ARGV[6])
local now = tonumber(ARGV[7])
local member = ARGV[8]

-- Почистить устаревшие метки во всех трёх окнах.
redis.call('ZREMRANGEBYSCORE', chat_key, '-inf', now - chat_win)
redis.call('ZREMRANGEBYSCORE', user_key, '-inf', now - user_win)
redis.call('ZREMRANGEBYSCORE', global_key, '-inf', now - global_win)

local chat_used = redis.call('ZCARD', chat_key)
local user_used = redis.call('ZCARD', user_key)
local global_used = redis.call('ZCARD', global_key)

-- Сводно, только если ни одно окно не занято целиком.
local allowed = 1
if chat_used >= chat_limit or user_used >= user_limit or global_used >= global_limit then
  allowed = 0
end

if allowed == 1 then
  redis.call('ZADD', chat_key, now, member)
  redis.call('ZADD', user_key, now, member)
  redis.call('ZADD', global_key, now, member)
  redis.call('PEXPIRE', chat_key, chat_win)
  redis.call('PEXPIRE', user_key, user_win)
  redis.call('PEXPIRE', global_key, global_win)
end

-- Пауза до ближайшего освобождения — минимум по занятым окнам.
local function pause(key, used, limit, win)
  if used >= limit then
    local oldest = redis.call('ZRANGE', key, 0, 0, 'WITHSCORES')
    if oldest[2] ~= nil then
      local r = (tonumber(oldest[2]) + win) - now
      if r < 0 then r = 0 end
      return r
    end
  end
  return nil
end

-- Минимум по ЗАНЯТЫМ окнам. Начинать с нуля нельзя: при `best = 0` сравнение
-- `r < best` для любого r > 0 не выполняется, и функция возвращала 0 всегда —
-- очередь получала «жди 0 мс» при закрытом окне и теряла сообщение (измерено).
local best = -1
if allowed == 0 then
  local function consider(r)
    if r ~= nil and (best < 0 or r < best) then
      best = r
    end
  end
  consider(pause(chat_key, chat_used, chat_limit, chat_win))
  consider(pause(user_key, user_used, user_limit, user_win))
  consider(pause(global_key, global_used, global_limit, global_win))
end
if best < 0 then
  best = 0
end

return {allowed, best}
";

/// Прев-проверка состояния окон без резервирования.
const PEEK_LIMITS: &str = r"
local chat_key = KEYS[1]
local user_key = KEYS[2]
local global_key = KEYS[3]

local chat_limit = tonumber(ARGV[1])
local chat_win = tonumber(ARGV[2])
local user_limit = tonumber(ARGV[3])
local user_win = tonumber(ARGV[4])
local global_limit = tonumber(ARGV[5])
local global_win = tonumber(ARGV[6])
local now = tonumber(ARGV[7])

redis.call('ZREMRANGEBYSCORE', chat_key, '-inf', now - chat_win)
redis.call('ZREMRANGEBYSCORE', user_key, '-inf', now - user_win)
redis.call('ZREMRANGEBYSCORE', global_key, '-inf', now - global_win)

local chat_used = redis.call('ZCARD', chat_key)
local user_used = redis.call('ZCARD', user_key)
local global_used = redis.call('ZCARD', global_key)

local allowed = 1
if chat_used >= chat_limit or user_used >= user_limit or global_used >= global_limit then
  allowed = 0
end

local function pause(key, used, limit, win)
  if used >= limit then
    local oldest = redis.call('ZRANGE', key, 0, 0, 'WITHSCORES')
    if oldest[2] ~= nil then
      local r = (tonumber(oldest[2]) + win) - now
      if r < 0 then r = 0 end
      return r
    end
  end
  return nil
end

-- Минимум по ЗАНЯТЫМ окнам. Начинать с нуля нельзя: при `best = 0` сравнение
-- `r < best` для любого r > 0 не выполняется, и функция возвращала 0 всегда —
-- очередь получала «жди 0 мс» при закрытом окне и теряла сообщение (измерено).
local best = -1
if allowed == 0 then
  local function consider(r)
    if r ~= nil and (best < 0 or r < best) then
      best = r
    end
  end
  consider(pause(chat_key, chat_used, chat_limit, chat_win))
  consider(pause(user_key, user_used, user_limit, user_win))
  consider(pause(global_key, global_used, global_limit, global_win))
end
if best < 0 then
  best = 0
end

return {allowed, best}
";

/// Атомарное занятие дедупликационного ключа: `SET NX PX` одного вызовом.
///
/// Возвращает `true`, если ключ поставлен (свободен), и `false`, если занят.
const CLAIM_DEDUP: &str = r"
if redis.call('SET', KEYS[1], '1', 'NX', 'PX', ARGV[1]) then
  return 1
else
  return 0
end
";
