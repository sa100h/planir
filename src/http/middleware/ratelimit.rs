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
//!   подделать легко). Спарсённый адрес сверяем с ближайшим действительным
//!   адресом из списка доверенных прокси; есть совпадение — доверяем.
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
        .filter_map(|spec| TrustedProxy::from_str(spec))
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
        (true, _) => last_hop.or(peer_ip.map(|ip| ip.to_string())),
        (false, Some(ip)) => Some(ip.to_string()),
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

/// Собрать крайний правый валидный хоп из `X-Forwarded-For`.
///
/// Строится справа налево, пока встречается допустимый IPv4/IPv6 адрес
/// (отбрасывая служебные `IPv4-mapped` и `unknown`); `None` — хопов нет или все
/// плохие.
fn forwarded_for_last_hop(request: &Request) -> Option<String> {
    let headers = request.headers();
    let raw = headers
        .get(FORWARDED_FOR)
        .and_then(|value| value.to_str().ok())?;
    if let Some(hop) = raw.rsplit(',').next_back() {
        let hop = hop.trim();
        let parsed = IpAddr::from_str(hop)
            .ok()
            .filter(|ip| !ip.is_unspecified())?;
        return Some(parsed.to_string());
    }
    None
}

/// Собрать валидный адрес из `X-Real-IP`.
fn real_ip(request: &Request) -> Option<String> {
    let headers = request.headers();
    let raw = headers.get(REAL_IP).and_then(|value| value.to_str().ok())?;
    let ip = IpAddr::from_str(raw.trim())
        .ok()
        .filter(|ip| !ip.is_unspecified())?;
    Some(ip.to_string())
}

/// Попал ли `ip` в подсеть доверенного прокса (в одном семействе, маскируя IPv4-mapped).
///
/// IPv4/IPv4 и IPv6/IPv6 сверяются по старшим битам согласно длине префкса.
/// IPv6-адрес, содержащий IPv4-in-IPv6 (`::ffff:1.2.3.4`), маппится в
/// шестнадцатеричную форму, прежде чем масцировать по битам.
fn in_subnet(ip: &IpAddr, proxy_ip: IpAddr, prefix_len: usize) -> bool {
    match (ip, proxy_ip) {
        // IPv4 сверяется со свернутым в IPv4 IPv4-in-IPv6 адресом.
        (IpAddr::V4(a), IpAddr::V4(b)) => in_subnet_v4(a.octets(), b.octets(), prefix_len),
        // IPv6 сверяется со снятым IPv4-in-IPv6 адресом.
        (IpAddr::V6(a), IpAddr::V6(b)) => in_subnet_v6(
            strip_v4_mapped(a.octets()),
            strip_v4_mapped(b.octets()),
            prefix_len,
        ),
        // Разные семейства не совпадают — доверять нельзя (иначе маппинг
        // IPv4-in-IPv6 привёл бы к ложному matю по старшим битам).
        _ => false,
    }
}

/// Сверить два IPv4-октета по старшим битам.
fn in_subnet_v4(a: [u8; 4], b: [u8; 4], prefix_len: usize) -> bool {
    let bytes = prefix_len.div_ceil(8);
    for i in 0..bytes {
        if a[i] != b[i] {
            return false;
        }
    }
    let remaining_bits = if prefix_len.is_multiple_of(8) {
        0
    } else {
        8 - (prefix_len % 8)
    };
    if remaining_bits == 0 {
        return true;
    }
    // Оставшиеся младшие биты последнего октета должны совпадать.
    let mask = 0xff >> remaining_bits;
    (a[bytes - 1] & mask) == (b[bytes - 1] & mask)
}

/// Сверить два IPv6-октета по старшим битам.
fn in_subnet_v6(a: [u8; 16], b: [u8; 16], prefix_len: usize) -> bool {
    let bytes = prefix_len.div_ceil(8);
    for i in 0..bytes {
        if a[i] != b[i] {
            return false;
        }
    }
    let remaining_bits = if prefix_len.is_multiple_of(8) {
        0
    } else {
        8 - (prefix_len % 8)
    };
    if remaining_bits == 0 {
        return true;
    }
    let mask = 0xff >> remaining_bits;
    (a[bytes - 1] & mask) == (b[bytes - 1] & mask)
}

/// Снять IPv4-in-IPv6 маппинг из шестнадцатеричного литерала.
///
/// Если проверяемый адрес — `::ffff:1.2.3.4`, обнуляем направляющие 80 бит,
/// чтобы маска из двух октетов `ff ff` верно попала на iPv4-часть. Входящий
/// адрес прокса не трогает (он уже шестнадцатеричный), только проверяемый.
fn strip_v4_mapped(a: [u8; 16]) -> [u8; 16] {
    if a[10..12] == [0xff, 0xff] {
        let mut mapped = a;
        mapped[10..16].copy_from_slice(&[0, 0, 0, 0, 0, 0]);
        return mapped;
    }
    a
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
            init_data: VerifiedInitData {
                user: user.clone(),
                auth_date: 1_800_000_000,
                query_id: None,
            },
            user,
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
        let proxies = vec![proxy("10.0.0.5")];
        let request = request_with(
            FORWARDED_FOR,
            "203.0.113.7, 10.0.0.1, 10.0.0.5",
            Some("10.0.0.5:0".parse().unwrap()),
        );
        assert_eq!(subject_of(&request, &proxies), "anon:10.0.0.5");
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
            Some("2001:db8::2:0".parse().unwrap()),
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
            Some("::ffff:10.0.0.9:0".parse().unwrap()),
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
        assert_eq!(
            TrustedProxy::from_str("::ffff:10.0.0.9"),
            Some(TrustedProxy {
                addr: IpAddr::V6("::ffff:10.0.0.9".parse().unwrap()),
                prefix_len: 128
            })
        );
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
        let proxy = proxy("10.0.0.128/25");
        assert!(in_subnet(&"10.0.0.5".parse().unwrap(), proxy.addr, 25));
        assert!(!in_subnet(&"10.0.0.6".parse().unwrap(), proxy.addr, 25));
    }

    // TEMP PROBE
    #[test]
    fn probe_parse_and_rsplit() {
        use std::net::{IpAddr, SocketAddr};
        let ok_ipv6_peer: Option<SocketAddr> = "::ffff:10.0.0.9:0".parse().ok();
        println!("PROBE ::ffff:10.0.0.9:0 => {:?}", ok_ipv6_peer);
        let ok_ipv6_ip: Option<IpAddr> = "2001:db8::2:0".parse().ok();
        println!("PROBE 2001:db8::2:0 => {:?}", ok_ipv6_ip);
        let ok_peer: Option<SocketAddr> = "[2001:db8::2]:5000".parse().ok();
        println!("PROBE [2001:db8::2]:5000 => {:?}", ok_peer);
        println!("PROBE rsplit next: {:?}, last (right): {:?}",
            v.rsplit(',').next(),
            v.rsplit(',').next_back());
    }

    #[test]
    fn v4_mapped_uses_ipv4_mask_bits() {
        let proxy = proxy("::ffff:10.0.0.0/24");
        // Значимые 24 бита — в первых 3 октетах (IPv4 в правильном порядке).
        assert!(in_subnet(
            &IpAddr::from(Ipv4Addr::new(10, 0, 0, 9)),
            proxy.addr,
            24
        ));
        // Разные семейства/глубина — false.
        assert!(!in_subnet(
            &IpAddr::from(Ipv4Addr::new(10, 1, 0, 9)),
            proxy.addr,
            24
        ));
    }
}
