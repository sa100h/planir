//! Конверт секретов и разбор `config` подключения к календарю.
//!
//! P5-T6: «расшифровку делает вызывающий» — [`sync_connection`] передаёт
//! провайдеру уже открытые [`ConnectionParams`]. Здесь же живёт [`ConnectionRow`],
//! строка `calendar_connections`, нужная синхронизации.

use serde_json::Value;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;

use crate::calendar::provider::ConnectionParams;
use crate::crypto::envelope::Keyring;
use crate::calendar::sync::handler::SyncError;

/// Ключ JSONB-конверта: версия формата.
const KEY_ENVELOPE_VERSION: &str = "v";
/// Ключ JSONB-конверта: имя ключа шифрования (для ротации).
const KEY_KEY_ID: &str = "key_id";
/// Ключ JSONB-конверта: base64 от [`Keyring::seal`].
const KEY_BLOB: &str = "blob";
/// Ключи открытого `config` (dev-стенд и испытания, без ключа шифрования).
const KEY_BASE_URL: &str = "base_url";
/// Логин открытого `config`.
const KEY_USERNAME: &str = "username";
/// Секрет открытого `config`.
const KEY_SECRET: &str = "secret";
/// Единственная поддерживаемая версия конверта в JSONB.
const ENVELOPE_JSON_VERSION: u8 = 1;
/// Провайдер, который реализован в v1 (Google перенесён в v1.1, решение D7).
const PROVIDER_CALDAV: &str = "caldav";

/// Зашифровать параметры подключения в JSONB-конверт (P5-T6).
///
/// Формат — тот же, что читает [`params_from_config`]: закрытая часть лежит
/// целиком в `blob` (`{base_url, username, secret}`), а `key_id` пишется
/// открытым: это не секрет, по нему видно, каким ключом запись зашифрована
/// (нужно при ротации).
///
/// # Ошибки
/// [`SyncError::Crypto`] — ключ не принят шифром; [`SyncError::Config`] —
/// параметры не сериализованы.
pub fn secret_envelope(
    keyring: &Keyring,
    base_url: &str,
    username: Option<&str>,
    secret: Option<&str>,
) -> Result<Value, SyncError> {
    let mut plain = serde_json::Map::new();
    plain.insert(KEY_BASE_URL.to_owned(), Value::String(base_url.to_owned()));
    if let Some(username) = username {
        plain.insert(KEY_USERNAME.to_owned(), Value::String(username.to_owned()));
    }
    if let Some(secret) = secret {
        plain.insert(KEY_SECRET.to_owned(), Value::String(secret.to_owned()));
    }
    let bytes = serde_json::to_vec(&Value::Object(plain))
        .map_err(|err| SyncError::Config(format!("параметры не сериализованы: {err}")))?;
    let sealed = keyring.seal(&bytes)?;

    let mut envelope = serde_json::Map::new();
    envelope.insert(
        KEY_ENVELOPE_VERSION.to_owned(),
        Value::from(ENVELOPE_JSON_VERSION),
    );
    envelope.insert(
        KEY_KEY_ID.to_owned(),
        Value::String(keyring.primary_key_id().unwrap_or_default().to_owned()),
    );
    envelope.insert(KEY_BLOB.to_owned(), Value::String(BASE64.encode(sealed)));
    Ok(Value::Object(envelope))
}

/// Собрать параметры подключения из `config` (конверт или открытые поля).
///
/// Открытые поля (`base_url`) — путь dev-стенда и испытаний: там ключа
/// шифрования нет. Конверт (`{"v":1,"key_id":…,"blob":"…"}`) требует
/// [`Keyring`]; без него — явный отказ, а не «попробуем как открытый текст».
///
/// # Ошибки
///
/// [`SyncError::Config`] — в `config` нет ни `base_url`, ни конверта;
/// [`SyncError::Crypto`] — base64 не разобран, конверт не расшифрован,
/// содержимое конверта не JSON, или ключа нет.
pub fn params_from_config(
    config: &Value,
    folder: &str,
    keyring: Option<&Keyring>,
) -> Result<ConnectionParams, SyncError> {
    if let Some(blob) = config.get(KEY_BLOB).and_then(Value::as_str) {
        let version = config
            .get(KEY_ENVELOPE_VERSION)
            .and_then(Value::as_u64)
            .unwrap_or_default();
        if version != u64::from(ENVELOPE_JSON_VERSION) {
            return Err(SyncError::Config(format!(
                "версия конверта {version} не поддержана"
            )));
        }
        let Some(keyring) = keyring else {
            return Err(SyncError::Config(
                "секреты подключения зашифрованы, а ключа шифрования нет".to_owned(),
            ));
        };
        let sealed = BASE64
            .decode(blob)
            .map_err(|_| SyncError::Config("blob не base64".to_owned()))?;
        let opened = keyring.open(&sealed)?;
        // `key_id` конверта — не секрет: по нём видно, каким ключом запись
        // зашифрована (нужно при ротации, ошибки сюда не попадают).
        tracing::debug!(
            key_id = config
                .get(KEY_KEY_ID)
                .and_then(|id| id.as_str())
                .unwrap_or_default(),
            "calendar.sync: config расшифрован из конверта"
        );
        let plain: Value = serde_json::from_slice(&opened)
            .map_err(|_| SyncError::Config("содержимое конверта не JSON".to_owned()))?;
        return params_from_plain(&plain, folder);
    }

    params_from_plain(config, folder)
}

/// Собрать параметры из открытого JSON (`{"base_url","username","secret"}`).
fn params_from_plain(plain: &Value, folder: &str) -> Result<ConnectionParams, SyncError> {
    let base_url = plain
        .get(KEY_BASE_URL)
        .and_then(Value::as_str)
        .filter(|url| !url.trim().is_empty())
        .ok_or_else(|| SyncError::Config("нет base_url".to_owned()))?;
    let mut params = ConnectionParams::new(base_url, folder);
    params.username = plain
        .get(KEY_USERNAME)
        .and_then(Value::as_str)
        .map(str::to_owned);
    params.secret = plain
        .get(KEY_SECRET)
        .and_then(Value::as_str)
        .map(str::to_owned);
    Ok(params)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Ключ 32 байта для испытаний (в репозитории секретов нет — фикстура).
    const TEST_KEY: [u8; 32] = [7u8; 32];

    fn keyring() -> Keyring {
        let key = crate::crypto::envelope::EnvelopeKey::new("test", &TEST_KEY).expect("ключ");
        Keyring::new(key)
    }

    #[test]
    fn plain_config_gives_params_and_folder_from_row() {
        let config = json!({"base_url": "https://caldav.example.com", "username": "me@example.com",
                            "secret": "app-pass"});
        let params = params_from_config(&config, "/tasks", None).expect("параметры");
        assert_eq!(params.base_url, "https://caldav.example.com");
        assert_eq!(params.folder, "/tasks");
        assert_eq!(params.username.as_deref(), Some("me@example.com"));
        assert_eq!(params.secret.as_deref(), Some("app-pass"));
    }

    #[test]
    fn envelope_config_is_opened_with_keyring() {
        let inner = json!({"base_url": "https://caldav.icloud.com", "secret": "app-pass"});
        let sealed = keyring()
            .seal(serde_json::to_vec(&inner).expect("json").as_slice())
            .expect("шифрование");
        let config = json!({"v": 1, "key_id": "test", "blob": BASE64.encode(&sealed)});

        let params = params_from_config(&config, "/tasks", Some(&keyring())).expect("параметры");
        assert_eq!(params.base_url, "https://caldav.icloud.com");
        assert_eq!(params.secret.as_deref(), Some("app-pass"));
    }

    #[test]
    fn envelope_without_keyring_is_an_explicit_refusal() {
        let config = json!({"v": 1, "key_id": "test", "blob": BASE64.encode("что-то".as_bytes())});
        let err = params_from_config(&config, "/tasks", None).expect_err("отказ");
        assert!(matches!(err, SyncError::Config(_)));
        assert!(
            !err.to_string().contains("что-то"),
            "текст ошибки не несёт содержимого конверта"
        );
    }

    #[test]
    fn config_without_base_url_and_blob_is_a_refusal() {
        let err = params_from_config(&json!({}), "/tasks", None).expect_err("отказ");
        assert!(matches!(err, SyncError::Config(_)));
    }

    #[test]
    fn unsupported_envelope_version_is_a_refusal() {
        let config = json!({"v": 99, "key_id": "test", "blob": "AAAA"});
        let err = params_from_config(&config, "/tasks", Some(&keyring())).expect_err("отказ");
        assert!(err.to_string().contains("99"), "в отказе названа версия");
    }
}
