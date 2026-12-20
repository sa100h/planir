//! Отказ синхронизации календаря (P5-T5).
//!
//! Вынесен из `pull`: и `config`, и `pull` импортируют [`SyncError`], а
//! модуль `config` не должен зависеть от `pull` (и наоборот).

use uuid::Uuid;

use crate::calendar::ics::IcsError;
use crate::calendar::provider::ProviderError;
use crate::crypto::envelope::CryptoError;
use crate::tasks::repo::TaskRepoError;

/// Отказ синхронизации.
///
/// Секретов не несёт: варианты называют причину и идентификаторы.
#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    /// Подключения нет или оно выключено — синхронизировать нечего.
    #[error("подключение {0} не найдено или выключено")]
    NotActive(Uuid),
    /// Провайдер подключения в v1 не поддержан.
    #[error("провайдер «{0}» в v1 не поддержан")]
    UnsupportedProvider(String),
    /// `config` не разобран (нет ни открытых полей, ни конверта).
    #[error("config подключения не разобран: {0}")]
    Config(String),
    /// Конверт не расшифрован (нет ключа, подмена байтов, чужой `key_id`).
    #[error("секреты подключения не расшифрованы: {0}")]
    Crypto(#[from] CryptoError),
    /// Отказ провайдера.
    #[error("календарь: {0}")]
    Provider(#[from] ProviderError),
    /// Отказ базы.
    #[error("база: {0}")]
    Database(#[from] sqlx::Error),
    /// Строка `tasks` не читается.
    #[error("задачи: {0}")]
    Tasks(#[from] TaskRepoError),
    /// ICS от провайдера не разобран.
    #[error("икалендарь: {0}")]
    Ics(#[from] IcsError),
}
