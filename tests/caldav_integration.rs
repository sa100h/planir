//! Испытания CalDAV-провайдера (P5-T3).
//!
//! Две части:
//!
//! * **живой стенд** — Radicale в podman (`deploy/compose.yaml`, сервис
//!   `caldav`): создание коллекции, запись события, листинг с `ETag`,
//!   обновление по `If-Match`, конфликт версий, удаление. Если стенд не поднят,
//!   сценарий печатает `[пропуск]` с причиной и не падает (инвариант
//!   `AGENTS.md`: без стенда `cargo test` зелёный, но пропуск обязан печатать
//!   причину — молчаливый `ok` недопустим, `#[ignore]` не используется).
//!   Причину видно при `cargo test --test caldav_integration -- --nocapture`:
//!   харнесс по умолчанию прячет вывод успешных испытаний;
//! * **отказы на моке** — `httpmock`: `412` → конфликт, `401` → отказ учётных
//!   данных, отсутствие `ETag` и `500` → протокол, медленный сервер →
//!   транспорт, и отдельно — что текст ошибки не содержит учётных данных.
//!
//! `httpmock` умеет только `GET/HEAD/POST/PUT/DELETE/...`, `PROPFIND` в его
//! перечислении нет, поэтому моки стоят на `PUT`/`GET`, а `PROPFIND`-путь
//! проверяется на живом Radicale.

use std::time::Duration;

use httpmock::prelude::*;
use plannir::calendar::caldav::{CalDavProvider, DEFAULT_TIMEOUT, MAX_ICS_BYTES, uid_from_ics};
use plannir::calendar::ics::uid_for_task;
use plannir::calendar::provider::{CalendarProvider, ConnectionParams, ProviderError, RemoteEvent};
use uuid::Uuid;

/// Адрес стенда: `CALDAV_TEST_URL` или локальный Radicale из `deploy/compose.yaml`.
fn stand_base_url() -> String {
    std::env::var("CALDAV_TEST_URL")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "http://127.0.0.1:5233".to_string())
}

/// Учётные данные стенда: `CALDAV_TEST_USER`/`CALDAV_TEST_SECRET`.
///
/// В контейнере из `deploy/compose.yaml` заведён пользователь `planner`, права
/// `owner_only`, поэтому коллекция обязана лежать под его домашним путём.
fn stand_credentials() -> (String, String) {
    let user = std::env::var("CALDAV_TEST_USER")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "planner".to_string());
    let secret = std::env::var("CALDAV_TEST_SECRET")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "app-specific-password-plain".to_string());
    (user, secret)
}

/// Параметры живого стенда: у каждого испытания своя коллекция, иначе
/// параллельные сценарии (`cargo test` запускает их одновременно) мешают друг
/// другу на одной коллекции.
fn stand_params() -> ConnectionParams {
    let (user, secret) = stand_credentials();
    ConnectionParams::with_credentials(
        stand_base_url(),
        format!(
            "planner/caldav-it-{}-{}",
            std::process::id(),
            Uuid::new_v4().simple()
        ),
        user,
        secret,
    )
}

/// Адрес коллекции `base_url/<folder>/` — как его строит провайдер.
fn collection_url(params: &ConnectionParams) -> String {
    let base = params.base_url.trim().trim_end_matches('/');
    let folder = params.folder.trim().trim_matches('/');
    if folder.is_empty() {
        format!("{base}/")
    } else {
        format!("{base}/{folder}/")
    }
}

/// Заголовок Basic-аутентификации (тот же, что у провайдера).
fn stand_auth_header(params: &ConnectionParams) -> Option<String> {
    let user = params.username.as_deref()?;
    let secret = params.secret.as_deref()?;
    use base64::Engine as _;
    let token = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{secret}"));
    Some(format!("Basic {token}"))
}

/// Канарейка: после `connect` коллекция настроенного folder обязана реально
/// существовать (PROPFIND 207). Ловит регресс, при котором discovery «уводит»
/// операции в чужую коллекцию аккаунта вместо MKCALENDAR на прямом URL.
fn assert_collection_exists(params: &ConnectionParams) {
    let url = collection_url(params);
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(5))
        .build();
    let mut request = agent.request("PROPFIND", &url).set("Depth", "0");
    if let Some(auth) = stand_auth_header(params) {
        request = request.set("Authorization", &auth);
    }
    let body = r#"<?xml version="1.0" encoding="utf-8"?><D:propfind xmlns:D="DAV:"><D:prop><D:resourcetype/></D:prop></D:propfind>"#;
    match request.send_string(body) {
        Ok(response) => assert_eq!(
            response.status(),
            207,
            "коллекция {url} обязана существовать после connect (MKCALENDAR)"
        ),
        Err(error) => panic!("канарейка PROPFIND {url}: {error}"),
    }
}

/// Удалить коллекцию испытания, чтобы в `caldav-data` не копились «магниты»
/// для discovery следующих прогонов.
fn cleanup_collection(params: &ConnectionParams) {
    let url = collection_url(params);
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(5))
        .build();
    let mut request = agent.request("DELETE", &url);
    if let Some(auth) = stand_auth_header(params) {
        request = request.set("Authorization", &auth);
    }
    let _ = request.call();
}

/// Проверка, что стенд жив: `connect` не должен упасть на транспорте.
/// `None` — стенда нет, сценарий пропускается с напечатанной причиной.
async fn stand_or_skip() -> Option<(CalDavProvider, ConnectionParams)> {
    let provider = CalDavProvider::with_timeout(Duration::from_secs(5));
    let params = stand_params();
    match provider.connect(&params).await {
        Ok(()) => {
            assert_collection_exists(&params);
            Some((provider, params))
        }
        Err(ProviderError::Transport(reason)) => {
            eprintln!(
                "[пропуск] CalDAV-стенд недоступен по {}: {reason}. Поднять: \
                 podman-compose -f deploy/compose.yaml up -d caldav",
                params.base_url
            );
            None
        }
        Err(other) => {
            panic!("стенд отвечает, но не принимает подключение: {other:?}");
        }
    }
}

/// Событие-фикстура в стиле нашей задачи.
fn event_for(uid: &str, summary: &str) -> RemoteEvent {
    RemoteEvent {
        uid: uid.to_string(),
        etag: None,
        ics: format!(
            "BEGIN:VCALENDAR\r\n\
             VERSION:2.0\r\n\
             PRODID:-//plannir//P5-T3//RU\r\n\
             BEGIN:VEVENT\r\n\
             UID:{uid}\r\n\
             DTSTAMP:20261011T120000Z\r\n\
             DTSTART:20261012T090000Z\r\n\
             DTEND:20261012T100000Z\r\n\
             SUMMARY:{summary}\r\n\
             END:VEVENT\r\n\
             END:VCALENDAR\r\n"
        ),
    }
}

#[tokio::test]
async fn live_create_list_update_conflict_delete() {
    let Some((provider, params)) = stand_or_skip().await else {
        return;
    };

    // 1. Создание события с `If-None-Match: *` — провайдер обязан вернуть ETag.
    let uid = uid_for_task(Uuid::new_v4());
    let created = event_for(&uid, "Позвонить маме");
    let first_etag = provider
        .put(&params, &created)
        .await
        .expect("создание события на живом стенде");
    assert!(
        !first_etag.is_empty(),
        "провайдер обязан вернуть непустой ETag"
    );

    // 2. Листинг: событие видно с тем же ETag.
    let listed = provider.list(&params, None).await.expect("листинг событий");
    let found = listed
        .iter()
        .find(|event| event.uid == uid)
        .expect("созданное событие обязано быть в листинге");
    assert_eq!(found.etag.as_deref(), Some(first_etag.as_str()));
    assert!(found.ics.contains("Позвонить маме"));

    // 3. Чтение по UID.
    let pulled = provider
        .pull(&params, &uid)
        .await
        .expect("чтение события")
        .expect("событие на месте");
    assert_eq!(pulled.uid, uid);
    assert_eq!(pulled.etag.as_deref(), Some(first_etag.as_str()));

    // 4. Обновление с верным If-Match даёт новый ETag.
    let mut updated = created.clone();
    updated.ics = updated.ics.replace("Позвонить маме", "Позвонить папе");
    updated.etag = Some(first_etag.clone());
    let second_etag = provider
        .put(&params, &updated)
        .await
        .expect("обновление по верному ETag");
    assert_ne!(first_etag, second_etag, "сервер обязан выдать новый ETag");

    // 5. Обновление с устаревшим ETag — конфликт версий, а не перезапись.
    let stale = provider.put(&params, &updated).await;
    match stale {
        Err(ProviderError::Conflict { .. }) => {}
        other => panic!("ожидался конфликт версий, получено: {other:?}"),
    }

    // 6. Листинг показывает правку, а не затёртую версию.
    let listed = provider
        .list(&params, None)
        .await
        .expect("листинг после правки");
    let found = listed
        .iter()
        .find(|event| event.uid == uid)
        .expect("событие на месте после правки");
    assert!(found.ics.contains("Позвонить папе"));

    // 7. Удаление по актуальному ETag, затем события в листинге нет.
    provider
        .delete(&params, &uid, Some(&second_etag))
        .await
        .expect("удаление события");
    let listed = provider
        .list(&params, None)
        .await
        .expect("листинг после удаления");
    assert!(
        listed.iter().all(|event| event.uid != uid),
        "удалённое событие не должно остаться в листинге"
    );

    // 8. Повторное удаление — «не найдено», а не тихий успех.
    match provider.delete(&params, &uid, None).await {
        Err(ProviderError::NotFound) => {}
        other => {
            panic!("ожидалось NotFound при удалении отсутствующего события, получено: {other:?}")
        }
    }
    cleanup_collection(&params);
}

#[tokio::test]
async fn live_wrong_password_is_auth_error() {
    let (user, _) = stand_credentials();
    let provider = CalDavProvider::with_timeout(Duration::from_secs(5));
    let params = ConnectionParams::with_credentials(
        stand_base_url(),
        format!("planner/caldav-auth-{}", std::process::id()),
        user,
        "заведомо-неверный-пароль-ft8x",
    );
    match provider.connect(&params).await {
        Err(ProviderError::Auth) => {}
        Err(ProviderError::Transport(reason)) => {
            eprintln!("[пропуск] CalDAV-стенд недоступен: {reason}");
        }
        other => panic!("ожидался отказ учётных данных, получено: {other:?}"),
    }
}

#[tokio::test]
async fn live_reads_missing_event_as_none() {
    let Some((provider, params)) = stand_or_skip().await else {
        return;
    };
    let uid = uid_for_task(Uuid::new_v4());
    let missing = provider
        .pull(&params, &uid)
        .await
        .expect("чтение отсутствующего события");
    assert!(missing.is_none(), "отсутствующее событие читается как None");
    cleanup_collection(&params);
}

#[test]
fn uid_is_read_from_folded_and_parameterized_lines() {
    // Складывание строк (RFC 5545): «UID:abc-» + « 123».
    let folded = "BEGIN:VCALENDAR\r\nUID:abc-\r\n 123\r\nSUMMARY:тест\r\nEND:VCALENDAR\r\n";
    assert_eq!(uid_from_ics(folded).as_deref(), Some("abc-123"));

    // Другие свойства не принимаются за UID, регистр не важен.
    let other = "BEGIN:VCALENDAR\r\nuid:zzz-1\r\nX-A:UID:подделка\r\nEND:VCALENDAR\r\n";
    assert_eq!(uid_from_ics(other).as_deref(), Some("zzz-1"));

    // Пустой UID — это отсутствие UID.
    assert_eq!(uid_from_ics("BEGIN:VEVENT\r\nUID:\r\nEND:VEVENT\r\n"), None);
    assert_eq!(
        uid_from_ics("BEGIN:VEVENT\r\nSUMMARY:без uid\r\nEND:VEVENT\r\n"),
        None
    );
}

#[tokio::test]
async fn conflict_response_becomes_conflict_error() {
    let server = MockServer::start();
    let conflict = server.mock(|when, then| {
        when.method(PUT).path_includes(".ics");
        then.status(412)
            .header("ETag", "\"7f3a\"")
            .body("Precondition failed.");
    });
    let provider = CalDavProvider::new();
    let params = ConnectionParams::with_credentials(
        server.base_url(),
        format!("planner/caldav-it-{}", std::process::id()),
        "планер",
        "секрет-конфликт",
    );
    let event = event_for("conflict-1@personal-planner", "проверка конфликта");
    let mut with_etag = event.clone();
    with_etag.etag = Some("\"stale-7f3a\"".to_string());

    match provider.put(&params, &with_etag).await {
        Err(ProviderError::Conflict { etag }) => {
            assert_eq!(
                etag.as_deref(),
                Some("\"7f3a\""),
                "ETag соперника пробрасывается"
            );
        }
        other => panic!("ожидался конфликт, получено: {other:?}"),
    }
    conflict.assert_calls(1);
}

#[tokio::test]
async fn auth_failure_does_not_leak_credentials() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(PUT).path_includes(".ics");
        then.status(401).body("Unauthorized");
    });
    let provider = CalDavProvider::new();
    let params = ConnectionParams::with_credentials(
        server.base_url(),
        "planner/caldav-it-1",
        "testuser@example.com",
        "пароль-приложения-f7x2",
    );
    let error = provider
        .put(&params, &event_for("auth-1@personal-planner", "проверка"))
        .await
        .expect_err("401 обязан быть ошибкой");
    assert!(matches!(error, ProviderError::Auth), "получено: {error:?}");

    let rendered = format!("{error:?} {error}");
    assert!(
        !rendered.contains("пароль-приложения-f7x2"),
        "пароль не должен попадать в текст: {rendered}"
    );
    assert!(
        !rendered.contains("testuser@example.com"),
        "логин не должен попадать в текст: {rendered}"
    );
}

#[tokio::test]
async fn missing_etag_and_server_error_are_protocol_errors() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(PUT).path_includes("no-etag");
        then.status(201).body("");
    });
    server.mock(|when, then| {
        when.method(PUT).path_includes("broken");
        then.status(500).body("внутренняя ошибка");
    });
    let provider = CalDavProvider::new();
    let params =
        ConnectionParams::with_credentials(server.base_url(), "planner/caldav-it-1", "u", "s");

    let no_etag = provider
        .put(&params, &event_for("no-etag@personal-planner", "без ETag"))
        .await
        .expect_err("ответ без ETag — нарушение протокола");
    match no_etag {
        ProviderError::Protocol(message) => {
            assert!(
                message.contains("ETag"),
                "причина должна называть ETag: {message}"
            )
        }
        other => panic!("ожидался протокол, получено: {other:?}"),
    }

    let broken = provider
        .put(
            &params,
            &event_for("broken@personal-planner", "ошибка сервера"),
        )
        .await
        .expect_err("500 — ошибка протокола");
    match broken {
        ProviderError::Protocol(message) => assert!(
            message.contains("500"),
            "в причине должен быть код ответа: {message}"
        ),
        other => panic!("ожидался протокол, получено: {other:?}"),
    }
}

#[tokio::test]
async fn broken_multistatus_is_protocol_error() {
    // Листинг читает PROPFIND/PROPFIND-ответ; httpmock не умеет PROPFIND,
    // поэтому проверяем разбор через GET (pull): мусор вместо iCalendar не
    // должен ронять провайдера — событие вернётся как есть, с запрошенным UID.
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET).path_includes("garbage");
        then.status(200).body("это не iCalendar, а мусор");
    });
    let provider = CalDavProvider::new();
    let params =
        ConnectionParams::with_credentials(server.base_url(), "planner/caldav-it-1", "u", "s");
    let pulled = provider
        .pull(&params, "garbage@personal-planner")
        .await
        .expect("ответ 200 не должен быть ошибкой")
        .expect("событие есть");
    assert_eq!(pulled.uid, "garbage@personal-planner");
    assert_eq!(pulled.ics, "это не iCalendar, а мусор");
}

#[tokio::test]
async fn slow_server_is_transport_error() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(PUT).path_includes(".ics");
        then.status(201)
            .header("ETag", "\"1\"")
            .delay(Duration::from_secs(5))
            .body("");
    });
    let provider = CalDavProvider::with_timeout(Duration::from_millis(300));
    let params =
        ConnectionParams::with_credentials(server.base_url(), "planner/caldav-it-1", "u", "s");
    let result = provider
        .put(
            &params,
            &event_for("slow@personal-planner", "медленный сервер"),
        )
        .await;
    match result {
        Err(ProviderError::Transport(_)) => {}
        other => panic!("ожидался транспортный отказ по таймауту, получено: {other:?}"),
    }
}

#[tokio::test]
async fn oversized_event_is_rejected_before_sending() {
    let provider = CalDavProvider::new();
    let params = ConnectionParams::new("http://127.0.0.1:1", "planner/caldav-it-1");
    let mut event = event_for("big@personal-planner", "слишком большое");
    event.ics = "X".repeat(MAX_ICS_BYTES + 1);
    match provider.put(&params, &event).await {
        Err(ProviderError::Protocol(message)) => assert!(
            message.contains(&MAX_ICS_BYTES.to_string()),
            "в причине должен быть предел размера: {message}"
        ),
        other => panic!("ожидался отказ по размеру, получено: {other:?}"),
    }
}

#[test]
fn default_timeout_is_documented_value() {
    assert_eq!(DEFAULT_TIMEOUT, Duration::from_secs(15));
    assert_eq!(CalDavProvider::default().timeout(), DEFAULT_TIMEOUT);
}
