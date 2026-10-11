//! CalDAV-провайдер (P5-T3).
//!
//! # Почему запросы сделаны поверх `ureq`, а не через `minicaldav`
//!
//! `minicaldav 0.8` умеет discovery и листинг, но его `save_event` собирает
//! `EventRef { etag: None, .. }` и не ставит `If-Match` — проверить версию
//! события через него нельзя, а именно на этом держится правило «наша задача
//! выигрывает, чужое изменение не затираем» в синхронизации (P5-T5). Ошибки у
//! него тоже плоские (`Error::Caldav(String)`), то есть код ответа приходится
//! разбирать из текста. Поэтому провайдер и читает, и пишет одним клиентом
//! (`ureq`), целиком контролируя заголовки и коды ответов.
//!
//! `ureq`, `url` и `xmltree` уже были в дереве транзитивно (через
//! `minicaldav`), так что новых пакетов не появилось; `minicaldav` остаётся в
//! зависимостях с P0.
//!
//! # Что не реализовано в этой версии
//!
//! * `since` в [`CalendarProvider::list`] игнорируется: CalDAV-дельта
//!   (`sync-token`) — отдельная работа, пока список отдаётся полностью, а
//!   решение «что изменилось» принимает синхронизация по `UID`/`ETag`.
//! * Создание коллекции умеет только `MKCALENDAR`; если хостинг этого не
//!   разрешает (например, iCloud без заведённого календаря), `connect`
//!   вернёт [`ProviderError::Protocol`] с кодом ответа — заводить календарь
//!   руками.
//!
//! # Секреты
//!
//! Логин и пароль уходят только в заголовок `Authorization`. Тексты ошибок
//! собираются из кода ответа и адреса коллекции, но не из учётных данных
//! (проверено испытанием `errors_do_not_leak_credentials`).

use std::time::Duration;

use chrono::{DateTime, Utc};
use url::Url;

use super::provider::{
    CalendarProvider, ConnectionParams, ProviderError, ProviderFuture, RemoteEvent,
};

/// Таймаут по умолчанию на подключение, чтение и запись.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);

/// Предел размера события: тот же, что у iCalendar-слоя (P5-T1).
pub const MAX_ICS_BYTES: usize = 1024 * 1024;

const PROPFIND_EXISTS: &str = r#"<?xml version="1.0" encoding="utf-8" ?>
<D:propfind xmlns:D="DAV:"><D:prop><D:resourcetype/></D:prop></D:propfind>"#;

/// Листинг идёт через `REPORT` + `calendar-query`: в `PROPFIND` Radicale
/// отвечает `404` на свойство `calendar-data` (проверено на стенде), а в
/// `REPORT` отдаёт и `getetag`, и сам iCalendar. Это же стандартный путь у
/// iCloud и Fastmail.
const REPORT_EVENTS: &str = r#"<?xml version="1.0" encoding="utf-8" ?>
<C:calendar-query xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
  <D:prop><D:getetag/><C:calendar-data/></D:prop>
  <C:filter>
    <C:comp-filter name="VCALENDAR"><C:comp-filter name="VEVENT"/></C:comp-filter>
  </C:filter>
</C:calendar-query>"#;

const MKCALENDAR_BODY: &str = r#"<?xml version="1.0" encoding="utf-8" ?>
<C:mkcalendar xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
  <D:set><D:prop><D:displayname>Планир</D:displayname></D:prop></D:set>
</C:mkcalendar>"#;

/// CalDAV-провайдер: iCloud, Radicale, Fastmail и любой сервер с CalDAV.
#[derive(Debug, Clone)]
pub struct CalDavProvider {
    timeout: Duration,
}

impl CalDavProvider {
    /// Провайдер с таймаутом по умолчанию (15 с).
    pub fn new() -> Self {
        Self {
            timeout: DEFAULT_TIMEOUT,
        }
    }

    /// Провайдер с явным таймаутом на каждую сетевую операцию.
    pub fn with_timeout(timeout: Duration) -> Self {
        Self { timeout }
    }

    /// Текущий таймаут.
    pub fn timeout(&self) -> Duration {
        self.timeout
    }
}

impl Default for CalDavProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl CalendarProvider for CalDavProvider {
    fn connect<'a>(&'a self, params: &'a ConnectionParams) -> ProviderFuture<'a, ()> {
        let timeout = self.timeout;
        let params = params.clone();
        Box::pin(blocking(move || connect_blocking(timeout, &params)))
    }

    fn list<'a>(
        &'a self,
        params: &'a ConnectionParams,
        _since: Option<DateTime<Utc>>,
    ) -> ProviderFuture<'a, Vec<RemoteEvent>> {
        let timeout = self.timeout;
        let params = params.clone();
        Box::pin(blocking(move || list_blocking(timeout, &params)))
    }

    fn put<'a>(
        &'a self,
        params: &'a ConnectionParams,
        event: &'a RemoteEvent,
    ) -> ProviderFuture<'a, String> {
        let timeout = self.timeout;
        let params = params.clone();
        let event = event.clone();
        Box::pin(blocking(move || put_blocking(timeout, &params, &event)))
    }

    fn delete<'a>(
        &'a self,
        params: &'a ConnectionParams,
        uid: &'a str,
        etag: Option<&'a str>,
    ) -> ProviderFuture<'a, ()> {
        let timeout = self.timeout;
        let params = params.clone();
        let uid = uid.to_string();
        let etag = etag.map(str::to_string);
        Box::pin(blocking(move || {
            delete_blocking(timeout, &params, &uid, etag.as_deref())
        }))
    }

    fn pull<'a>(
        &'a self,
        params: &'a ConnectionParams,
        uid: &'a str,
    ) -> ProviderFuture<'a, Option<RemoteEvent>> {
        let timeout = self.timeout;
        let params = params.clone();
        let uid = uid.to_string();
        Box::pin(blocking(move || pull_blocking(timeout, &params, &uid)))
    }
}

/// `minicaldav` синхронный (внутри `ureq`), поэтому каждая операция уходит в
/// отдельный блокирующий поток, а не держит поток реактора.
async fn blocking<T, F>(work: F) -> Result<T, ProviderError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, ProviderError> + Send + 'static,
{
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| ProviderError::Transport(format!("фоновый поток: {e}")))?
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(timeout)
        .timeout_read(timeout)
        .timeout_write(timeout)
        .build()
}

/// Заголовок `Authorization`. `None` — если учётных данных нет (публичный
/// календарь).
fn auth_header(params: &ConnectionParams) -> Option<String> {
    let user = params.username.as_deref()?;
    let secret = params.secret.as_deref()?;
    use base64::Engine as _;
    let token = base64::engine::general_purpose::STANDARD.encode(format!("{user}:{secret}"));
    Some(format!("Basic {token}"))
}

/// Адрес коллекции: `<base_url>/<folder>/`.
fn calendar_url(params: &ConnectionParams) -> Result<Url, ProviderError> {
    let mut url = Url::parse(params.base_url.trim())
        .map_err(|e| ProviderError::Protocol(format!("неверный base_url: {e}")))?;
    let folder = params.folder.trim().trim_matches('/');
    if !folder.is_empty() {
        let path = format!("{}/{}/", url.path().trim_end_matches('/'), folder);
        url.set_path(&path);
    }
    Ok(url)
}

/// Адрес события: `<коллекция>/<uid>.ics`. Адрес детерминирован от `UID`,
/// поэтому провайдеру не нужен `href` из базы (P5-T5 хранит только `UID` и
/// `ETag`).
fn event_url(calendar: &Url, uid: &str) -> Result<Url, ProviderError> {
    if uid.trim().is_empty() {
        return Err(ProviderError::Protocol("пустой UID события".to_string()));
    }
    let mut url = calendar.clone();
    let path = format!("{}{}.ics", url.path(), percent_encode_segment(uid));
    url.set_path(&path);
    Ok(url)
}

/// Кодирование сегмента пути: буквы, цифры, `-_.~@` остаются как есть.
fn percent_encode_segment(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'@' => {
                out.push(byte as char);
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// `UID` из iCalendar-текста. Строки сначала разворачиваются (RFC 5545
/// складывает длинные строки, продолжая их пробелом).
pub fn uid_from_ics(ics: &str) -> Option<String> {
    let mut unfolded = String::with_capacity(ics.len() + 16);
    for line in ics.lines() {
        match line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')) {
            Some(rest) => unfolded.push_str(rest),
            None => {
                unfolded.push('\n');
                unfolded.push_str(line);
            }
        }
    }
    unfolded.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.eq_ignore_ascii_case("UID") {
            let value = value.trim();
            (!value.is_empty()).then(|| value.to_string())
        } else {
            None
        }
    })
}

/// Разбор `multistatus` от `PROPFIND`: события с `ETag`.
fn parse_multistatus(body: &[u8]) -> Result<Vec<RemoteEvent>, ProviderError> {
    let root = xmltree::Element::parse(body)
        .map_err(|e| ProviderError::Protocol(format!("не разобран multistatus: {e}")))?;
    let mut events = Vec::new();
    for child in &root.children {
        let Some(response) = child.as_element() else {
            continue;
        };
        let Some(ics) = response
            .get_child("propstat")
            .and_then(|stat| stat.get_child("prop"))
            .and_then(|prop| prop.get_child("calendar-data"))
            .and_then(|data| data.get_text())
            .map(|data| data.into_owned())
        else {
            continue;
        };
        let etag = response
            .get_child("propstat")
            .and_then(|stat| stat.get_child("prop"))
            .and_then(|prop| prop.get_child("getetag"))
            .and_then(|tag| tag.get_text())
            .map(|tag| tag.trim().to_string());
        let Some(uid) = uid_from_ics(&ics) else {
            continue;
        };
        events.push(RemoteEvent { uid, etag, ics });
    }
    Ok(events)
}

/// Перевод ответа сервера в доменную ошибку. Текст не содержит учётных данных:
/// `ureq::Error::Transport` печатает адрес запроса, а логин и пароль идут
/// только заголовком.
fn map_http_error(error: ureq::Error, context: &str) -> ProviderError {
    match error {
        ureq::Error::Status(code, _) => map_status(code, context),
        ureq::Error::Transport(transport) => ProviderError::Transport(transport.to_string()),
    }
}

fn map_status(code: u16, context: &str) -> ProviderError {
    match code {
        401 | 403 => ProviderError::Auth,
        404 | 409 => ProviderError::NotFound,
        412 => ProviderError::Conflict { etag: None },
        other => ProviderError::Protocol(format!("{context}: HTTP {other}")),
    }
}

/// Отправка XML-запроса. Ошибка завёрнута в `Box`: `ureq::Error` весит ~270
/// байт, и без обёртки clippy справедливо ругается на размер `Err`-варианта
/// (`result_large_err`) — ошибка здесь идёт по холодному пути.
fn send(
    mut request: ureq::Request,
    auth: Option<&str>,
    body: &str,
) -> Result<ureq::Response, Box<ureq::Error>> {
    request = request.set("Content-Type", "application/xml; charset=utf-8");
    if let Some(auth) = auth {
        request = request.set("Authorization", auth);
    }
    request.send_string(body).map_err(Box::new)
}

fn connect_blocking(timeout: Duration, params: &ConnectionParams) -> Result<(), ProviderError> {
    let agent = agent(timeout);
    let url = calendar_url(params)?;
    let auth = auth_header(params);
    let request = agent.request("PROPFIND", url.as_str()).set("Depth", "0");
    match send(request, auth.as_deref(), PROPFIND_EXISTS) {
        Ok(_) => Ok(()),
        Err(error) => match *error {
            ureq::Error::Status(404, _) => create_calendar(&agent, &url, auth.as_deref()),
            other => Err(map_http_error(other, "connect")),
        },
    }
}

/// Создание коллекции: `MKCALENDAR` (RFC 4791). Нужно для стенда и для
/// серверов, где календарь не заведён заранее.
///
/// `409`/`405` означают «коллекция уже есть» (Radicale отвечает `409`,
/// проверено на стенде) — для [`CalendarProvider::connect`] это успех: цель
/// подключения «календарь есть», а не «мы его создали».
fn create_calendar(
    agent: &ureq::Agent,
    url: &Url,
    auth: Option<&str>,
) -> Result<(), ProviderError> {
    let request = agent.request("MKCALENDAR", url.as_str());
    match send(request, auth, MKCALENDAR_BODY) {
        Ok(_) => Ok(()),
        Err(error) => match *error {
            ureq::Error::Status(409 | 405, _) => Ok(()),
            other => Err(map_http_error(other, "MKCALENDAR")),
        },
    }
}

fn list_blocking(
    timeout: Duration,
    params: &ConnectionParams,
) -> Result<Vec<RemoteEvent>, ProviderError> {
    let agent = agent(timeout);
    let url = calendar_url(params)?;
    let auth = auth_header(params);
    let request = agent.request("REPORT", url.as_str()).set("Depth", "1");
    let response = send(request, auth.as_deref(), REPORT_EVENTS)
        .map_err(|error| map_http_error(*error, "list"))?;
    let body = response
        .into_string()
        .map_err(|e| ProviderError::Transport(e.to_string()))?;
    parse_multistatus(body.as_bytes())
}

fn pull_blocking(
    timeout: Duration,
    params: &ConnectionParams,
    uid: &str,
) -> Result<Option<RemoteEvent>, ProviderError> {
    let agent = agent(timeout);
    let url = event_url(&calendar_url(params)?, uid)?;
    let mut request = agent.get(url.as_str());
    if let Some(auth) = auth_header(params) {
        request = request.set("Authorization", &auth);
    }
    match request.call() {
        Ok(response) => {
            let etag = response.header("ETag").map(|tag| tag.trim().to_string());
            let ics = response
                .into_string()
                .map_err(|e| ProviderError::Transport(e.to_string()))?;
            let uid = uid_from_ics(&ics).unwrap_or_else(|| uid.to_string());
            Ok(Some(RemoteEvent { uid, etag, ics }))
        }
        Err(ureq::Error::Status(404, _)) => Ok(None),
        Err(error) => Err(map_http_error(error, "pull")),
    }
}

fn put_blocking(
    timeout: Duration,
    params: &ConnectionParams,
    event: &RemoteEvent,
) -> Result<String, ProviderError> {
    if event.ics.len() > MAX_ICS_BYTES {
        return Err(ProviderError::Protocol(format!(
            "событие больше {MAX_ICS_BYTES} байт"
        )));
    }
    let agent = agent(timeout);
    let url = event_url(&calendar_url(params)?, &event.uid)?;
    let mut request = agent
        .request("PUT", url.as_str())
        .set("Content-Type", "text/calendar; charset=utf-8");
    request = match &event.etag {
        Some(etag) => request.set("If-Match", etag),
        // Создание: сервер обязан отказать, если событие уже есть, — тогда
        // синхронизация перечитает `ETag` и повторит с `If-Match`.
        None => request.set("If-None-Match", "*"),
    };
    if let Some(auth) = auth_header(params) {
        request = request.set("Authorization", &auth);
    }
    match request.send_string(event.ics.as_str()) {
        Ok(response) => response
            .header("ETag")
            .map(|tag| tag.trim().to_string())
            .ok_or_else(|| ProviderError::Protocol("провайдер не вернул ETag".to_string())),
        Err(ureq::Error::Status(412, response)) => Err(ProviderError::Conflict {
            etag: response.header("ETag").map(|tag| tag.trim().to_string()),
        }),
        Err(error) => Err(map_http_error(error, "put")),
    }
}

fn delete_blocking(
    timeout: Duration,
    params: &ConnectionParams,
    uid: &str,
    etag: Option<&str>,
) -> Result<(), ProviderError> {
    let agent = agent(timeout);
    let url = event_url(&calendar_url(params)?, uid)?;
    let mut request = agent.request("DELETE", url.as_str());
    if let Some(etag) = etag {
        request = request.set("If-Match", etag);
    }
    if let Some(auth) = auth_header(params) {
        request = request.set("Authorization", &auth);
    }
    match request.call() {
        Ok(_) => Ok(()),
        Err(error) => Err(map_http_error(error, "delete")),
    }
}
