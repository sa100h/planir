//! P4-T3: испытания STT-адаптера (`src/voice/stt`).
//!
//! HTTP-провайдер имитируется `httpmock` — сеть не нужна. Временные файлы
//! (`*.rs` с пробами) создавать здесь запрещено: `cargo clippy --all-targets`
//! собирает каждый `tests/*.rs`.
//!
//! Правила оформления (фикстуры):
//! * два разных URL-адреса мока — чтобы мок-сопоставление было однозначным;
//!   httpmock выбирает мок из своей карты по порядку ключей, и два мока на
//!   одном пути с разными статусами — недетерминированно;
//! * аудиофикстура — 64 байта `\u{FF}FA\u{FF}FB` («испытательный сигнал»),
//!   MIME `audio/wav`; реальных битов звука нет и не нужно.
//! * повторное прогоняние: испытания не используют общие состояния
//!   (каждое поднимает свой мок-сервер), поэтому `cargo test --test stt_adapter`
//!   зелёное при любом числе повторных запусков.

use std::time::Duration;

use clap::Parser as _;
use httpmock::Method::POST;
use httpmock::MockServer;
use plannir::config::{Config, Secret};
use plannir::voice::stt::{
    LocalStt, OpenAiStt, SttError, SttProvider, SttProviderKind, transcribe_with_retry,
};

/// Аудиофикстура: 64 байта, MIME `audio/wav` (в белом списке `audio_part`).
fn audio_fixture() -> Vec<u8> {
    let mut buf = Vec::with_capacity(64);
    for _ in 0..16 {
        buf.extend_from_slice(&[0xFF, 0xFA, 0xFF, 0xFB]);
    }
    buf
}

/// STT-провайдер с адресом мока и таймаутом `timeout_secs`.
fn local_provider(base_url: &str, timeout_secs: u64) -> LocalStt {
    LocalStt::new(
        base_url.to_owned(),
        "test-model".to_owned(),
        "ru".to_owned(),
        Duration::from_secs(timeout_secs),
    )
}

/// Открытый провайдер с адресом мока, таймаутом и ключом.
fn openai_provider(base_url: &str, timeout_secs: u64, key: Option<&str>) -> OpenAiStt {
    OpenAiStt::new(
        base_url.to_owned(),
        "test-model".to_owned(),
        "ru".to_owned(),
        key.map(Secret::new),
        Duration::from_secs(timeout_secs),
    )
}

/// Тип ошибки по строке ("Permanent" | "Transient") — для читаемых assert-ов.
fn err_is(err: &SttError, variant: &str) -> bool {
    match err {
        SttError::Permanent(_) => variant == "Permanent",
        SttError::Transient(_) => variant == "Transient",
    }
}

/// 200: транскрипт возвращается, поле `provider` = "local".
#[tokio::test]
async fn stt_success_local() {
    let server = MockServer::start();
    let mock = server.mock(|when, then| {
        when.method(POST).path("/audio/transcriptions");
        then.status(200)
            .header("content-type", "application/json")
            .body(r#"{"text":"привет","language":"ru","duration":0.5}"#);
    });

    let provider = local_provider(&server.base_url(), 60);
    let transcript = transcribe_with_retry(&provider, &audio_fixture(), "audio/wav")
        .await
        .expect("успешная транскрипция");

    assert_eq!(transcript.text, "привет");
    assert_eq!(transcript.language.as_deref(), Some("ru"));
    assert_eq!(transcript.duration_secs, Some(0.5));
    assert_eq!(transcript.provider, "local");
    mock.assert_calls(1);
}

/// 200: поле `provider` = "openai" при внешнем провайдере.
#[tokio::test]
async fn stt_success_openai_marks_provider() {
    let server = MockServer::start();
    let mock = server.mock(|when, then| {
        when.method(POST).path("/audio/transcriptions");
        then.status(200)
            .header("content-type", "application/json")
            .body(r#"{"text":"ответ","language":"en","duration":1.25}"#);
    });

    let provider = openai_provider(&server.base_url(), 60, Some("fixture-key"));
    let transcript = transcribe_with_retry(&provider, &audio_fixture(), "audio/wav")
        .await
        .expect("успешная транскрипция");

    assert_eq!(transcript.provider, "openai");
    assert_eq!(transcript.text, "ответ");
    mock.assert_calls(1);
}

/// 401: перманентная ошибка, без повторных попыток.
#[tokio::test]
async fn stt_unauthorized_is_permanent_single_attempt() {
    let server = MockServer::start();
    let mock = server.mock(|when, then| {
        when.method(POST).path("/audio/transcriptions");
        then.status(401).body("unauthorized");
    });

    let provider = openai_provider(&server.base_url(), 60, Some("fixture-key"));
    let err = transcribe_with_retry(&provider, &audio_fixture(), "audio/wav")
        .await
        .expect_err("401 — это ошибка");

    assert!(
        err_is(&err, "Permanent"),
        "401 обязан быть Permanent, получено: {err:?}"
    );
    mock.assert_calls(1);
}

/// 429: временная ошибка, 3 попытки суммарно.
#[tokio::test]
async fn stt_rate_limited_is_transient_three_attempts() {
    let server = MockServer::start();
    let mock = server.mock(|when, then| {
        when.method(POST).path("/audio/transcriptions");
        then.status(429).body("slow down");
    });

    let provider = local_provider(&server.base_url(), 60);
    let err = transcribe_with_retry(&provider, &audio_fixture(), "audio/wav")
        .await
        .expect_err("429 — это ошибка");

    assert!(
        err_is(&err, "Transient"),
        "429 обязан быть Transient, получено: {err:?}"
    );
    mock.assert_calls(3);
}

/// Таймаут клиента > задержки мока: все 3 попытки — Transient.
#[tokio::test]
async fn stt_slow_provider_times_out_all_attempts() {
    let server = MockServer::start();
    let mock = server.mock(|when, then| {
        when.method(POST).path("/audio/transcriptions");
        then.status(200)
            .header("content-type", "application/json")
            .body(r#"{"text":"поздно"}"#)
            .delay(Duration::from_secs(3));
    });

    // Клиентский таймаут 1 с < задержка мока 3 с → каждая попытка тает.
    let provider = local_provider(&server.base_url(), 1);
    let err = transcribe_with_retry(&provider, &audio_fixture(), "audio/wav")
        .await
        .expect_err("таймаут — это ошибка");

    assert!(
        err_is(&err, "Transient"),
        "таймаут обязан быть Transient, получено: {err:?}"
    );
    mock.assert_calls(3);
}

/// 500 → 200: первый запрос бьётся в мок с 500 (Transient, 3 попытки),
/// затем мок удалён и опубликован мок с 200 — повторный вызов проходит.
///
/// Два разных `MockServer` — намеренно: порядок моков в httpmock неопределён,
/// а два мока на одном пути с разными статусами — недетерминированно (ТЗ шаг 5).
#[tokio::test]
async fn stt_transient_500_then_success() {
    // Фаза 1: постоянный 500 → 3 Transient-попытки.
    let failing = MockServer::start();
    let fail_mock = failing.mock(|when, then| {
        when.method(POST).path("/audio/transcriptions");
        then.status(500).body("internal error");
    });
    let failing_provider = local_provider(&failing.base_url(), 60);
    let err = transcribe_with_retry(&failing_provider, &audio_fixture(), "audio/wav")
        .await
        .expect_err("500 — это ошибка");
    assert!(
        err_is(&err, "Transient"),
        "500 обязан быть Transient, получено: {err:?}"
    );
    fail_mock.assert_calls(3);

    // Фаза 2: провайдер на втором адресе, мок с 200 — повторный вызов идёт.
    let healthy = MockServer::start();
    let ok_mock = healthy.mock(|when, then| {
        when.method(POST).path("/audio/transcriptions");
        then.status(200)
            .header("content-type", "application/json")
            .body(r#"{"text":"всё получилось"}"#);
    });
    let healthy_provider = local_provider(&healthy.base_url(), 60);
    let transcript = transcribe_with_retry(&healthy_provider, &audio_fixture(), "audio/wav")
        .await
        .expect("после восстановления провайдер отвечает");
    assert_eq!(transcript.text, "всё получилось");
    ok_mock.assert_calls(1);
}

/// 500 постоянно: 3 Transient-попытки, итог — Transient.
#[tokio::test]
async fn stt_persistent_500_is_transient_after_three_attempts() {
    let server = MockServer::start();
    let mock = server.mock(|when, then| {
        when.method(POST).path("/audio/transcriptions");
        then.status(500).body("always broken");
    });

    let provider = local_provider(&server.base_url(), 60);
    let err = transcribe_with_retry(&provider, &audio_fixture(), "audio/wav")
        .await
        .expect_err("500 — это ошибка");
    assert!(
        err_is(&err, "Transient"),
        "500 обязан быть Transient, получено: {err:?}"
    );
    mock.assert_calls(3);
}

/// 200 + пустой `text`: перманентная ошибка, 1 попытка.
#[tokio::test]
async fn stt_empty_text_is_permanent() {
    let server = MockServer::start();
    let mock = server.mock(|when, then| {
        when.method(POST).path("/audio/transcriptions");
        then.status(200)
            .header("content-type", "application/json")
            .body(r#"{"text":""}"#);
    });

    let provider = local_provider(&server.base_url(), 60);
    let err = transcribe_with_retry(&provider, &audio_fixture(), "audio/wav")
        .await
        .expect_err("пустой транскрипт — это ошибка");
    assert!(
        err_is(&err, "Permanent"),
        "пустой текст обязан быть Permanent, получено: {err:?}"
    );
    mock.assert_calls(1);
}

/// Без `STT_API_KEY` при `openai`: Permanent без паники, HTTP не подаётся.
#[tokio::test]
async fn stt_openai_without_key_is_permanent_no_http() {
    // Мок должен остаться без единого удара: ключ проверяется до запроса.
    let server = MockServer::start();
    let _untouched = server.mock(|when, then| {
        when.method(POST).path("/audio/transcriptions");
        then.status(200).body(r#"{"text":"незачем"}"#);
    });

    let provider = openai_provider(&server.base_url(), 60, None);
    let err = transcribe_with_retry(&provider, &audio_fixture(), "audio/wav")
        .await
        .expect_err("без ключа — Permanent без HTTP");
    assert!(
        err_is(&err, "Permanent"),
        "отсутствие ключа обязан быть Permanent, получено: {err:?}"
    );
    assert!(_untouched.calls() == 0, "HTTP-запрос не должен уходить");
}

/// 415 (Unsupported Media Type): перманентная ошибка, без повторных попыток.
#[tokio::test]
async fn stt_unsupported_media_type_is_permanent_single_attempt() {
    let server = MockServer::start();
    let mock = server.mock(|when, then| {
        when.method(POST).path("/audio/transcriptions");
        then.status(415).body("unsupported media type");
    });

    let provider = openai_provider(&server.base_url(), 60, Some("fixture-key"));
    let err = transcribe_with_retry(&provider, &audio_fixture(), "audio/wav")
        .await
        .expect_err("415 — это ошибка");

    assert!(
        err_is(&err, "Permanent"),
        "415 обязан быть Permanent, получено: {err:?}"
    );
    mock.assert_calls(1);
}

/// 404: перманентная ошибка (маршрут не найден — повтор не поможет), 1 попытка.
#[tokio::test]
async fn stt_not_found_is_permanent_single_attempt() {
    let server = MockServer::start();
    let mock = server.mock(|when, then| {
        when.method(POST).path("/audio/transcriptions");
        then.status(404).body("not found");
    });

    let provider = openai_provider(&server.base_url(), 60, Some("fixture-key"));
    let err = transcribe_with_retry(&provider, &audio_fixture(), "audio/wav")
        .await
        .expect_err("404 — это ошибка");

    assert!(
        err_is(&err, "Permanent"),
        "404 обязан быть Permanent, получено: {err:?}"
    );
    mock.assert_calls(1);
}

/// 408 (Request Timeout): временная ошибка (провайдер мог перезагрузиться), 3 попытки.
#[tokio::test]
async fn stt_request_timeout_is_transient_three_attempts() {
    let server = MockServer::start();
    let mock = server.mock(|when, then| {
        when.method(POST).path("/audio/transcriptions");
        then.status(408).body("request timeout");
    });

    let provider = openai_provider(&server.base_url(), 60, Some("fixture-key"));
    let err = transcribe_with_retry(&provider, &audio_fixture(), "audio/wav")
        .await
        .expect_err("408 — это ошибка");

    assert!(
        err_is(&err, "Transient"),
        "408 обязан быть Transient, получено: {err:?}"
    );
    mock.assert_calls(3);
}

/// Переключение провайдера **конфигом** (`STT_PROVIDER`): ветка `openai` берётся
/// из конфига вместе с адресом и ключом, дефолт — `local`.
///
/// Проверка дефолта гейтится `STT_PROVIDER` в окружении: `clap` с `env =`
/// перекрывает `default_value`, и на машине с выставленной переменной ожидание
/// «дефолт = local» было бы ложным.
#[tokio::test]
async fn stt_provider_switches_by_config() {
    let server = MockServer::start();
    let mock = server.mock(|when, then| {
        when.method(POST).path("/audio/transcriptions");
        then.status(200).body(r#"{"text":"из конфига"}"#);
    });

    let config = Config::parse_from([
        "plannir",
        "--database-url",
        "postgres://127.0.0.1:1/planner",
        "--stt-provider",
        "openai",
        "--stt-base-url",
        &server.base_url(),
        "--stt-api-key",
        "test-fixture-key",
    ]);
    let provider = SttProvider::from_config(&config);
    assert_eq!(
        provider.kind(),
        SttProviderKind::OpenAi,
        "STT_PROVIDER=openai обязан дать ветку OpenAi"
    );
    assert_eq!(provider.name(), "openai");

    // Адрес из конфига действительно доходит до клиента: мок отвечает.
    let transcript = transcribe_with_retry(&provider, &audio_fixture(), "audio/wav")
        .await
        .expect("провайдер из конфига обязан ответить");
    assert_eq!(transcript.text, "из конфига");
    assert_eq!(transcript.provider, "openai");
    mock.assert_calls(1);

    if std::env::var_os("STT_PROVIDER").is_none() {
        let default_config = Config::parse_from([
            "plannir",
            "--database-url",
            "postgres://127.0.0.1:1/planner",
        ]);
        let default_provider = SttProvider::from_config(&default_config);
        assert_eq!(
            default_provider.kind(),
            SttProviderKind::Local,
            "без STT_PROVIDER провайдер обязан быть локальным"
        );
        assert_eq!(default_provider.name(), "local");
    }
}

/// Ключ из конфига уходит заголовком `Authorization` и на локальном сервере
/// (дефект, найденный живой приёмкой P4-T6: закрытый ключом whisper-сервис
/// отвечал 401, потому что локальный провайдер не отправлял ключ вовсе).
#[tokio::test]
async fn stt_local_sends_configured_api_key() {
    let server = MockServer::start();
    let mock = server.mock(|when, then| {
        when.method(POST)
            .path("/audio/transcriptions")
            .header("authorization", "Bearer fixture-key");
        then.status(200)
            .header("content-type", "application/json")
            .body(r#"{"text":"с ключом"}"#);
    });

    let provider =
        local_provider(&server.base_url(), 60).with_api_key(Some(Secret::new("fixture-key")));
    let transcript = transcribe_with_retry(&provider, &audio_fixture(), "audio/wav")
        .await
        .expect("успешная транскрипция с ключом");

    assert_eq!(transcript.text, "с ключом");
    mock.assert_calls(1);
}

/// Связка ключа в конструкторе из конфига: задан — `Some`, не задан — `None`.
#[test]
fn stt_local_api_key_wiring_from_config() {
    let with_key = Config::parse_from([
        "plannir",
        "--database-url",
        "postgres://127.0.0.1:1/planner",
        "--stt-api-key",
        "fixture-key",
    ]);
    assert!(
        LocalStt::from_config(&with_key).api_key.is_some(),
        "STT_API_KEY задан — ключ обязан попасть в провайдер"
    );

    let without_key = Config::parse_from([
        "plannir",
        "--database-url",
        "postgres://127.0.0.1:1/planner",
    ]);
    assert!(
        LocalStt::from_config(&without_key).api_key.is_none(),
        "без STT_API_KEY заголовок не отправляется"
    );
}
