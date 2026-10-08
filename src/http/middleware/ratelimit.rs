//! Middleware лимита запросов (P1-T3).
//!
//! Субъект лимита: `uid:{id}` из [`AuthUser`], если auth-слой положил его в
//! расширения запроса, иначе `anon:{ip}` по адресу клиента. Порядок разбора
//! адреса: `X-Forwarded-For` (первый хоп), `X-Real-IP`, `ConnectInfo<SocketAddr>`;
//! если ничего нет — `anon:unknown`.
//!
//! Превышение — `429 Too Many Requests` с заголовком `Retry-After` (секунды) и
//! телом в общем формате [`AppError`]. Недоступный Redis — fail-open (см.
//! [`crate::ratelimit`]).
//!
//! Подключение к группе маршрутов (одна строка, слой работает только на
//! совпавших маршрутах — `/healthz` и `/readyz` лимитировать нельзя):
//!
//! ```text
//! let routes = ratelimit::route_layer(routes, state.clone(), Scope::Api);
//! ```

use std::net::SocketAddr;

use axum::Router;
use axum::extract::{ConnectInfo, Request};
use axum::middleware::Next;
use axum::response::{IntoResponse as _, Response};

use crate::auth::AuthUser;
use crate::error::AppError;
use crate::ratelimit::{self, Decision, Scope};
use crate::state::AppState;

/// Заголовок с исходным адресом клиента (первый хоп списка).
const FORWARDED_FOR: &str = "x-forwarded-for";
/// Заголовок с адресом клиента от обратного прокси.
const REAL_IP: &str = "x-real-ip";
/// Субъект, когда адрес клиента неизвестен вовсе.
const UNKNOWN_SUBJECT: &str = "anon:unknown";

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
    let subject = subject_of(&request);
    match ratelimit::check(&state, scope, &subject).await {
        Decision::Limited { retry_after } => {
            AppError::TooManyRequests { retry_after }.into_response()
        }
        Decision::Allowed { .. } | Decision::FailOpen => next.run(request).await,
    }
}

/// Субъект лимита для запроса.
pub fn subject_of(request: &Request) -> String {
    if let Some(user) = request.extensions().get::<AuthUser>() {
        return user_subject(user.id);
    }
    match client_ip(request) {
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

/// Адрес клиента по заголовкам прокси или из расширений соединения.
fn client_ip(request: &Request) -> Option<String> {
    let headers = request.headers();

    if let Some(raw) = headers
        .get(FORWARDED_FOR)
        .and_then(|value| value.to_str().ok())
    {
        let first = raw.split(',').map(str::trim).find(|hop| !hop.is_empty());
        if let Some(hop) = first {
            return Some(hop.to_owned());
        }
    }

    if let Some(raw) = headers.get(REAL_IP).and_then(|value| value.to_str().ok()) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }

    request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| info.0.ip().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::initdata::{TelegramUser, VerifiedInitData};
    use axum::body::Body;
    use axum::http::Request as HttpRequest;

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

    fn request_with_ip(header: &str, value: &str) -> Request {
        HttpRequest::builder()
            .uri("/limited")
            .header(header, value)
            .body(Body::empty())
            .unwrap_or_else(|_| HttpRequest::new(Body::empty()))
    }

    #[test]
    fn auth_user_wins_over_client_ip() {
        let mut request = request_with_ip(FORWARDED_FOR, "10.0.0.1");
        request.extensions_mut().insert(auth_user(777));
        assert_eq!(subject_of(&request), "uid:777");
    }

    #[test]
    fn forwarded_for_uses_first_hop() {
        let request = request_with_ip(FORWARDED_FOR, "203.0.113.7, 10.0.0.1");
        assert_eq!(subject_of(&request), "anon:203.0.113.7");
    }

    #[test]
    fn real_ip_is_used_when_forwarded_for_is_absent() {
        let request = request_with_ip(REAL_IP, "198.51.100.9");
        assert_eq!(subject_of(&request), "anon:198.51.100.9");
    }

    #[test]
    fn empty_forwarded_for_falls_through_to_unknown() {
        let request = request_with_ip(FORWARDED_FOR, "  ");
        assert_eq!(subject_of(&request), "anon:unknown");
    }

    #[test]
    fn subject_keys_are_namespaced() {
        assert_eq!(user_subject(42), "uid:42");
        assert_eq!(anonymous_subject("127.0.0.1"), "anon:127.0.0.1");
    }
}
