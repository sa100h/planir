//! AES-256-GCM конверт для учётных данных календаря (ТЗ §8, §12).
//!
//! # Зачем
//!
//! `calendar_connections.config` — JSONB с паролем приложения iCloud/CalDAV.
//! В базе он лежит только зашифрованным: угроза «8 · Calendar credentials leak»
//! из ТЗ закрывается конвертом с ключом из секрет-менеджера, случайным `IV` на
//! каждую запись и `key_id` внутри конверта для ротации ключа.
//!
//! # Формат конверта
//!
//! ```text
//! version(1) || key_id_len(1) || key_id(key_id_len) || iv(12) || ciphertext+tag
//! ```
//!
//! `key_id_len` — единственное отличие от буквы ТЗ («version || key_id || iv ||
//! ciphertext || tag»): без длины граница между `key_id` и `iv` неразрешима.
//! Версия — первым байтом, чтобы ротация формата не ломала чтение старых
//! записей.
//!
//! # Инварианты
//!
//! * `IV` не повторяется: он берётся из `OsRng` на каждую запись.
//! * Подмена любого байта шифротекста, `IV` или `key_id` приводит к ошибке, а не
//!   к «почти правильным» данным: аутентификация GCM обязательна.
//! * Ключ и расшифрованный текст не попадают в `Debug`-вывод: `EnvelopeKey` и
//!   [`Keyring`] печатаются с `key: <скрыт>`.

use std::collections::HashMap;
use std::fmt;

use aes_gcm::aead::{Aead, AeadCore, KeyInit, OsRng};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;

/// Версия формата конверта.
pub const ENVELOPE_VERSION: u8 = 1;

/// Длина ключа AES-256.
pub const KEY_BYTES: usize = 32;

/// Длина `IV` для GCM — 96 бит.
pub const IV_BYTES: usize = 12;

/// Байты заголовка: версия + длина `key_id`.
const HEADER_BYTES: usize = 2;

/// Минимальный размер осмысленного конверта: заголовок + `IV` + тег GCM.
const MIN_LEN: usize = HEADER_BYTES + IV_BYTES + 16;

/// Ошибка конверта. Текст ошибки не содержит ни ключа, ни открытых данных.
#[derive(Debug, thiserror::Error)]
pub enum CryptoError {
    /// В конверте `key_id`, которого нет в связке ключей.
    #[error("неизвестный ключ шифрования «{0}»: ключ не в связке")]
    UnknownKeyId(String),
    /// Версия формата не поддерживается этой сборкой.
    #[error("неподдерживаемая версия конверта: {0}")]
    UnsupportedVersion(u8),
    /// Конверт короче минимального или обрезан.
    #[error("конверт повреждён: {0} байт")]
    Malformed(usize),
    /// Проверка целостности GCM не прошла: данные или ключ не те.
    #[error("не удалось расшифровать: данные повреждены или ключ не тот")]
    Integrity,
    /// Длина ключа не 32 байта.
    #[error("длина ключа {got} байт, ожидалось {expected}")]
    KeyLength {
        /// Сколько байт пришло.
        got: usize,
        /// Сколько нужно.
        expected: usize,
    },
    /// Ключ не разбирается из base64.
    #[error("ключ не разбирается из base64")]
    KeyNotBase64,
    /// Идентификатор ключа не помещается в конверт или пуст.
    #[error("идентификатор ключа недопустим (пустой или длиннее {max} байт): {len}")]
    BadKeyId {
        /// Длина идентификатора.
        len: usize,
        /// Предел, который задаёт формат.
        max: usize,
    },
    /// Шифрование не удалось (практически недостижимо, но не паникуем).
    #[error("не удалось зашифровать данные")]
    Seal,
}

/// Ключ шифрования с идентификатором для ротации.
///
/// `Debug` печатает только `key_id`: ключ не должен попадать в логи и ошибки
/// (ТЗ §12).
pub struct EnvelopeKey {
    key_id: String,
    cipher: Aes256Gcm,
}

impl EnvelopeKey {
    /// Ключ из сырых байт (32 байта).
    ///
    /// # Ошибки
    ///
    /// [`CryptoError::KeyLength`] при длине не 32 байта,
    /// [`CryptoError::BadKeyId`] на пустом или слишком длинном `key_id`.
    pub fn new(key_id: impl Into<String>, key_bytes: &[u8]) -> Result<Self, CryptoError> {
        let key_id = key_id.into();
        let len = key_id.len();
        if len == 0 || len > u8::MAX as usize {
            return Err(CryptoError::BadKeyId {
                len,
                max: u8::MAX as usize,
            });
        }

        if key_bytes.len() != KEY_BYTES {
            return Err(CryptoError::KeyLength {
                got: key_bytes.len(),
                expected: KEY_BYTES,
            });
        }

        let key = Key::<Aes256Gcm>::from_slice(key_bytes);
        Ok(Self {
            key_id,
            cipher: Aes256Gcm::new(key),
        })
    }

    /// Ключ из base64 (значение переменной окружения, ТЗ §4).
    ///
    /// # Ошибки
    ///
    /// [`CryptoError::KeyNotBase64`], если значение не base64, плюс ошибки
    /// [`EnvelopeKey::new`].
    pub fn from_base64(key_id: impl Into<String>, encoded: &str) -> Result<Self, CryptoError> {
        let bytes = BASE64
            .decode(encoded.trim())
            .map_err(|_| CryptoError::KeyNotBase64)?;
        Self::new(key_id, &bytes)
    }

    /// Идентификатор ключа (он же попадает в конверт).
    pub fn key_id(&self) -> &str {
        &self.key_id
    }
}

impl fmt::Debug for EnvelopeKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EnvelopeKey")
            .field("key_id", &self.key_id)
            .field("key", &"<скрыт>")
            .finish()
    }
}

/// Связка ключей: один пишущий (primary) и любое число читаемых.
///
/// Так выглядит ротация: новые записи шифруются `primary`, старые читаются своим
/// `key_id`, и ни один конверт не нужно перешифровывать одномоментно.
#[derive(Default)]
pub struct Keyring {
    keys: HashMap<String, EnvelopeKey>,
    primary: Option<String>,
}

impl Keyring {
    /// Связка из одного ключа: он и пишущий, и читающий.
    pub fn new(primary: EnvelopeKey) -> Self {
        let mut keyring = Self::default();
        keyring.add(primary);
        keyring
    }

    /// Добавить ключ для чтения.
    pub fn add(&mut self, key: EnvelopeKey) {
        if self.primary.is_none() {
            self.primary = Some(key.key_id().to_owned());
        }
        self.keys.insert(key.key_id().to_owned(), key);
    }

    /// Связка с добавленным ключом (цепочкой).
    #[must_use]
    pub fn with_key(mut self, key: EnvelopeKey) -> Self {
        self.add(key);
        self
    }

    /// Идентификатор ключа, которым шифруются новые записи.
    pub fn primary_key_id(&self) -> Option<&str> {
        self.primary.as_deref()
    }

    /// Сколько ключей в связке.
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Связка пуста.
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Зашифровать данные ключом `primary`.
    ///
    /// # Ошибки
    ///
    /// [`CryptoError::UnknownKeyId`], если связка пуста (нечего шифровать).
    pub fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let key_id = self
            .primary
            .as_deref()
            .ok_or_else(|| CryptoError::UnknownKeyId(String::new()))?;
        let key = self
            .keys
            .get(key_id)
            .ok_or_else(|| CryptoError::UnknownKeyId(key_id.to_owned()))?;

        // Свой IV на запись — из системного источника случайности.
        let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
        let ciphertext = key
            .cipher
            .encrypt(&nonce, plaintext)
            .map_err(|_| CryptoError::Seal)?;

        let mut blob =
            Vec::with_capacity(HEADER_BYTES + key_id.len() + IV_BYTES + ciphertext.len());
        blob.push(ENVELOPE_VERSION);
        blob.push(key_id.len() as u8);
        blob.extend_from_slice(key_id.as_bytes());
        blob.extend_from_slice(&nonce);
        blob.extend_from_slice(&ciphertext);

        Ok(blob)
    }

    /// Расшифровать конверт ключом, названным внутри него.
    ///
    /// # Ошибки
    ///
    /// [`CryptoError::Malformed`] на обрезанном конверте,
    /// [`CryptoError::UnsupportedVersion`] на чужой версии,
    /// [`CryptoError::UnknownKeyId`] на ключе не из связки,
    /// [`CryptoError::Integrity`] на подменённых данных.
    pub fn open(&self, blob: &[u8]) -> Result<Vec<u8>, CryptoError> {
        if blob.len() < MIN_LEN {
            return Err(CryptoError::Malformed(blob.len()));
        }

        let version = blob[0];
        if version != ENVELOPE_VERSION {
            return Err(CryptoError::UnsupportedVersion(version));
        }

        let key_id_len = blob[1] as usize;
        let key_id_end = HEADER_BYTES + key_id_len;
        if blob.len() < key_id_end + IV_BYTES + 16 {
            return Err(CryptoError::Malformed(blob.len()));
        }

        let key_id = std::str::from_utf8(&blob[HEADER_BYTES..key_id_end])
            .map_err(|_| CryptoError::Malformed(blob.len()))?;
        let key = self
            .keys
            .get(key_id)
            .ok_or_else(|| CryptoError::UnknownKeyId(key_id.to_owned()))?;

        let nonce = Nonce::from_slice(&blob[key_id_end..key_id_end + IV_BYTES]);
        let ciphertext = &blob[key_id_end + IV_BYTES..];

        key.cipher
            .decrypt(nonce, ciphertext)
            .map_err(|_| CryptoError::Integrity)
    }
}

impl fmt::Debug for Keyring {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Keyring")
            .field("primary", &self.primary)
            .field("ключей", &self.keys.len())
            .field("ключи", &"<скрыты>")
            .finish()
    }
}
