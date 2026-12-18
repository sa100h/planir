//! Middleware лимита запросов (P1-T3).
//!
//! Субъект лимита: `uid:{id}` из [`AuthUser`], если auth- слой положил его в
//! расширения запроса, иначе `anon:{ip}` по **доверенному** адресу клиента.
//!
//! Откуда берётся адрес клиента — с учётом доверенных прокси:
//!
//! - **Непосредственный клиент доверенный** (из
//!   `Config::trusted_proxy_cidrs`): это подписанный шифер/прокси.
//!   Разбираем только **крайний правый** валидный хоп из заголовков
//!   `X-Forwarded-For`/`X-Real-IP` (ТЗ P1-T3, ответвление схемы). Пркси
//!   последовательно приписывает адрес справа, поэтому доверяем только
//!   последнему хопу — тому, кем непосредственно подписан запрос (левые хопы
//!   подделать легко). Сам хоп со списком доверенных прокси **не сверяется**:
//!   список решает только вопрос «доверен ли сокет-пир», а не «доверен ли хоп».
//! - **Непосредственный клиент не доверенный**: берём `/ip:remote_addr` из
//!   сокет-соединения (`ConnectInfo<SocketAddr>`), заголовки `X-Forwarded-For`
//!   игнорируем (слабые, их подделать легко). Пустой список доверенных прокси —
//!   доверенных нет вообще, весь трафик читается по `remote_addr`.
//!
//! Плохие, пустые, неверные заголовки и прокси в списке пропускаются (не
//! становятся доверенными), а не бросают ошибку. Недоступный Redis — fail-open
//! (см. [`crate::ratelimit`]).

use std::net::{IpAddr, SocketAddr};
use std::str::FromStr;

use axum::Router;
use axum::extract::{ConnectInfo, Request};
use axum::middleware::Next;
use axum::response::{IntoResponse as _, Response};

use crate::auth::AuthUser;
use crate::config::Config;
use crate::error::AppError;
use crate::ratelimit::{self, Decision, Scope};
use crate::state::AppState;

/// Заголовок с исходным адресом клиента.
const FORWARDED_FOR: &str = "x-forwarded-for";
/// Заголовок с адресом клиента от обратного прокси.
const REAL_IP: &str = "x-real-ip";
/// Субъект, когда адрес клиента неизвестен вовсе.
const UNKNOWN_SUBJECT: &str = "anon:unknown";

/// Доверенный прокси как адрес и длину доверенного префикса.
///
/// Длина определяется разметкой CIDR (`a.b.c.d/24`) или подстрандрится:
/// трёхдемосковный адрес — `/32`, шестнадцатеричный (`::` в литерале) — `/128`.
///
/// # Ошибки
/// `None` (пропускается как «не доверенный прокси») — пустой или корректно
/// не разбирающийся литерал. Явно невалидный адрес не делает прокси доверенным.
#[derive(Clone, Debug, PartialEq)]
struct TrustedProxy {
    /// Адрес прокси в сопоставимом семействе с проверяемым IP.
    addr: IpAddr,
    /// Длина доверенного префикса в битах (`<= 32` для IPv4, `<= 128` для IPv6).
    prefix_len: usize,
}

impl TrustedProxy {
    fn from_str(spec: &str) -> Option<Self> {
        let spec = spec.trim();
        if spec.is_empty() {
            return None;
        }
        let (host, prefix_len) = match spec.split_once('/') {
            Some((host, prefix)) => (host.trim(), parse_prefix(prefix)?),
            None => (spec, default_prefix(spec)),
        };
        let addr = IpAddr::from_str(host).ok()?;
        let (addr, prefix_len) = match addr {
            // Литерал `::ffff:a.b.c.d` — это IPv4-адрес в IPv6-обёртке: сводим его
            // к IPv4 и пересчитываем префикс (`/128` → `/32`, `/120` → `/24`).
            // Иначе IPv6-префикс уходит вверх, к нему применяется IPv4-маска,
            // и запись не совпадает ни с чем — включая саму себя.
            IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
                Some(v4) => (
                    IpAddr::V4(v4),
                    prefix_len.checked_sub(96).filter(|p| *p > 0)?,
                ),
                None => (IpAddr::V6(v6), prefix_len),
            },
            other => (other, prefix_len),
        };
        let max = if addr.is_ipv4() { 32 } else { 128 };
        if prefix_len > max {
            return None;
        }
        Some(TrustedProxy { addr, prefix_len })
    }
}

/// Разобрать длину префикса CIDR (`/24` → `24`).
///
/// `None` — пустой, нечисловой или вышедший за пределы префикс.
fn parse_prefix(prefix: &str) -> Option<usize> {
    prefix.parse::<usize>().ok().filter(|len| *len > 0)
}

/// Длина префкса по умолчанию по семейству адреса: IPv4 — 32, IPv6 — 128.
///
/// IPv6-литералы в CIDR пишутся либо как `2001:db8::/32`, либо в квадратных
/// скобках `::1/128`; скобки — маркёр шестнадцатеричного литерала.
/// Для IPv4-in-IPv6 литерала (`::ffff:a.b.c.d`) здесь получается /128, но
/// [`TrustedProxy::from_str`] затем сводит адрес к IPv4 и prefix к /32.
fn default_prefix(spec: &str) -> usize {
    // Длина по умолчанию определена системным семейством адреса: IPv4-литералы
    // без «:» дают /32, всё что содержит «:» (включая `::ffff:a.b.c.d`) — IPv6, /128.
    if spec.contains(':') { 128 } else { 32 }
}

/// Собрать доверенные прокси из конфига (отсеивая неверные записи).
fn parsed_proxies(config: &Config) -> Vec<TrustedProxy> {
    config
        .trusted_proxy_cidrs
        .iter()
        .filter(|spec| !spec.trim().is_empty())
        .filter_map(|spec| match TrustedProxy::from_str(spec) {
            Some(proxy) => Some(proxy),
            None => {
                // Отброшенная запись не должна выглядеть принятой: иначе фича
                // молча не работает ровно там, где её включали.
                tracing::warn!(spec = %spec, "запись списка доверенных прокси отброшена");
                None
            }
        })
        .collect()
}

/// Применить лимит области к уже собранной группе маршрутов.
///
/// # Примеры
/// ```text
/// let app = ratelimit::route_layer(routes, state.clone(), Scope::TasksWrite);
/// ```
pub fn route_layer(routes: Router<AppState>, state: AppState, scope: Scope) -> Router<AppState> {
    routes.route_layer(axum::middleware::from_fn(
        move |request: Request, next: Next| {
            let state = state.clone();
            async move { limit(state, scope, request, next).await }
        },
    ))
}

/// Middleware: учесть запрос в квоте области или ответить `429`.
pub async fn limit(state: AppState, scope: Scope, request: Request, next: Next) -> Response {
    let proxies = parsed_proxies(state.config());
    let subject = subject_of(&request, &proxies);
    match ratelimit::check(&state, scope, &subject).await {
        Decision::Limited { retry_after } => {
            AppError::TooManyRequests { retry_after }.into_response()
        }
        Decision::Allowed { .. } | Decision::FailOpen => next.run(request).await,
    }
}

/// Доверенный прокси-адрес по контексту запроса.
///
/// Сводной адрес клиента с учётом доверенных прокси (см. шапку модуля).
fn subject_of(request: &Request, proxies: &[TrustedProxy]) -> String {
    if let Some(user) = request.extensions().get::<AuthUser>() {
        return user_subject(user.id);
    }
    match client_ip(request, proxies) {
        Some(ip) => anonymous_subject(&ip),
        None => UNKNOWN_SUBJECT.to_owned(),
    }
}

/// Ключ субъекта для авторизованного пользователя.
pub fn user_subject(uid: i64) -> String {
    format!("uid:{uid}")
}

/// Ключ субъекта для неавторизованного клиента.
pub fn anonymous_subject(ip: &str) -> String {
    format!("anon:{ip}")
}

/// Адрес клиента с учётом доверенных прокси.
///
/// Если непосредственный клиент (сокет-пир) из списка доверенных прокси —
/// берём крайний правый валидный хоп из `X-Forwarded-For`/`X-Real-IP`; иначе —
/// сокет-адрес `remote_addr`, а заголовки X-Forwarded-For игнорируем.
fn client_ip(request: &Request, proxies: &[TrustedProxy]) -> Option<String> {
    let peer_ip = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| info.0.ip());
    let trusted = peer_ip.map(|ip| is_trusted(&ip, proxies)).unwrap_or(false);
    let last_hop = forwarded_for_last_hop(request).or_else(|| real_ip(request));
    match (trusted, peer_ip) {
        // Доверенный пир — доверяем крайнему правому хопу, но если X-Forwarded-For/
        // X-Real-IP нет, не теряем пир: берём сам доверенный сокет-адрес.
        (true, _) => last_hop.or(peer_ip.map(normalize_ip)),
        (false, Some(ip)) => Some(normalize_ip(ip)),
        (false, None) => None,
    }
}

/// Неименитый партнёр соединения — доверенный прокси?
///
/// Идентичен ли IP сокет-пира с любым доверенным прокси из списка (в одном
/// семействе с учётом IPv4-in-IPv6 маппинга).
fn is_trusted(ip: &IpAddr, proxies: &[TrustedProxy]) -> bool {
    proxies
        .iter()
        .any(|proxy| in_subnet(ip, proxy.addr, proxy.prefix_len))
}

/// Адрес клиента с учётом доверенных прокси — для маршрутов PWA (0.6.0-1),
/// которым нужен `anon:{ip}` без middleware-стека.
pub fn client_ip_for(request: &Request, config: &Config) -> Option<String> {
    let proxies = parsed_proxies(config);
    client_ip(request, &proxies)
}

/// Собрать крайний правый валидный хоп из `X-Forwarded-For`.
///
/// Строится справа налево, пока встречается допустимый IPv4/IPv6 адрес
/// (неразбираемые и `unknown` пропускаются, IPv4-mapped нормализуется в IPv4);
/// `None` — хопов нет или все
/// плохие.
fn forwarded_for_last_hop(request: &Request) -> Option<String> {
    // Берём ПОСЛЕДНЮЮ строку заголовка: если прокси добавляет свою строку, а не
    // дописывает хоп в значение, подделанная клиентская строка окажется левее.
    // `from_utf8_lossy` — чтобы один не-ASCII байт не выбрасывал заголовок целиком.
    let raw = request
        .headers()
        .get_all(FORWARDED_FOR)
        .iter()
        .next_back()
        .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned())?;
    raw.rsplit(',')
        .map(str::trim)
        .find_map(|hop| IpAddr::from_str(hop).ok().filter(|ip| !ip.is_unspecified()))
        .map(normalize_ip)
}

/// Собрать валидный адрес из `X-Real-IP`.
fn real_ip(request: &Request) -> Option<String> {
    // Как и у `X-Forwarded-For`: читаем последнюю строку заголовка и не теряем
    // значение из-за не-ASCII байта.
    let raw = request
        .headers()
        .get_all(REAL_IP)
        .iter()
        .next_back()
        .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned())?;
    let ip = IpAddr::from_str(raw.trim())
        .ok()
        .filter(|ip| !ip.is_unspecified())?;
    Some(normalize_ip(ip))
}

/// Привести адрес к строке без IPv4-in-IPv6 обёртки: `::ffff:10.0.0.9` → `10.0.0.9`.
fn normalize_ip(ip: IpAddr) -> String {
    match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => v4.to_string(),
            None => v6.to_string(),
        },
        IpAddr::V4(v4) => v4.to_string(),
    }
}

/// Попал ли `ip` в подсеть доверенного прокса (в одном семействе, маскируя IPv4-mapped).
///
/// IPv4/IPv4 и IPv6/IPv6 сверяются по старшим битам согласно длине префкса.
/// IPv6-адрес, содержащий IPv4-in-IPv6 (`::ffff:1.2.3.4`), маппится в
/// шестнадцатеричную форму, прежде чем масцировать по битам.
fn in_subnet(ip: &IpAddr, proxy_ip: IpAddr, prefix_len: usize) -> bool {
    match (*ip, proxy_ip) {
        (IpAddr::V4(a), IpAddr::V4(b)) => in_subnet_v4(a.octets(), b.octets(), prefix_len),
        (IpAddr::V6(a), IpAddr::V6(b)) => match (a.to_ipv4_mapped(), b.to_ipv4_mapped()) {
            (Some(x), Some(y)) => in_subnet_v4(x.octets(), y.octets(), prefix_len),
            (None, None) => in_subnet_v6(a.octets(), b.octets(), prefix_len),
            // mapped против нативного IPv6 — разные пространства адресов.
            _ => false,
        },
        // «Чистый» IPv4 и литерал `::ffff:a.b.c.d` — один и тот же адрес.
        (IpAddr::V4(a), IpAddr::V6(b)) => b
            .to_ipv4_mapped()
            .is_some_and(|y| in_subnet_v4(a.octets(), y.octets(), prefix_len)),
        (IpAddr::V6(a), IpAddr::V4(b)) => a
            .to_ipv4_mapped()
            .is_some_and(|x| in_subnet_v4(x.octets(), b.octets(), prefix_len)),
    }
}

/// Сверить два IPv4-адреса по старшим битам префикса.
fn in_subnet_v4(a: [u8; 4], b: [u8; 4], prefix_len: usize) -> bool {
    if prefix_len > 32 {
        return false;
    }
    let full = prefix_len / 8;
    if a[..full] != b[..full] {
        return false;
    }
    let rest = prefix_len % 8;
    if rest == 0 {
        return true;
    }
    // Значимы СТАРШИЕ биты последнего неполного октета.
    let mask = 0xffu8 << (8 - rest);
    (a[full] & mask) == (b[full] & mask)
}

/// Сверить два IPv6-адреса по старшим битам префикса.
fn in_subnet_v6(a: [u8; 16], b: [u8; 16], prefix_len: usize) -> bool {
    if prefix_len > 128 {
        return false;
    }
    let full = prefix_len / 8;
    if a[..full] != b[..full] {
        return false;
    }
    let rest = prefix_len % 8;
    if rest == 0 {
        return true;
    }
    let mask = 0xffu8 << (8 - rest);
    (a[full] & mask) == (b[full] & mask)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::initdata::{TelegramUser, VerifiedInitData};
    use axum::body::Body;
    use axum::http::Request as HttpRequest;
    use std::net::Ipv4Addr;

    fn auth_user(uid: i64) -> AuthUser {
        let user = TelegramUser {
            id: uid,
            first_name: "Ильдар".to_owned(),
            last_name: None,
            username: None,
            language_code: None,
            is_premium: None,
        };
        AuthUser {
            id: uid,
            user: user.clone(),
            init_data: Some(VerifiedInitData {
                user: user.clone(),
                auth_date: 1_800_000_000,
                query_id: None,
            }),
            source: crate::auth::AuthSource::InitData,
            device_id: None,
        }
    }

    /// Прокси-запись для доверенного клиента.
    fn proxy(spec: &str) -> TrustedProxy {
        TrustedProxy::from_str(spec).expect("валидный прокс-литерал")
    }

    /// Запрос с заголовком и сокет-пиром.
    fn request_with(header: &str, value: &str, peer: Option<SocketAddr>) -> Request {
        let mut builder = HttpRequest::builder().uri("/limited");
        if let Some(peer) = peer {
            builder = builder.extension(ConnectInfo(peer));
        }
        builder
            .header(header, value)
            .body(Body::empty())
            .expect("valid request")
    }

    #[test]
    fn parsed_proxies_drop_invalid_entries_only() {
        // Одна опечатка в списке не должна отключать доверие ко всем остальным
        // записям (и не должна выглядеть принятой).
        let config = <Config as clap::Parser>::try_parse_from([
            "plannir",
            "--database-url",
            "postgres://localhost/db",
            "--trusted-proxy-cidrs",
            "10.0.0.0/8,мусор",
        ])
        .expect("аргументы разбираются");
        let proxies = parsed_proxies(&config);
        assert_eq!(
            proxies.len(),
            1,
            "верная запись остаётся, неверная отброшена"
        );
        assert_eq!(proxies[0].prefix_len, 8);
    }

    /// Запрос со значением заголовка из сырых байт (не-ASCII хопы).
    fn request_with_bytes(header: &str, value: &[u8], peer: Option<SocketAddr>) -> Request {
        let mut builder = HttpRequest::builder().uri("/limited");
        if let Some(peer) = peer {
            builder = builder.extension(ConnectInfo(peer));
        }
        builder
            .header(
                header,
                axum::http::HeaderValue::from_bytes(value).expect("значение заголовка"),
            )
            .body(Body::empty())
            .expect("valid request")
    }

    #[test]
    fn auth_user_wins_over_client_ip() {
        let mut request = request_with(
            FORWARDED_FOR,
            "10.0.0.1",
            Some("10.0.0.1:54321".parse().unwrap()),
        );
        request.extensions_mut().insert(auth_user(777));
        assert_eq!(subject_of(&request, &[]), "uid:777");
    }

    #[test]
    fn untrusted_peer_ignores_forwarded_for() {
        // Пир не доверенный — берём remote_addr, а не X-Forwarded-For.
        let request = request_with(
            FORWARDED_FOR,
            "1.2.3.4, 5.6.7.8",
            Some("203.0.113.7:0".parse().unwrap()),
        );
        assert_eq!(subject_of(&request, &[]), "anon:203.0.113.7");
    }

    #[test]
    fn trusted_proxy_uses_rightmost_hop() {
        // Пир из доверенных — крайний правый валидный хоп X-Forwarded-For.
        // Хоп намеренно ОТЛИЧЕН от адреса пира: иначе испытание зеленело бы и при
        // полностью проигнорированном заголовке (субъект всё равно равен пиру).
        let proxies = vec![proxy("10.0.0.5")];
        let request = request_with(
            FORWARDED_FOR,
            "203.0.113.7, 10.0.0.1, 1.2.3.4",
            Some("10.0.0.5:0".parse().unwrap()),
        );
        assert_eq!(subject_of(&request, &proxies), "anon:1.2.3.4");
    }

    #[test]
    fn forwarded_for_survives_non_ascii_hop() {
        // Не-ASCII байт в клиентском хопе не должен выбрасывать заголовок целиком:
        // крайний правый валидный хоп по-прежнему находится.
        let proxies = vec![proxy("10.0.0.5")];
        let request = request_with_bytes(
            FORWARDED_FOR,
            "1.2.3.4, не-ip".as_bytes(),
            Some("10.0.0.5:0".parse().unwrap()),
        );
        assert_eq!(subject_of(&request, &proxies), "anon:1.2.3.4");
    }

    #[test]
    fn forwarded_for_takes_last_header_line() {
        // Прокси, добавляющий отдельную строку заголовка, побеждает клиентскую:
        // читается последняя строка, а не первая.
        let proxies = vec![proxy("10.0.0.5")];
        let request = HttpRequest::builder()
            .uri("/limited")
            .extension(ConnectInfo("10.0.0.5:0".parse::<SocketAddr>().unwrap()))
            .header(FORWARDED_FOR, "203.0.113.7")
            .header(FORWARDED_FOR, "1.2.3.4")
            .body(Body::empty())
            .expect("valid request");
        assert_eq!(subject_of(&request, &proxies), "anon:1.2.3.4");
    }

    #[test]
    fn mapped_proxy_literal_matches_itself_and_ipv4_peer() {
        // Запись `::ffff:a.b.c.d` — тот же IPv4-адрес: совпадает и с IPv4-пиром,
        // и с mapped-пиром (до правки не совпадала ни с чем).
        let proxies = vec![proxy("::ffff:10.0.0.5")];
        let v4 = request_with(
            FORWARDED_FOR,
            "1.2.3.4",
            Some("10.0.0.5:0".parse().unwrap()),
        );
        assert_eq!(subject_of(&v4, &proxies), "anon:1.2.3.4");
        let mapped = request_with(
            FORWARDED_FOR,
            "1.2.3.4",
            Some("[::ffff:10.0.0.5]:0".parse().unwrap()),
        );
        assert_eq!(subject_of(&mapped, &proxies), "anon:1.2.3.4");
        // Сосед по адресу не доверен: субъект — адрес соединения.
        let other = request_with(
            FORWARDED_FOR,
            "1.2.3.4",
            Some("10.0.0.6:0".parse().unwrap()),
        );
        assert_eq!(subject_of(&other, &proxies), "anon:10.0.0.6");
    }

    #[test]
    fn mapped_proxy_literal_keeps_ipv4_prefix() {
        // `/120` над mapped-литералом — это `/24` над IPv4-адресом.
        let proxies = vec![proxy("::ffff:10.0.0.0/120")];
        let inside = request_with(
            FORWARDED_FOR,
            "1.2.3.4",
            Some("10.0.0.77:0".parse().unwrap()),
        );
        assert_eq!(subject_of(&inside, &proxies), "anon:1.2.3.4");
        let outside = request_with(
            FORWARDED_FOR,
            "1.2.3.4",
            Some("10.1.0.1:0".parse().unwrap()),
        );
        assert_eq!(subject_of(&outside, &proxies), "anon:10.1.0.1");
    }

    #[test]
    fn trusted_proxy_skips_bad_hops_but_falls_through() {
        // Все хопы плохие/пустые → доверенного клиента нет, адрес = unknown.
        let proxies = vec![proxy("10.0.0.5")];
        let request = request_with(FORWARDED_FOR, "  , unknown, ", None);
        assert_eq!(subject_of(&request, &proxies), UNKNOWN_SUBJECT);
    }

    #[test]
    fn empty_forwarded_for_when_trusted_falls_back_to_peer() {
        // Прокси доверенный, X-Forwarded-For пуст — берём сокет-пир.
        let proxies = vec![proxy("10.0.0.5")];
        let request = request_with(FORWARDED_FOR, "", Some("10.0.0.5:0".parse().unwrap()));
        assert_eq!(subject_of(&request, &proxies), "anon:10.0.0.5");
    }

    #[test]
    fn no_peer_no_header_is_unknown_even_when_trusted() {
        // Никакого сокета нет — доверенного адреса взять неоткуда.
        let proxies = vec![proxy("10.0.0.5")];
        let request = request_with(FORWARDED_FOR, "198.51.100.9", None);
        assert_eq!(subject_of(&request, &proxies), UNKNOWN_SUBJECT);
    }

    #[test]
    fn trusted_proxy_in_ipv6_subnet() {
        // 2001:db8::/32 — доверенная подсеть; пир попадает по старшим битам.
        let proxies = vec![proxy("2001:db8::/32")];
        let request = request_with(
            FORWARDED_FOR,
            "2001:dead::1, 2001:db8::1",
            Some("[2001:db8::2:0]:0".parse().unwrap()),
        );
        assert_eq!(subject_of(&request, &proxies), "anon:2001:db8::1");
    }

    #[test]
    fn ipv4_mapped_v6_strips_mask_prefix() {
        // Маршрут ::ffff:10.0.0.9 мапится в IPv4 в подсеть 10.0.0.0/24.
        let proxies = vec![proxy("10.0.0.0/24")];
        let request = request_with(
            FORWARDED_FOR,
            "::ffff:10.0.0.9",
            Some("[::ffff:10.0.0.9]:0".parse().unwrap()),
        );
        assert_eq!(subject_of(&request, &proxies), "anon:10.0.0.9");
    }

    #[test]
    fn untrusted_subnet_is_not_matched() {
        // Тот же хоп, но не из доверенной подсети — берём remote_addr.
        let proxies = vec![proxy("10.0.0.0/24")];
        let request = request_with(
            FORWARDED_FOR,
            "192.0.2.1",
            Some("192.0.2.1:0".parse().unwrap()),
        );
        assert_eq!(subject_of(&request, &proxies), "anon:192.0.2.1");
    }

    #[test]
    fn masked_trailing_bits_are_matched() {
        // Префкс не кратный 8: стираем/сравниваем только старшие значимые биты.
        let proxies = vec![proxy("10.0.0.0/25")];
        let request = request_with(
            FORWARDED_FOR,
            "10.0.0.5",
            Some("10.0.0.5:0".parse().unwrap()),
        );
        assert_eq!(subject_of(&request, &proxies), "anon:10.0.0.5");
        let request = request_with(
            FORWARDED_FOR,
            "10.0.0.6",
            Some("10.0.0.6:0".parse().unwrap()),
        );
        assert_eq!(subject_of(&request, &proxies), "anon:10.0.0.6");
    }

    #[test]
    fn real_ip_is_used_when_forwarded_for_is_absent_and_trusted() {
        let proxies = vec![proxy("10.0.0.5")];
        let request = request_with(REAL_IP, "198.51.100.9", Some("10.0.0.5:0".parse().unwrap()));
        assert_eq!(subject_of(&request, &proxies), "anon:198.51.100.9");
    }

    #[test]
    fn subject_keys_are_namespaced() {
        assert_eq!(user_subject(42), "uid:42");
        assert_eq!(anonymous_subject("127.0.0.1"), "anon:127.0.0.1");
    }

    #[test]
    fn proxy_literals_parse_including_prefix_and_ipv6() {
        assert_eq!(
            TrustedProxy::from_str("10.0.0.5"),
            Some(TrustedProxy {
                addr: IpAddr::V4("10.0.0.5".parse().unwrap()),
                prefix_len: 32
            })
        );
        assert_eq!(
            TrustedProxy::from_str("10.0.0.0/24"),
            Some(TrustedProxy {
                addr: IpAddr::V4("10.0.0.0".parse().unwrap()),
                prefix_len: 24
            })
        );
        // IPv4-in-IPv6 литерал сводится к IPv4 и к IPv4-префиксу.
        assert_eq!(
            TrustedProxy::from_str("::ffff:10.0.0.9"),
            Some(TrustedProxy {
                addr: IpAddr::V4("10.0.0.9".parse().unwrap()),
                prefix_len: 32
            })
        );
        assert_eq!(
            TrustedProxy::from_str("::ffff:10.0.0.0/120"),
            Some(TrustedProxy {
                addr: IpAddr::V4("10.0.0.0".parse().unwrap()),
                prefix_len: 24
            })
        );
        // Префикс короче самой свёртки (`/96` и меньше) или равный ей смысла не
        // имеет: IPv4-части в такой подсети нет — запись отбрасываем.
        assert_eq!(TrustedProxy::from_str("::ffff:10.0.0.0/96"), None);
        assert_eq!(TrustedProxy::from_str("::ffff:10.0.0.0/24"), None);
        assert_eq!(
            TrustedProxy::from_str("2001:db8::/32"),
            Some(TrustedProxy {
                addr: IpAddr::V6("2001:db8::".parse().unwrap()),
                prefix_len: 32
            })
        );
        assert_eq!(TrustedProxy::from_str(""), None);
        assert_eq!(TrustedProxy::from_str("garbage"), None);
        assert_eq!(TrustedProxy::from_str("10.0.0.0/33"), None);
        assert_eq!(TrustedProxy::from_str("10.0.0.0/abc"), None);
    }

    #[test]
    fn in_subnet_matches_prefix_edges() {
        // /25 от 10.0.0.128 — входят только адреса второй половины последнего октета.
        let subnet = proxy("10.0.0.128/25");
        assert!(in_subnet(&"10.0.0.129".parse().unwrap(), subnet.addr, 25));
        assert!(in_subnet(&"10.0.0.255".parse().unwrap(), subnet.addr, 25));
        assert!(!in_subnet(&"10.0.0.127".parse().unwrap(), subnet.addr, 25));
        assert!(!in_subnet(&"10.0.1.1".parse().unwrap(), subnet.addr, 25));
        // /32 — только точное совпадение.
        let host = proxy("10.0.0.5");
        assert!(in_subnet(&"10.0.0.5".parse().unwrap(), host.addr, 32));
        assert!(!in_subnet(&"10.0.0.6".parse().unwrap(), host.addr, 32));
    }

    #[test]
    fn v4_mapped_uses_ipv4_mask_bits() {
        let trusted = proxy("::ffff:10.0.0.0/120");
        // Значимые 24 бита — в первых 3 октетах (IPv4 в правильном порядке).
        assert_eq!(trusted.prefix_len, 24);
        assert!(in_subnet(
            &IpAddr::from(Ipv4Addr::new(10, 0, 0, 9)),
            trusted.addr,
            trusted.prefix_len
        ));
        // Другой адрес — false.
        assert!(!in_subnet(
            &IpAddr::from(Ipv4Addr::new(10, 1, 0, 9)),
            trusted.addr,
            trusted.prefix_len
        ));
    }
}
