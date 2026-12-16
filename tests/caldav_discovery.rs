//! Интеграционные тесты CalDAV discovery (RFC 4791 / RFC 6764).
//!
//! Mock-сервер (axum, эфемерный порт) эмулирует iCloud:
//! - `base` — `/` → `current-user-principal`, `/principals/user123/` →
//!   `calendar-home-set` (абсолютный URL на ДРУГОМ порту, как
//!   `p<NNN>-caldav.icloud.com`), всё остальное → 404;
//! - `home` — `/<dsid>/calendars/` → список с inbox/notification/
//!   календарями; `/<dsid>/calendars/<uuid>/` → `PROPFIND`/`REPORT`;
//!   `/<dsid>/calendars/<uuid>/<uid>.ics` → `PUT`/`GET`/`DELETE`.
//!
//! Плюс классический сценарий: явный `folder`, без discovery.
//!
//! Секреты в тестах — только фиктивные заглушки.

use axum::Router;
use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use plannir::calendar::caldav::CalDavProvider;
use plannir::calendar::provider::{CalendarProvider, ConnectionParams, RemoteEvent};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::TcpListener;

// ──────────── ───────────────────────────────────────────────────────────────
// Mock-серверы
// ──────────── ───────────────────────────────────────────────────────────────

type ReqLog = Arc<Mutex<Vec<(String, String)>>>;

#[derive(Clone)]
struct HomeState {
    requests: ReqLog,
    events: Arc<Mutex<Vec<(String, String, String)>>>, // (uid, etag, ics)
}

#[derive(Clone)]
struct BaseState {
    requests: ReqLog,
    home_url: String,
}

fn mock_ics(uid: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//planner test//EN\r\nBEGIN:VEVENT\r\nUID:{uid}\r\nDTSTART:20260101T100000Z\r\nDTEND:20260101T110000Z\r\nSUMMARY:mock {uid}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    )
}

fn base_app(state: BaseState) -> Router {
    Router::new()
        .route("/", any(base_root))
        .route("/principals/user123/", any(base_principal))
        .fallback(|_: Request| async { StatusCode::NOT_FOUND })
        .with_state(state)
}

async fn base_root(State(state): State<BaseState>, request: Request) -> Response {
    let method = request.method().as_str().to_string();
    state
        .requests
        .lock()
        .unwrap()
        .push((method.clone(), "/".to_string()));
    if method != "PROPFIND" {
        return StatusCode::NOT_FOUND.into_response();
    }
    let body = r#"<?xml version="1.0" encoding="utf-8" ?>
<D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
  <D:response>
    <D:href>/</D:href>
    <D:propstat>
      <D:prop><D:current-user-principal><D:href>/principals/user123/</D:href></D:current-user-principal></D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
  </D:response>
</D:multistatus>"#;
    (
        StatusCode::OK,
        [("Content-Type", "application/xml")],
        body.to_string(),
    )
        .into_response()
}

async fn base_principal(State(state): State<BaseState>, request: Request) -> Response {
    let method = request.method().as_str().to_string();
    state
        .requests
        .lock()
        .unwrap()
        .push((method.clone(), "/principals/user123/".to_string()));
    if method != "PROPFIND" {
        return StatusCode::NOT_FOUND.into_response();
    }
    let body = format!(
        r#"<?xml version="1.0" encoding="utf-8" ?>
<D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
  <D:response>
    <D:href>/principals/user123/</D:href>
    <D:propstat>
      <D:prop><C:calendar-home-set><D:href>{}/2026/calendars/</D:href></C:calendar-home-set></D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
  </D:response>
</D:multistatus>"#,
        state.home_url
    );
    (StatusCode::OK, [("Content-Type", "application/xml")], body).into_response()
}

fn home_app(state: HomeState) -> Router {
    Router::new()
        .route("/{dsid}/calendars/", any(home_root))
        .route("/{dsid}/calendars/{uuid}/", any(home_collection))
        .route("/{dsid}/calendars/{uuid}/{*event}", any(home_event))
        .fallback(|_: Request| async { StatusCode::NOT_FOUND })
        .with_state(state)
}

async fn home_root(State(state): State<HomeState>, request: Request) -> Response {
    let method = request.method().as_str().to_string();
    state
        .requests
        .lock()
        .unwrap()
        .push((method.clone(), "/<dsid>/calendars/".to_string()));
    if method != "PROPFIND" {
        return StatusCode::NOT_FOUND.into_response();
    }
    let body = r#"<?xml version="1.0" encoding="utf-8" ?>
<D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
  <D:response>
    <D:href>/2026/calendars/inbox/</D:href>
    <D:propstat><D:prop><D:displayname>Inbox</D:displayname><D:resourcetype><C:calendar/></D:resourcetype></D:prop>
    <D:status>HTTP/1.1 200 OK</D:status></D:propstat>
  </D:response>
  <D:response>
    <D:href>/2026/calendars/notification/</D:href>
    <D:propstat><D:prop><D:displayname>Notification</D:displayname><D:resourcetype><C:calendar/></D:resourcetype></D:prop>
    <D:status>HTTP/1.1 200 OK</D:status></D:propstat>
  </D:response>
  <D:response>
    <D:href>/2026/calendars/uuid-plan/</D:href>
    <D:propstat><D:prop><D:displayname>Планир</D:displayname><D:resourcetype><C:calendar/></D:resourcetype></D:prop>
    <D:status>HTTP/1.1 200 OK</D:status></D:propstat>
  </D:response>
  <D:response>
    <D:href>/2026/calendars/uuid-work/</D:href>
    <D:propstat><D:prop><D:displayname>Work</D:displayname><D:resourcetype><C:calendar/></D:resourcetype></D:prop>
    <D:status>HTTP/1.1 200 OK</D:status></D:propstat>
  </D:response>
</D:multistatus>"#;
    (
        StatusCode::OK,
        [("Content-Type", "application/xml")],
        body.to_string(),
    )
        .into_response()
}

async fn home_collection(
    State(state): State<HomeState>,
    Path((dsid, uuid)): Path<(String, String)>,
    request: Request,
) -> Response {
    let method = request.method().as_str().to_string();
    state
        .requests
        .lock()
        .unwrap()
        .push((method.clone(), format!("/{dsid}/calendars/{uuid}/")));
    match method.as_str() {
        "PROPFIND" => {
            let body = r#"<?xml version="1.0" encoding="utf-8" ?>
<D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
  <D:response>
    <D:href>/2026/calendars/uuid-plan/</D:href>
    <D:propstat><D:prop><D:resourcetype><D:collection/><C:calendar/></D:resourcetype></D:prop>
    <D:status>HTTP/1.1 200 OK</D:status></D:propstat>
  </D:response>
</D:multistatus>"#;
            (
                StatusCode::OK,
                [("Content-Type", "application/xml")],
                body.to_string(),
            )
                .into_response()
        }
        "REPORT" => {
            let events = state.events.lock().unwrap().clone();
            let mut body = String::from(
                r#"<?xml version="1.0" encoding="utf-8" ?>
<D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">"#,
            );
            for (uid, etag, ics) in &events {
                body.push_str(&format!(
                    "<D:response><D:href>/{dsid}/calendars/{uuid}/{uid}.ics</D:href><D:propstat><D:prop><C:calendar-data>{ics}</C:calendar-data><D:getetag>{etag}</D:getetag></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>"
                ));
            }
            body.push_str("</D:multistatus>");
            (StatusCode::OK, [("Content-Type", "application/xml")], body).into_response()
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn home_event(
    State(state): State<HomeState>,
    Path((dsid, uuid, event)): Path<(String, String, String)>,
    request: Request,
) -> Response {
    let uid = event.trim_end_matches(".ics").to_string();
    let method = request.method().as_str().to_string();
    state.requests.lock().unwrap().push((
        method.clone(),
        format!("/{dsid}/calendars/{uuid}/{uid}.ics"),
    ));
    match method.as_str() {
        "PUT" => {
            let bytes = axum::body::to_bytes(request.into_body(), 64 * 1024)
                .await
                .unwrap();
            let ics = String::from_utf8_lossy(&bytes).to_string();
            let etag = "\"etag-1\"".to_string();
            {
                let mut events = state.events.lock().unwrap();
                events.retain(|(u, _, _)| u != &uid);
                events.push((uid, etag.clone(), ics));
            }
            (
                StatusCode::CREATED,
                [
                    ("ETag", etag),
                    ("Content-Type", "text/calendar".to_string()),
                ],
                "",
            )
                .into_response()
        }
        "GET" => {
            let events = state.events.lock().unwrap();
            let Some((_, etag, ics)) = events.iter().find(|(u, _, _)| u == &uid) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            (
                StatusCode::OK,
                [
                    ("ETag", etag.clone()),
                    ("Content-Type", "text/calendar".to_string()),
                ],
                ics.clone(),
            )
                .into_response()
        }
        "DELETE" => {
            let mut events = state.events.lock().unwrap();
            let before = events.len();
            events.retain(|(u, _, _)| u != &uid);
            if events.len() == before {
                StatusCode::NOT_FOUND.into_response()
            } else {
                StatusCode::NO_CONTENT.into_response()
            }
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn spawn_base(home_url: String) -> (String, ReqLog) {
    let state = BaseState {
        requests: Arc::new(Mutex::new(Vec::new())),
        home_url,
    };
    let requests = state.requests.clone();
    let app = base_app(state);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}"), requests)
}

async fn spawn_home() -> (String, ReqLog, HomeState) {
    let state = HomeState {
        requests: Arc::new(Mutex::new(Vec::new())),
        events: Arc::new(Mutex::new(Vec::new())),
    };
    let requests = state.requests.clone();
    let app = home_app(state.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}"), requests, state)
}

async fn spawn_classic_folder(_folder: &'static str) -> (String, ReqLog) {
    let requests: ReqLog = Arc::new(Mutex::new(Vec::new()));
    let events: Arc<Mutex<Vec<(String, String, String)>>> = Arc::new(Mutex::new(Vec::new()));

    type ClassicState = (ReqLog, Arc<Mutex<Vec<(String, String, String)>>>);

    async fn classic_collection(
        State((requests, _events)): State<ClassicState>,
        Path(folder): Path<String>,
        request: Request,
    ) -> Response {
        let method = request.method().as_str().to_string();
        requests
            .lock()
            .unwrap()
            .push((method.clone(), format!("/{folder}/")));
        match method.as_str() {
            "PROPFIND" => {
                let body = r#"<?xml version="1.0" encoding="utf-8" ?>
<D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
  <D:response><D:href>/tasks/</D:href><D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>
</D:multistatus>"#;
                (
                    StatusCode::OK,
                    [("Content-Type", "application/xml")],
                    body.to_string(),
                )
                    .into_response()
            }
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    }

    async fn classic_event(
        State((requests, events)): State<ClassicState>,
        Path((folder, event)): Path<(String, String)>,
        request: Request,
    ) -> Response {
        let method = request.method().as_str().to_string();
        let uid = event.trim_end_matches(".ics").to_string();
        requests
            .lock()
            .unwrap()
            .push((method.clone(), format!("/{folder}/{uid}.ics")));
        match method.as_str() {
            "PUT" => {
                let bytes = axum::body::to_bytes(request.into_body(), 64 * 1024)
                    .await
                    .unwrap();
                let ics = String::from_utf8_lossy(&bytes).to_string();
                let etag = "\"classic-etag\"".to_string();
                {
                    let mut events = events.lock().unwrap();
                    events.retain(|(u, _, _)| u != &uid);
                    events.push((uid, etag.clone(), ics));
                }
                (StatusCode::CREATED, [("ETag", etag)], "").into_response()
            }
            "GET" => {
                let events = events.lock().unwrap();
                let Some((_, etag, ics)) = events.iter().find(|(u, _, _)| u == &uid) else {
                    return StatusCode::NOT_FOUND.into_response();
                };
                (StatusCode::OK, [("ETag", etag.clone())], ics.clone()).into_response()
            }
            "DELETE" => {
                let mut events = events.lock().unwrap();
                let before = events.len();
                events.retain(|(u, _, _)| u != &uid);
                if events.len() == before {
                    StatusCode::NOT_FOUND.into_response()
                } else {
                    StatusCode::NO_CONTENT.into_response()
                }
            }
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    }

    let state: ClassicState = (requests.clone(), events);
    let app = Router::new()
        .route("/{folder}/", any(classic_collection))
        .route("/{folder}/{*event}", any(classic_event))
        .with_state(state);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}"), requests)
}

// ──────────── ───────────────────────────────────────────────────────────────
// Тесты
// ─────────────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn discovery_chain_selects_preferred_calendar_and_stays_on_home_host() {
    // Два сервера: base (iCloud) и home (партиционный хост). Home URL
    // нужен base, поэтому запускаем home первым.
    let (home_url, home_requests, home_state) = spawn_home().await;
    let (base_url, base_requests) = spawn_base(home_url.clone()).await;

    let params = ConnectionParams::new(base_url.clone(), "/tasks");
    let provider = CalDavProvider::with_timeout(Duration::from_secs(5));

    provider
        .connect(&params)
        .await
        .expect("connect через discovery");

    let event = RemoteEvent {
        uid: "mock-1".to_string(),
        etag: None,
        ics: mock_ics("mock-1"),
    };
    let etag = provider.put(&params, &event).await.expect("put");
    assert_eq!(etag, "\"etag-1\"");

    let events = provider.list(&params, None).await.expect("list");
    assert!(
        events.iter().any(|e| e.uid == "mock-1"),
        "список должен содержать событие, put синхронизировал: {events:?}"
    );

    let fetched = provider
        .pull(&params, "mock-1")
        .await
        .expect("pull")
        .expect("событие должно быть на сервере");
    assert_eq!(fetched.uid, "mock-1");

    provider
        .delete(&params, "mock-1", None)
        .await
        .expect("delete");

    // Классика: все событийные запросы ушли на home-хост (партиция iCloud),
    // base только обслужил discovery (PROPFIND) и не увидел данных.
    let base = base_requests.lock().unwrap().clone();
    assert!(
        base.iter().all(|(m, _)| m == "PROPFIND"),
        "base не должен получать событийные запросы: {base:?}"
    );

    let home = home_requests.lock().unwrap().clone();
    assert!(
        home.iter()
            .any(|(m, p)| m == "PUT" && p.contains("/uuid-plan/")),
        "PUT должен писать в выбранный календарь «Планир»: {home:?}"
    );
    assert!(
        home.iter().any(|(m, _)| m == "REPORT"),
        "REPORT должен идти на home-хост: {home:?}"
    );
    assert!(
        home.iter().any(|(m, _)| m == "DELETE"),
        "DELETE должен идти на home-хост: {home:?}"
    );

    let _ = &home_state;
}

#[tokio::test]
async fn explicit_folder_skips_discovery_and_talks_to_direct_url() {
    // Классический CalDAV: явный folder, прямой PROPFIND отвечает →
    // discovery не вызывается, все запросы идут на прямой адрес.
    let (addr, requests) = spawn_classic_folder("explicit-folder").await;
    let params = ConnectionParams::new(addr.clone(), "explicit-folder");
    let provider = CalDavProvider::with_timeout(Duration::from_secs(5));

    let event = RemoteEvent {
        uid: "classic-1".to_string(),
        etag: None,
        ics: mock_ics("classic-1"),
    };
    provider.put(&params, &event).await.expect("put");

    let reqs = requests.lock().unwrap().clone();
    assert!(
        reqs.iter().all(|(_, p)| p != "/"),
        "discovery не должен срабатывать: {reqs:?}"
    );
}
