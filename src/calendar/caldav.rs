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

/// Максимальная длительность окна expand-запроса (дней): защита сервера.
pub const MAX_EXPAND_WINDOW_DAYS: i64 = 90;

/// Максимальное число слотов, которые expand может вернуть за один запрос.
pub const MAX_BUSY_SLOTS: usize = 2000;

/// REPORT с `<C:expand>` для чтения занятости (v0.8.0-3, RFC 4791 §7.8.3).
///
/// `<C:expand>` разворачивает повторяющиеся события (RRULE) в отдельные вхождения
/// за заданное окно. Окно задаётся параметрами `start` и `end` в формате UTC
/// `YYYYMMDDTHHMMSSZ`.
///
/// # Ограничения (t_45356f10 · блокер 4)
///
/// * Окно не должно превышать [`MAX_EXPAND_WINDOW_DAYS`] (90 дней): более
///   длинные окна дороги серверу и отвергаются некоторыми провайдерами.
/// * Результат обрезается до [`MAX_BUSY_SLOTS`] слотов, чтобы чужой календарь
///   с плотной сеткой событий не съел память процесса.
fn expand_report_body(start: DateTime<Utc>, end: DateTime<Utc>) -> String {
    let start_str = start.format("%Y%m%dT%H%M%SZ");
    let end_str = end.format("%Y%m%dT%H%M%SZ");
    format!(
        r#"<?xml version="1.0" encoding="utf-8" ?>
<C:calendar-query xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
  <D:prop><D:getetag/><C:calendar-data/></D:prop>
  <C:filter>
    <C:comp-filter name="VCALENDAR">
      <C:comp-filter name="VEVENT">
        <C:time-range start="{start_str}" end="{end_str}"/>
        <C:expand start="{start_str}" end="{end_str}"/>
      </C:comp-filter>
    </C:comp-filter>
  </C:filter>
</C:calendar-query>"#,
        start_str = start_str,
        end_str = end_str
    )
}

const MKCALENDAR_BODY: &str = r#"<?xml version="1.0" encoding="utf-8" ?>
<C:mkcalendar xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
  <D:set><D:prop><D:displayname>Планир</D:displayname></D:prop></D:set>
</C:mkcalendar>"#;

/// Слот занятости (v0.8.0-3): одно вхождение события после expand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BusySlot {
    /// `UID` события.
    pub uid: String,
    /// `RECURRENCE-ID` (для повторяющихся событий; `None` — одиночное).
    pub recurrence_id: Option<String>,
    /// Начало вхождения в UTC.
    pub starts_at: DateTime<Utc>,
    /// Окончание вхождения в UTC.
    pub ends_at: DateTime<Utc>,
    /// `SUMMARY` события (обрезанный, без управляющих символов).
    pub summary: Option<String>,
    /// All-day событие (нет времени, только дата).
    pub is_all_day: bool,
    /// ID задачи, если событие создано планировщиком (t_8a0b02a2 · блокер 2).
    pub task_id: Option<uuid::Uuid>,
}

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

    /// Занятость с `<C:expand>` (v0.8.0-3): окно ≤ 90 дней, слоты ≤ 2000.
    ///
    /// При `400/403/501` — fallback на обычный REPORT (одиночные события).
    fn list_busy<'a>(
        &'a self,
        params: &'a ConnectionParams,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> ProviderFuture<'a, Vec<super::caldav::BusySlot>> {
        let timeout = self.timeout;
        let params = params.clone();
        Box::pin(blocking(move || {
            list_busy_blocking(timeout, &params, start, end)
        }))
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
    let root = xmltree::Element::parse(std::io::Cursor::new(body))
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

/// Разбор `multistatus` с expand: извлекаем слоты занятости (v0.8.0-3).
#[allow(dead_code)]
fn parse_busy_slots(body: &[u8]) -> Result<Vec<BusySlot>, ProviderError> {
    let root = xmltree::Element::parse(std::io::Cursor::new(body))
        .map_err(|e| ProviderError::Protocol(format!("не разобран multistatus: {e}")))?;
    let mut slots = Vec::new();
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
        // Из ICS извлекаем слоты (expand может вернуть несколько вхождений).
        if let Some(slot) = extract_busy_slot(&ics) {
            slots.push(slot);
        }
    }
    Ok(slots)
}

/// Sanitize a `SUMMARY` string: strip control characters and Bidi overrides,
/// then truncate to 256 chars (t_45356f10 · блокер 4).
pub fn sanitize_summary(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(
                    *c as u32,
                    // U+202A–U+202E (LRE..RLO), U+2066–U+2069 (LRI..PDI)
                    0x202A..=0x202E | 0x2066..=0x2069
                )
        })
        .collect();
    let truncated: String = cleaned.chars().take(256).collect();
    if truncated.is_empty() {
        None
    } else {
        Some(truncated)
    }
}

/// Извлечь слот занятости из ICS-текста события.
fn extract_busy_slot(ics: &str) -> Option<BusySlot> {
    let events = super::ics::parse_events(ics).ok()?;
    let parsed = events.first()?;
    let uid = parsed.uid.as_ref()?.clone();
    let starts_at = parsed.starts_at?;
    let ends_at = parsed.ends_at.unwrap_or(starts_at);

    // RECURRENCE-ID (v0.8.0-3).
    let recurrence_id = parsed.recurrence_id.clone();

    // SUMMARY: санитизация — убираем управляющие символы и Bidi-маркеры,
    // обрезка до 256 символов (t_45356f10 · блокер 4).
    let summary = sanitize_summary(&parsed.summary);

    // All-day из ParsedEvent (v0.8.0-3).
    let is_all_day = parsed.is_all_day;

    // task_id из ParsedEvent для фильтрации в sync_busy_slots (t_8a0b02a2 · блокер 2).
    let task_id = parsed.task_id;

    Some(BusySlot {
        uid,
        recurrence_id,
        starts_at,
        ends_at,
        summary,
        is_all_day,
        task_id,
    })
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

// ----------------------------------------------------------------------------
// CalDAV discovery (RFC 4791 / RFC 6764)
// ----------------------------------------------------------------------------

/// Step 1: `PROPFIND` на корень (или `/.well-known/caldav`) — найти principal.
const DISCOVERY_PROPFIND_PRINCIPAL: &str = r#"<?xml version="1.0" encoding="utf-8" ?>
<D:propfind xmlns:D="DAV:"><D:prop><D:current-user-principal/></D:prop></D:propfind>"#;

/// Step 2: `PROPFIND` на principal — найти calendar-home-set.
const DISCOVERY_PROPFIND_HOME_SET: &str = r#"<?xml version="1.0" encoding="utf-8" ?>
<D:propfind xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav"><D:prop><C:calendar-home-set/></D:prop></D:propfind>"#;

/// Step 3: `PROPFIND` (Depth 1) на home-set — список коллекций.
const DISCOVERY_PROPFIND_LIST: &str = r#"<?xml version="1.0" encoding="utf-8" ?>
<D:propfind xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav"><D:prop><D:displayname/><D:resourcetype/></D:prop></D:propfind>"#;

/// Имена календарей, предпочитаемые к остальным (сравнение без регистра).
const PREFERRED_NAMES: [&str; 3] = ["планир", "tasks", "календарь"];

/// Служебные коллекции iCloud — их нельзя выбрать как календарь.
const IGNORED_SEGMENTS: [&str; 3] = ["inbox", "notification", "outbox"];

/// Коллекция, найденная discovery-цепочкой.
struct DiscoveredCalendar {
    url: Url,
    name: Option<String>,
}

/// Адрес principal (или home-set) из multistatus-ответа.
fn parse_href_from_prop(body: &str, prop_name: &str, base: &Url) -> Result<Url, ProviderError> {
    let root = xmltree::Element::parse(std::io::Cursor::new(body))
        .map_err(|e| ProviderError::Protocol(format!("discovery: XML: {e}")))?;
    let href = root
        .get_child("response")
        .and_then(|r| r.get_child("propstat"))
        .and_then(|p| p.get_child("prop"))
        .and_then(|p| p.get_child(prop_name))
        .and_then(|p| p.get_child("href"))
        .and_then(|h| h.get_text())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    if href.is_empty() {
        return Err(ProviderError::Protocol(format!(
            "discovery: `{prop_name}` не вернул href"
        )));
    }
    base.join(&href)
        .map_err(|e| ProviderError::Protocol(format!("discovery: href `{href}`: {e}")))
}

/// Список коллекций календаря из `Depth: 1` на home-set.
fn parse_home_listing(body: &str, home: &Url) -> Result<Vec<DiscoveredCalendar>, ProviderError> {
    let root = xmltree::Element::parse(std::io::Cursor::new(body))
        .map_err(|e| ProviderError::Protocol(format!("discovery: XML: {e}")))?;
    let mut out = Vec::new();
    for node in &root.children {
        let xmltree::XMLNode::Element(response) = node else {
            continue;
        };
        if response.name != "response" {
            continue;
        }
        let Some(href) = response
            .get_child("href")
            .and_then(|h| h.get_text())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let Ok(url) = home.join(&href) else { continue };
        let propstat = response.get_child("propstat");
        let prop = propstat.and_then(|p| p.get_child("prop"));
        let name = prop
            .and_then(|p| p.get_child("displayname"))
            .and_then(|n| n.get_text())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let has_calendar = prop
            .and_then(|p| p.get_child("resourcetype"))
            .and_then(|rt| rt.get_child("calendar"))
            .is_some();
        if !has_calendar {
            continue;
        }
        out.push(DiscoveredCalendar { url, name });
    }
    Ok(out)
}

/// Фильтрация: отбрасывает служебные коллекции (inbox/notification/outbox) и
/// корневой `calendars/` без UUID.
fn filter_calendars(calendars: Vec<DiscoveredCalendar>, home: &Url) -> Vec<DiscoveredCalendar> {
    calendars
        .into_iter()
        .filter(|c| {
            if c.url == *home {
                return false;
            }
            let path = c.url.path().trim_end_matches('/');
            if path == home.path().trim_end_matches('/') {
                return false;
            }
            let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
            let Some(last) = segments.last() else {
                return false;
            };
            if last == &"calendars" {
                return false;
            }
            if segments.iter().any(|s| IGNORED_SEGMENTS.contains(s)) {
                return false;
            }
            true
        })
        .collect()
}

/// Choose the calendar to use. Preferred name ("Планир"/"Tasks"/"Календарь"), else first.
fn choose_calendar(calendars: &[DiscoveredCalendar]) -> Option<&DiscoveredCalendar> {
    calendars
        .iter()
        .find(|c| {
            let Some(name) = c.name.as_deref() else {
                return false;
            };
            let lower = name.to_lowercase();
            PREFERRED_NAMES.contains(&lower.as_str())
        })
        .or_else(|| calendars.first())
}

/// Полная цепочка discovery: `base_url` → principal → calendar-home-set →
/// список коллекций → выбор календаря.
///
/// Приоритет адреса home-set: он может быть на другом хосте (iCloud
/// партиционирует календари по `p<NNN>-caldav.icloud.com`).
fn discover_calendar_url(
    agent: &ureq::Agent,
    params: &ConnectionParams,
) -> Result<Url, ProviderError> {
    let auth = auth_header(params);
    let base = Url::parse(params.base_url.trim())
        .map_err(|e| ProviderError::Protocol(format!("base_url: {e}")))?;
    let well_known = base
        .join("/.well-known/caldav")
        .map_err(|e| ProviderError::Protocol(format!("base_url: {e}")))?;
    let candidates = [base.clone(), well_known];

    // Step 1: principal.
    let mut principal: Option<Url> = None;
    for candidate in &candidates {
        let request = agent
            .request("PROPFIND", candidate.as_str())
            .set("Depth", "0");
        match send(request, auth.as_deref(), DISCOVERY_PROPFIND_PRINCIPAL) {
            Ok(response) => {
                let body = response
                    .into_string()
                    .map_err(|e| ProviderError::Transport(e.to_string()))?;
                if let Ok(p) = parse_href_from_prop(&body, "current-user-principal", candidate) {
                    principal = Some(p);
                    break;
                }
            }
            Err(e) => match *e {
                // Неверный логин/пароль — ошибка аутентификации, а не discovery.
                ureq::Error::Status(401 | 403, _) => {
                    return Err(map_http_error(*e, "discovery"));
                }
                _ => continue,
            },
        }
    }
    let principal = principal.ok_or_else(|| {
        ProviderError::Protocol("discovery: current-user-principal не найден".to_string())
    })?;

    // Step 2: calendar-home-set.
    let request = agent
        .request("PROPFIND", principal.as_str())
        .set("Depth", "0");
    let response = send(request, auth.as_deref(), DISCOVERY_PROPFIND_HOME_SET)
        .map_err(|e| map_http_error(*e, "discovery: calendar-home-set"))?;
    let body = response
        .into_string()
        .map_err(|e| ProviderError::Transport(e.to_string()))?;
    let home = parse_href_from_prop(&body, "calendar-home-set", &principal)?;

    // Step 3: список коллекций (Depth 1).
    let request = agent.request("PROPFIND", home.as_str()).set("Depth", "1");
    let response = send(request, auth.as_deref(), DISCOVERY_PROPFIND_LIST)
        .map_err(|e| map_http_error(*e, "discovery: listing"))?;
    let body = response
        .into_string()
        .map_err(|e| ProviderError::Transport(e.to_string()))?;
    let calendars = parse_home_listing(&body, &home)?;
    let calendars = filter_calendars(calendars, &home);
    let chosen = choose_calendar(&calendars)
        .ok_or_else(|| ProviderError::Protocol("discovery: календарь не найден".to_string()))?;

    // Нормализуем trailing slash (event_url строит путь конкатенацией).
    let mut url = chosen.url.clone();
    if !url.path().ends_with('/') {
        let path = format!("{}/", url.path().trim_end_matches('/'));
        url.set_path(&path);
    }
    Ok(url)
}

/// Явный нестандартный folder: пользователь задал календарь, отличный от
/// `DEFAULT_FOLDER` (`/tasks`). Для него при 404 сначала пробуем MKCALENDAR
/// (классический Radicale), а не discovery.
fn is_explicit_folder(params: &ConnectionParams) -> bool {
    let folder = params.folder.trim().trim_matches('/');
    let default = crate::calendar::store::DEFAULT_FOLDER
        .trim()
        .trim_matches('/');
    !folder.is_empty() && folder != default
}

/// Адрес коллекции для сетевых операций: сначала проверяем прямой путь
/// (обратная совместимость с Radicale и явными folder), при `404` —
/// discovery; если discovery не сработал, возвращаем прямой URL и пусть
/// операция сама отдаст свою ошибку.
fn resolve_collection(timeout: Duration, params: &ConnectionParams) -> Result<Url, ProviderError> {
    // Fresh agent per resolve: a pooled idle connection from a previous
    // request can make the next request bypass the read-timeout.
    let agent = agent(timeout);
    let direct = calendar_url(params)?;
    let auth = auth_header(params);
    let request = agent.request("PROPFIND", direct.as_str()).set("Depth", "0");
    match send(request, auth.as_deref(), PROPFIND_EXISTS) {
        Ok(_) => Ok(direct),
        Err(e) => match *e {
            ureq::Error::Status(404, _) => {
                // Явный (не стандартный `/tasks`) folder: сначала классический
                // MKCALENDAR — иначе discovery уведёт операции в чужую
                // коллекцию аккаунта (регресс обратной совместимости с Radicale).
                // Discovery — только если MKCALENDAR не сработал (iCloud).
                if is_explicit_folder(params)
                    && create_calendar(&agent, &direct, auth.as_deref()).is_ok()
                {
                    return Ok(direct);
                }
                match discover_calendar_url(&agent, params) {
                    Ok(url) => Ok(url),
                    Err(_) => Ok(direct),
                }
            }
            other => Err(map_http_error(other, "resolve")),
        },
    }
}

fn connect_blocking(timeout: Duration, params: &ConnectionParams) -> Result<(), ProviderError> {
    let agent = agent(timeout);
    let url = calendar_url(params)?;
    let auth = auth_header(params);
    let request = agent.request("PROPFIND", url.as_str()).set("Depth", "0");
    match send(request, auth.as_deref(), PROPFIND_EXISTS) {
        Ok(_) => Ok(()),
        Err(error) => match *error {
            ureq::Error::Status(404, _) => {
                // Явный (не `/tasks`) folder: сначала MKCALENDAR на прямом URL —
                // обратная совместимость с Radicale (см. `resolve_collection`).
                if is_explicit_folder(params)
                    && create_calendar(&agent, &url, auth.as_deref()).is_ok()
                {
                    return Ok(());
                }
                match discover_calendar_url(&agent, params) {
                    // iCloud: прямой путь 404, но discovery нашёл коллекцию.
                    Ok(_) => Ok(()),
                    // Обычный сервер: классическое MKCALENDAR на прямом URL.
                    Err(_) => create_calendar(&agent, &url, auth.as_deref()),
                }
            }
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
    let url = resolve_collection(timeout, params)?;
    let auth = auth_header(params);
    let request = agent.request("REPORT", url.as_str()).set("Depth", "1");
    let response = send(request, auth.as_deref(), REPORT_EVENTS)
        .map_err(|error| map_http_error(*error, "list"))?;
    let body = response
        .into_string()
        .map_err(|e| ProviderError::Transport(e.to_string()))?;
    parse_multistatus(body.as_bytes())
}

/// Список занятости с `<C:expand>` (v0.8.0-3).
///
/// Ограничения (t_45356f10 · блокер 4): окно ≤ [`MAX_EXPAND_WINDOW_DAYS`] (90
/// дней, сравнение по [`Duration`]), результат ≤ [`MAX_BUSY_SLOTS`] слотов.
///
/// При `400/403/501` от сервера — fallback на обычный `REPORT` без expand
/// (одиночные события работают; ошибка логируется без секретов).
fn list_busy_blocking(
    timeout: Duration,
    params: &ConnectionParams,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
) -> Result<Vec<BusySlot>, ProviderError> {
    let window = end - start;
    let max_window = chrono::Duration::days(MAX_EXPAND_WINDOW_DAYS);
    if window > max_window {
        return Err(ProviderError::Protocol(format!(
            "окно expand больше {} дней",
            MAX_EXPAND_WINDOW_DAYS
        )));
    }

    let agent = agent(timeout);
    let url = resolve_collection(timeout, params)?;
    let auth = auth_header(params);

    // Пытаемся с expand.
    let expand_body = expand_report_body(start, end);
    let request = agent.request("REPORT", url.as_str()).set("Depth", "1");
    match send(request, auth.as_deref(), &expand_body) {
        Ok(response) => {
            let body = response
                .into_string()
                .map_err(|e| ProviderError::Transport(e.to_string()))?;
            let mut slots = parse_busy_slots(body.as_bytes()).map_err(|e| {
                tracing::warn!(error = %e, "calendar: expand parse failed");
                e
            })?;
            slots.truncate(MAX_BUSY_SLOTS);
            Ok(slots)
        }
        Err(e) => match *e {
            ureq::Error::Status(400 | 403 | 501, _) => {
                // Fallback: обычный REPORT без expand.
                tracing::info!("calendar: expand not supported, falling back to plain REPORT");
                let request = agent.request("REPORT", url.as_str()).set("Depth", "1");
                let response = send(request, auth.as_deref(), REPORT_EVENTS)
                    .map_err(|error| map_http_error(*error, "list_busy_fallback"))?;
                let body = response
                    .into_string()
                    .map_err(|e| ProviderError::Transport(e.to_string()))?;
                let events = parse_multistatus(body.as_bytes())?;
                // Извлекаем слоты из одиночных событий; лимит тот же.
                let mut slots: Vec<BusySlot> = events
                    .into_iter()
                    .filter_map(|ev| extract_busy_slot(&ev.ics))
                    .collect();
                slots.truncate(MAX_BUSY_SLOTS);
                Ok(slots)
            }
            other => Err(map_http_error(other, "list_busy")),
        },
    }
}

fn pull_blocking(
    timeout: Duration,
    params: &ConnectionParams,
    uid: &str,
) -> Result<Option<RemoteEvent>, ProviderError> {
    let agent = agent(timeout);
    let url = event_url(&resolve_collection(timeout, params)?, uid)?;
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
    let url = event_url(&resolve_collection(timeout, params)?, &event.uid)?;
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
    let url = event_url(&resolve_collection(timeout, params)?, uid)?;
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

// ──────────── ───────────────────────────────────────────────────────────────
// Тесты discovery (RFC 4791 / RFC 6764)
// ─────────────────────────────────────────────────────────────────────────────
#[cfg(test)]
mod tests {
    use super::*;

    fn calendar(url: &str, name: Option<&str>) -> DiscoveredCalendar {
        DiscoveredCalendar {
            url: Url::parse(url).expect("валидный URL"),
            name: name.map(str::to_string),
        }
    }

    #[test]
    fn filter_drops_служебные_коллекции_и_корневой_calendars() {
        let home = Url::parse("https://p158-caldav.icloud.com/dsid/calendars/").unwrap();
        let list = vec![
            calendar(
                "https://p158-caldav.icloud.com/dsid/calendars/inbox/",
                Some("inbox"),
            ),
            calendar(
                "https://p158-caldav.icloud.com/dsid/calendars/notification/",
                Some("Notification"),
            ),
            calendar(
                "https://p158-caldav.icloud.com/dsid/calendars/outbox/",
                Some("Outbox"),
            ),
            calendar(
                "https://p158-caldav.icloud.com/dsid/calendars/",
                Some("calendars"),
            ),
            calendar(
                "https://p158-caldav.icloud.com/dsid/calendars/home/a1b2/",
                Some("Work"),
            ),
            calendar(
                "https://p158-caldav.icloud.com/dsid/calendars/home/c3d4/",
                Some("Планир"),
            ),
        ];
        let kept = filter_calendars(list, &home);
        let names: Vec<&str> = kept.iter().filter_map(|c| c.name.as_deref()).collect();
        assert_eq!(names, vec!["Work", "Планир"]);
        assert!(kept.iter().all(|c| {
            !IGNORED_SEGMENTS
                .iter()
                .any(|s| c.url.path().contains(&format!("/{s}/")))
        }));
    }

    #[test]
    fn choose_prefers_named_calendar_then_first() {
        let list = vec![
            calendar("https://h/d/calendars/aaa/", Some("Work")),
            calendar("https://h/d/calendars/bbb/", Some("Планир")),
            calendar("https://h/d/calendars/ccc/", Some("Tasks")),
        ];
        assert_eq!(
            choose_calendar(&list).unwrap().name.as_deref(),
            Some("Планир")
        );

        let list = vec![
            calendar("https://h/d/calendars/aaa/", Some("Tasks")),
            calendar("https://h/d/calendars/bbb/", Some("Планир")),
        ];
        assert_eq!(
            choose_calendar(&list).unwrap().name.as_deref(),
            Some("Tasks")
        );

        let list = vec![calendar("https://h/d/calendars/ccc/", Some("Work"))];
        assert_eq!(
            choose_calendar(&list).unwrap().name.as_deref(),
            Some("Work")
        );

        let list: Vec<DiscoveredCalendar> = vec![];
        assert!(choose_calendar(&list).is_none());
    }

    #[test]
    fn parse_home_listing_reads_absolute_hrefs() {
        let home = Url::parse("https://p158-caldav.icloud.com/dsid/calendars/").unwrap();
        let body = r#"<?xml version="1.0" ?>
<D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">
  <D:response>
    <D:href>/dsid/calendars/inbox/</D:href>
    <D:propstat><D:prop><D:displayname>inbox</D:displayname><D:resourcetype><C:calendar/></D:resourcetype></D:prop>
    <D:status>HTTP/1.1 200 OK</D:status></D:propstat>
  </D:response>
  <D:response>
    <D:href>/dsid/calendars/abc-123/</D:href>
    <D:propstat><D:prop><D:displayname>Планир</D:displayname><D:resourcetype><C:calendar/></D:resourcetype></D:prop>
    <D:status>HTTP/1.1 200 OK</D:status></D:propstat>
  </D:response>
  <D:response>
    <D:href>/dsid/calendars/def-456/</D:href>
    <D:propstat><D:prop><D:displayname>NotACalendar</D:displayname><D:resourcetype><D:collection/></D:resourcetype></D:prop>
    <D:status>HTTP/1.1 200 OK</D:status></D:propstat>
  </D:response>
</D:multistatus>"#;
        let calendars = parse_home_listing(body, &home).expect("список календарей");
        assert_eq!(calendars.len(), 2);
        assert_eq!(
            calendars[0].url.to_string(),
            "https://p158-caldav.icloud.com/dsid/calendars/inbox/"
        );
        assert_eq!(
            calendars[1].url.to_string(),
            "https://p158-caldav.icloud.com/dsid/calendars/abc-123/"
        );
        assert_eq!(calendars[1].name.as_deref(), Some("Планир"));
    }

    #[test]
    fn parse_href_from_prop_resolves_absolute_and_relative() {
        let base = Url::parse("https://caldav.icloud.com").unwrap();
        let relative = r#"<D:multistatus xmlns:D="DAV:"><D:response><D:href>/</D:href>
<D:propstat><D:prop><D:current-user-principal><D:href>/principals/user123/</D:href></D:current-user-principal></D:prop>
<D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response></D:multistatus>"#;
        let principal = parse_href_from_prop(relative, "current-user-principal", &base).unwrap();
        assert_eq!(
            principal.to_string(),
            "https://caldav.icloud.com/principals/user123/"
        );

        let absolute = r#"<D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav"><D:response><D:href>/principals/user123/</D:href>
<D:propstat><D:prop><C:calendar-home-set><D:href>https://p158-caldav.icloud.com/dsid/calendars/</D:href></C:calendar-home-set></D:prop>
<D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response></D:multistatus>"#;
        let principal = Url::parse("https://caldav.icloud.com/principals/user123/").unwrap();
        let home = parse_href_from_prop(absolute, "calendar-home-set", &principal).unwrap();
        assert_eq!(
            home.to_string(),
            "https://p158-caldav.icloud.com/dsid/calendars/"
        );
    }
}
