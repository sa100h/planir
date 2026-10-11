//! Испытания конверта AES-256-GCM (P5-T2) и интерфейса календарного провайдера.
//!
//! Требования карты: round-trip на разных размерах, свой `IV` на запись, подмена
//! любого байта → ошибка (не «почти правильные» данные), ротация ключа по
//! `key_id`, ключ не течёт в `Debug`, неверный ключ не разбирается молча.

use std::sync::Arc;

use plannir::calendar::provider::{
    CalendarProvider, ConnectionParams, ProviderError, ProviderFuture, RemoteEvent,
};
use plannir::crypto::envelope::{CryptoError, ENVELOPE_VERSION, EnvelopeKey, IV_BYTES, Keyring};
use tokio::sync::Mutex;

const KEY_A: [u8; 32] = [7u8; 32];
const KEY_B: [u8; 32] = [42u8; 32];

fn keyring() -> Keyring {
    Keyring::new(EnvelopeKey::new("2026-10-a", &KEY_A).expect("ключ 32 байта"))
}

/// Байты `IV` из конверта: `version || key_id_len || key_id || iv || ct`.
fn iv_of(blob: &[u8]) -> Vec<u8> {
    let key_id_len = blob[1] as usize;
    let start = 2 + key_id_len;
    blob[start..start + IV_BYTES].to_vec()
}

#[test]
fn round_trip_three_sizes() {
    let ring = keyring();

    for (name, size) in [
        ("ноль байт", 0usize),
        ("64 байта", 64),
        ("1 МиБ", 1024 * 1024),
    ] {
        let plaintext: Vec<u8> = (0..size).map(|index| (index % 251) as u8).collect();
        let blob = ring.seal(&plaintext).expect("шифрование проходит");

        assert!(
            blob.len() > plaintext.len(),
            "{name}: конверт длиннее данных (заголовок + IV + тег): {} против {}",
            blob.len(),
            plaintext.len()
        );

        let opened = ring.open(&blob).expect("расшифровка проходит");
        assert_eq!(opened, plaintext, "{name}: данные совпадают побайтно");
    }
}

#[test]
fn every_seal_has_its_own_iv() {
    let ring = keyring();
    let plaintext = "пароль приложения iCloud".as_bytes();

    let first = ring.seal(plaintext).expect("первое шифрование");
    let second = ring.seal(plaintext).expect("второе шифрование");

    assert_ne!(first, second, "два конверта одного текста различаются");
    assert_ne!(
        iv_of(&first),
        iv_of(&second),
        "IV разный на каждую запись: {:02x?} против {:02x?}",
        iv_of(&first),
        iv_of(&second)
    );
    assert_eq!(first[0], ENVELOPE_VERSION, "версия конверта в первом байте");
    assert_eq!(
        &first[2..2 + first[1] as usize],
        b"2026-10-a",
        "идентификатор ключа внутри конверта"
    );

    eprintln!(
        "два конверта одного текста: {:02x?} / {:02x?}",
        &first[..32.min(first.len())],
        &second[..32.min(second.len())]
    );
}

#[test]
fn any_tampered_byte_is_an_error_not_data() {
    let ring = keyring();
    let plaintext = "секрет подключения".as_bytes();
    let blob = ring.seal(plaintext).expect("шифрование");

    // Подмена байта шифротекста.
    for offset in [blob.len() - 1, blob.len() / 2] {
        let mut broken = blob.clone();
        broken[offset] ^= 0x01;
        assert!(
            matches!(ring.open(&broken), Err(CryptoError::Integrity)),
            "подмена байта {offset} даёт Integrity, получено {:?}",
            ring.open(&broken)
        );
    }

    // Подмена байта IV.
    let key_id_len = blob[1] as usize;
    let mut broken = blob.clone();
    broken[2 + key_id_len] ^= 0x80;
    assert!(
        matches!(ring.open(&broken), Err(CryptoError::Integrity)),
        "подмена IV — Integrity"
    );

    // Подмена идентификатора ключа → ключ не из связки.
    let mut broken = blob.clone();
    broken[2] = b'X';
    assert!(
        matches!(ring.open(&broken), Err(CryptoError::UnknownKeyId(_))),
        "подмена key_id — UnknownKeyId"
    );

    // Чужая версия.
    let mut broken = blob.clone();
    broken[0] = 99;
    assert!(
        matches!(ring.open(&broken), Err(CryptoError::UnsupportedVersion(99))),
        "чужая версия — UnsupportedVersion"
    );

    // Обрезка и мусор.
    assert!(
        matches!(ring.open(&blob[..15]), Err(CryptoError::Malformed(15))),
        "обрезанный конверт — Malformed с длиной"
    );
    assert!(
        matches!(ring.open(&[]), Err(CryptoError::Malformed(0))),
        "пустой вход — Malformed, а не паника"
    );

    // Другой ключ с тем же key_id.
    let other = Keyring::new(EnvelopeKey::new("2026-10-a", &KEY_B).expect("ключ"));
    assert!(
        matches!(other.open(&blob), Err(CryptoError::Integrity)),
        "чужой ключ — Integrity"
    );
}

#[test]
fn rotation_reads_old_records_and_writes_with_the_new_key() {
    let old = EnvelopeKey::new("2026-10-a", &KEY_A).expect("старый ключ");
    let new = EnvelopeKey::new("2026-11-b", &KEY_B).expect("новый ключ");

    let sealed_before = Keyring::new(EnvelopeKey::new("2026-10-a", &KEY_A).expect("ключ"))
        .seal("старый секрет".as_bytes())
        .expect("шифрование старым ключом");

    // После ротации: пишет новый, читает оба.
    let rotated = Keyring::new(new).with_key(old);
    assert_eq!(
        rotated
            .open(&sealed_before)
            .expect("старая запись читается"),
        "старый секрет".as_bytes()
    );
    assert_eq!(rotated.primary_key_id(), Some("2026-11-b"));
    assert_eq!(rotated.len(), 2, "в связке два ключа");

    let sealed_after = rotated
        .seal("новый секрет".as_bytes())
        .expect("шифрование новым");
    assert_eq!(
        &sealed_after[2..2 + sealed_after[1] as usize],
        b"2026-11-b",
        "новая запись подписана новым key_id"
    );

    // Ключа больше нет в связке — запись не читается, но ошибка внятная.
    let without_old = Keyring::new(EnvelopeKey::new("2026-11-b", &KEY_B).expect("ключ"));
    assert!(matches!(
        without_old.open(&sealed_before),
        Err(CryptoError::UnknownKeyId(id)) if id == "2026-10-a"
    ));
}

#[test]
fn debug_output_never_contains_the_key() {
    let key = EnvelopeKey::new("2026-10-a", &KEY_A).expect("ключ");
    let printed = format!("{key:?}");

    assert!(printed.contains("2026-10-a"), "key_id печатать можно");
    assert!(
        printed.contains("<скрыт>"),
        "ключ помечен скрытым: {printed}"
    );
    assert!(
        !printed.contains("07070707"),
        "шестнадцатеричный ключ не печатается: {printed}"
    );
    assert!(
        !printed.contains(&"7".repeat(32)),
        "повтор ключа не печатается: {printed}"
    );

    let ring = Keyring::new(key);
    let printed_ring = format!("{ring:?}");
    assert!(
        printed_ring.contains("<скрыты>") && !printed_ring.contains("07070707"),
        "связка ключей тоже скрывает материал: {printed_ring}"
    );
}

#[test]
fn bad_keys_are_refused_with_reasons() {
    assert!(matches!(
        EnvelopeKey::new("id", &[0u8; 16]),
        Err(CryptoError::KeyLength {
            got: 16,
            expected: 32
        })
    ));
    assert!(matches!(
        EnvelopeKey::new("", &KEY_A),
        Err(CryptoError::BadKeyId { len: 0, .. })
    ));
    assert!(matches!(
        EnvelopeKey::new("k".repeat(256), &KEY_A),
        Err(CryptoError::BadKeyId { len: 256, .. })
    ));
    assert!(matches!(
        EnvelopeKey::from_base64("id", "это не base64!!"),
        Err(CryptoError::KeyNotBase64)
    ));

    // Правильный base64 (32 байта) разбирается.
    let encoded = "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=";
    let key = EnvelopeKey::from_base64("2026-10-a", encoded).expect("base64 32 байта");
    assert_eq!(key.key_id(), "2026-10-a");

    // Пустая связка не шифрует молча.
    let empty = Keyring::default();
    assert!(empty.is_empty());
    assert!(matches!(
        empty.seal(b"x"),
        Err(CryptoError::UnknownKeyId(_))
    ));
}

/// Заглушка провайдера: проверяет, что трейт реализуем и живёт как
/// `Arc<dyn CalendarProvider>` — на это опирается P5-T3.
#[derive(Default)]
struct StubProvider {
    calls: Mutex<Vec<String>>,
}

impl CalendarProvider for StubProvider {
    fn connect<'a>(&'a self, params: &'a ConnectionParams) -> ProviderFuture<'a, ()> {
        Box::pin(async move {
            self.calls
                .lock()
                .await
                .push(format!("connect:{}", params.folder));
            Ok(())
        })
    }

    fn list<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        _since: Option<chrono::DateTime<chrono::Utc>>,
    ) -> ProviderFuture<'a, Vec<RemoteEvent>> {
        Box::pin(async move {
            self.calls.lock().await.push("list".to_owned());
            Ok(vec![RemoteEvent {
                uid: "6f1a1c9e-3b1e-4a5a-9c7d-2b0f4e6a8c11@personal-planner".to_owned(),
                etag: Some("\"1\"".to_owned()),
                ics: "BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n".to_owned(),
            }])
        })
    }

    fn put<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        event: &'a RemoteEvent,
    ) -> ProviderFuture<'a, String> {
        Box::pin(async move {
            self.calls.lock().await.push(format!("put:{}", event.uid));
            if event.etag.is_none() {
                return Ok("\"1\"".to_owned());
            }
            Err(ProviderError::Conflict {
                etag: Some("\"2\"".to_owned()),
            })
        })
    }

    fn delete<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        uid: &'a str,
        _etag: Option<&'a str>,
    ) -> ProviderFuture<'a, ()> {
        Box::pin(async move {
            self.calls.lock().await.push(format!("delete:{uid}"));
            Err(ProviderError::NotFound)
        })
    }

    fn pull<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        uid: &'a str,
    ) -> ProviderFuture<'a, Option<RemoteEvent>> {
        Box::pin(async move {
            self.calls.lock().await.push(format!("pull:{uid}"));
            Ok(None)
        })
    }
}

#[tokio::test]
async fn provider_trait_works_as_a_dynamic_object() {
    let provider: Arc<dyn CalendarProvider> = Arc::new(StubProvider::default());
    let params = ConnectionParams::with_credentials(
        "https://caldav.icloud.com",
        "personal",
        "user@example.com",
        "app-password-секрет",
    );

    provider.connect(&params).await.expect("подключение");
    let events = provider.list(&params, None).await.expect("список");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].etag.as_deref(), Some("\"1\""));

    let created = RemoteEvent {
        uid: events[0].uid.clone(),
        etag: None,
        ics: events[0].ics.clone(),
    };
    assert_eq!(
        provider.put(&params, &created).await.expect("создание"),
        "\"1\""
    );

    // Обновление с чужим ETag — конфликт, а не молчаливая перезапись.
    let updated = RemoteEvent {
        etag: Some("\"9\"".to_owned()),
        ..created
    };
    assert!(matches!(
        provider.put(&params, &updated).await,
        Err(ProviderError::Conflict { .. })
    ));
    assert!(matches!(
        provider.delete(&params, "нет-такого", None).await,
        Err(ProviderError::NotFound)
    ));
    assert!(
        provider
            .pull(&params, "нет-такого")
            .await
            .expect("чтение")
            .is_none()
    );

    // Секреты не печатаются: e-mail и пароль скрыты в Debug.
    let printed = format!("{params:?}");
    assert!(
        !printed.contains("user@example.com") && !printed.contains("app-password-секрет"),
        "учётные данные не должны попадать в Debug: {printed}"
    );
    assert!(
        printed.contains("<скрыт>"),
        "поля помечены скрытыми: {printed}"
    );
    assert!(
        printed.contains("personal"),
        "папку печатать можно: {printed}"
    );
}
