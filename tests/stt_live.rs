//! P4-T6: живая приёмка STT на реальной русской речи.
//!
//! Испытание поднимает **настоящий** адаптер P4-T3 (`SttProvider`) и
//! обращается к развёрнутому whisper-сервису стенда (`deploy/compose.yaml`,
//! сервис `whisper`) — без моков. Адрес берётся из `STT_LIVE_BASE_URL`;
//! если переменная не задана или пуста, испытание печатает причину и
//! пропускается: `cargo test --workspace` без стенда обязан быть зелёным
//! (инвариант репозитория; `#[ignore]` запрещён).
//!
//! Прогон:
//! ```text
//! cd deploy && podman-compose up -d whisper
//! just stt-live                      # из корня репозитория
//! ```
//!
//! Фикстура `deploy/fixtures/ru-smoke.mp3` — синтезированная русская фраза
//! «Напомни мне позвонить маме завтра в шесть вечера» (происхождение файла —
//! `deploy/fixtures/README.md`). Текст транскрипта в логи не пишется:
//! печатается только в выводе испытания (ТЗ §12 запрещает транскрипты в логах
//! сервиса, здесь это отчёт приёмки).

use std::path::PathBuf;

use clap::Parser as _;
use plannir::config::Config;
use plannir::voice::stt::{SttProvider, transcribe_with_retry};

/// Адрес сервиса из окружения; `None` — испытание пропускается с напечатанной
/// причиной (инвариант репозитория: без стенда `cargo test` зелёный, но пропуск
/// обязан быть виден в выводе — молчаливый `ok` выглядит как пройденная проверка).
fn live_base_url() -> Option<String> {
    match std::env::var("STT_LIVE_BASE_URL") {
        Ok(url) if !url.trim().is_empty() => Some(url.trim().to_owned()),
        Ok(_) => {
            eprintln!(
                "[пропуск] STT_LIVE_BASE_URL пуст — живой whisper не задан; \
                 прогон: just stt-live"
            );
            None
        }
        Err(_) => {
            eprintln!(
                "[пропуск] STT_LIVE_BASE_URL не задан — живой whisper не задан; \
                 поднять: cd deploy && podman-compose up -d whisper; прогон: just stt-live"
            );
            None
        }
    }
}

/// Ключ сервиса: переменная окружения или dev-значение стенда.
fn live_api_key() -> String {
    std::env::var("STT_LIVE_API_KEY")
        .ok()
        .filter(|key| !key.trim().is_empty())
        .unwrap_or_else(|| "localdev-stt-key".to_owned())
}

/// Фикстура с русской фразой (mp3 → MIME `audio/mpeg` из белого списка).
fn fixture() -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("deploy/fixtures/ru-smoke.mp3");
    match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) => panic!(
            "фикстура {} недоступна: {err} (см. deploy/fixtures/README.md)",
            path.display()
        ),
    }
}

/// Конфиг адаптера: локальный провайдер и адрес живого сервиса.
fn live_config(base_url: &str, api_key: &str) -> Config {
    Config::parse_from([
        "plannir",
        "--database-url",
        "postgres://127.0.0.1:1/planner",
        "--stt-provider",
        "local",
        "--stt-base-url",
        base_url,
        "--stt-api-key",
        api_key,
        "--stt-language",
        "ru",
    ])
}

#[tokio::test]
async fn live_transcribes_russian_fixture() {
    let Some(base_url) = live_base_url() else {
        return;
    };
    let api_key = live_api_key();
    let provider = SttProvider::from_config(&live_config(&base_url, &api_key));
    let audio = fixture();

    let transcript = match transcribe_with_retry(&provider, &audio, "audio/mpeg").await {
        Ok(transcript) => transcript,
        Err(err) => panic!(
            "STT-сервис {base_url} не распознал фикстуру: {err} \
             (поднят ли сервис `whisper`: podman-compose ps)"
        ),
    };

    assert_eq!(transcript.provider, "local", "провайдер объявлен локальным");
    assert!(
        !transcript.text.trim().is_empty(),
        "транскрипт пуст — сервис ответил, но текста нет"
    );

    let text = transcript.text.to_lowercase();
    for word in ["позвонить", "маме", "завтра", "вечера"] {
        assert!(
            text.contains(word),
            "в транскрипте нет слова «{word}»: получено «{}»",
            transcript.text
        );
    }

    // Транскрипт печатается только по запросу (`--nocapture`): это отчёт
    // приёмки, а не лог сервиса.
    println!(
        "живой транскрипт ({} байт, язык {:?}): «{}»",
        audio.len(),
        transcript.language,
        transcript.text
    );
}

#[tokio::test]
async fn live_rejects_wrong_api_key() {
    let Some(base_url) = live_base_url() else {
        return;
    };
    let provider = SttProvider::from_config(&live_config(&base_url, "заведомо-неверный-ключ"));

    match transcribe_with_retry(&provider, &fixture(), "audio/mpeg").await {
        Err(err) => assert!(
            !err.is_transient(),
            "неверный ключ обязан быть перманентной ошибкой, получено: {err}"
        ),
        Ok(transcript) => panic!(
            "сервис {} принял неверный ключ и вернул «{}» — ключ не проверяется",
            base_url, transcript.text
        ),
    }
}
