//! «Планир» — модуль бота.
//!
//! P3-T1: приём апдейтов Telegram — скрытый путь `/webhook/<hex12>`, проверка
//! `X-Telegram-Bot-Api-Secret-Token` константным сравнением, дедуп `update_id`
//! в Redis, контракт обработчика обновлений (для команд P3-T2) и клиент Bot API
//! (`setWebhook`, `getWebhookInfo`). Команды и сценарии диалога — P3-T2.

pub mod webhook;

pub use webhook::{
    ALLOWED_UPDATES, ConfigError, DEDUP_TTL_SECS, LoggingUpdateHandler, MAX_CONNECTIONS,
    SECRET_HEADER, UpdateHandler, WebhookApi, WebhookSettings, claim_update, is_clean,
    is_valid_path_token, secret_matches,
};
