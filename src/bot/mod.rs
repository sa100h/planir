//! «Планир» — модуль бота.
//!
//! P3-T1: приём апдейтов Telegram — скрытый путь `/webhook/<hex12>`, проверка
//! `X-Telegram-Bot-Api-Secret-Token` константным сравнением, дедуп `update_id`
//! в Redis, контракт обработчика обновлений и клиент Bot API (`setWebhook`,
//! `getWebhookInfo`).
//!
//! P3-T2: команды и инлайн-действия — [`handlers::Dispatcher`] поверх того же
//! контракта [`UpdateHandler`]; отправка сообщений живёт в [`api::BotApi`].

pub mod api;
pub mod callback_data;
pub mod escape;
pub mod handlers;
pub mod limits;
pub mod send;
pub mod webhook;

pub use api::{BotApi, DEFAULT_API_BASE};
pub use handlers::{Command, Dispatcher, Incoming, Links, TASKS_IN_LIST, classify};
pub use webhook::{
    ALLOWED_UPDATES, ConfigError, DEDUP_TTL_SECS, LoggingUpdateHandler, MAX_CONNECTIONS,
    SECRET_HEADER, UpdateHandler, WebhookApi, WebhookSettings, claim_update, is_clean,
    is_valid_path_token, secret_matches,
};
