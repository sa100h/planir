//! P8-T2 · испытания маскирования персональных данных в логах.
//!
//! Проверяется не «функция вызвана», а результат: в перехваченном выводе
//! `tracing` нет ни сырого Telegram-идентификатора, ни адреса почты, ни
//! расшифровки голоса — и при этом не потерян контекст запроса (`request_id` со
//! span'а). Второе так же важно: маскирование, которое ломает журнал, в проде
//! отключат.

use std::io;
use std::sync::{Arc, Mutex};

use plannir::telemetry::mask::{MaskedFormat, Masker, REDACTED};
use tracing_subscriber::fmt::MakeWriter;

/// Тестовый писатель: лог перехватывается в память.
#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Vec<u8>>>);

impl Buffer {
    /// Накопленный вывод.
    fn contents(&self) -> String {
        // Отравленный мьютекс в испытании не мешает прочитать то, что записали.
        let guard = self.0.lock().unwrap_or_else(|err| err.into_inner());
        String::from_utf8_lossy(&guard).into_owned()
    }
}

impl io::Write for Buffer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut guard = self.0.lock().unwrap_or_else(|err| err.into_inner());
        guard.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Buffer {
    type Writer = Self;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// Служебное событие с персональными данными — ровно те поля, что есть в коде.
fn emit_event(tg_id: i64) {
    tracing::warn!(
        tg_user_id = tg_id,
        chat_id = tg_id,
        email = "testuser@example.com",
        transcript = "позвонить маме",
        status = 403,
        "доступ отклонён"
    );
}

#[test]
fn masker_hides_uid_email_and_text() {
    let masker = Masker::new(Some("test-salt"));
    assert!(masker.has_salt());

    let masked = masker.uid(123_456_789);
    assert!(!masked.contains("123456789"), "сырой id в маске: {masked}");
    assert_eq!(
        masked,
        masker.uid(123_456_789),
        "маска устойчива: одинаковый id — одинаковый псевдоним"
    );
    assert_ne!(
        masked,
        masker.uid(987_654_321),
        "разные id дают разные псевдонимы (иначе корреляция бесполезна)"
    );
    assert!(masked.starts_with("u_"), "префикс отличает маску от числа");

    let email = masker.email("testuser@example.com");
    assert_eq!(
        email, "i***@example.com",
        "домен нужен для диагностики доставки"
    );
    assert!(
        !email.contains("testuser"),
        "локальная часть скрыта: {email}"
    );

    let text = masker.text("позвонить маме");
    assert!(text.starts_with(REDACTED));
    assert!(!text.contains("маме"), "содержимое не логируется: {text}");
    assert!(text.contains("симв."), "длина сохраняется для диагностики");
}

#[test]
fn masker_without_salt_truncates() {
    let masker = Masker::new(None);
    assert!(!masker.has_salt());
    assert_eq!(
        masker.uid(912_345_678),
        "u_***678",
        "без соли остаётся усечение — последние три цифры"
    );
    assert!(!masker.uid(912_345_678).contains("912345678"));

    // Соль из пробелов — это отсутствие соли, а не «маска с пустым ключом».
    assert!(!Masker::new(Some("   ")).has_salt());
}

#[test]
fn known_field_names_are_covered() {
    for field in [
        "tg_user_id",
        "chat_id",
        "email",
        "transcript",
        "text",
        "title",
    ] {
        assert!(
            Masker::is_sensitive_field(field),
            "поле {field} обязано маскироваться"
        );
    }
    assert!(!Masker::is_sensitive_field("request_id"));
    assert!(!Masker::is_sensitive_field("path"));

    let masker = Masker::new(Some("test-salt"));
    assert_eq!(
        masker.mask_field("path", "/api/v1/me"),
        "/api/v1/me",
        "служебные поля не трогаем"
    );
    assert!(masker.mask_field("chat_id", "123456789").starts_with("u_"));
    assert!(
        masker
            .mask_field("tg_user_id", "не-число")
            .starts_with(REDACTED),
        "неожидаемое значение тоже не уходит открытым"
    );
}

#[test]
fn json_output_has_no_pii_and_keeps_request_id() {
    const TG_ID: i64 = 987_654_321;
    let buffer = Buffer::default();
    let subscriber = tracing_subscriber::fmt()
        .event_format(MaskedFormat::new(
            Arc::new(Masker::new(Some("test-salt"))),
            true,
        ))
        .with_writer(buffer.clone())
        .finish();

    tracing::subscriber::with_default(subscriber, || {
        let span = tracing::info_span!(
            "http",
            request_id = %"req-1",
            method = "POST",
            path = "/api/v1/me"
        );
        let _entered = span.enter();
        emit_event(TG_ID);
    });

    let output = buffer.contents();
    assert!(
        !output.contains(&TG_ID.to_string()),
        "сырой Telegram id в логе: {output}"
    );
    assert!(
        !output.contains("testuser@example.com"),
        "почта в логе: {output}"
    );
    assert!(
        !output.contains("позвонить маме"),
        "транскрипт в логе: {output}"
    );

    assert!(output.contains(REDACTED), "маска текста на месте: {output}");
    assert!(output.contains("i***@example.com"), "маска почты: {output}");
    assert!(
        output.contains("\"status\":\"403\""),
        "служебные поля сохраняются: {output}"
    );
    assert!(
        output.contains("req-1"),
        "request_id потерялся — журнал стал бесполезен: {output}"
    );
    assert!(
        output.contains("api/v1/me"),
        "путь запроса потерялся: {output}"
    );
}

#[test]
fn pretty_output_also_masks() {
    const TG_ID: i64 = 123_456_789;
    let buffer = Buffer::default();
    let subscriber = tracing_subscriber::fmt()
        .event_format(MaskedFormat::new(
            Arc::new(Masker::new(Some("test-salt"))),
            false,
        ))
        .with_writer(buffer.clone())
        .finish();

    tracing::subscriber::with_default(subscriber, || emit_event(TG_ID));

    let output = buffer.contents();
    assert!(!output.contains(&TG_ID.to_string()), "сырой id: {output}");
    assert!(!output.contains("позвонить маме"), "транскрипт: {output}");
    assert!(output.contains(REDACTED));
}
