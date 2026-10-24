//! Middleware `x-request-id`: проброс/генерация идентификатора запроса.
//!
//! Входящий заголовок принимается, если он непустой и не длиннее 128 символов,
//! иначе генерируется UUIDv4. Итоговый идентификатор попадает в span трассировки
//! (все логи запроса помечены им) и возвращается клиенту тем же заголовком.

use std::time::Instant;

use axum::extract::Request;
use axum::http::{HeaderName, HeaderValue};
use axum::middleware::Next;
use axum::response::Response;
use tracing::Instrument as _;

/// Заголовок с идентификатором запроса.
pub const HEADER: HeaderName = HeaderName::from_static("x-request-id");

/// Максимальная длина принимаемого идентификатора.
const MAX_ID_LEN: usize = 128;

/// Проставить идентификатор запроса в span и в ответ.
///
/// Здесь же снимается гистограмма длительности запросов (P9-T2, `HttpP95Slow`):
/// middleware — единственная точка, через которую проходят все запросы, поэтому
/// инструментировать отдельные хендлеры не нужно. `/metrics` исключён, иначе
/// скрейп Prometheus сам себя записывал бы в гистограмму.
pub async fn request_id(mut req: Request, next: Next) -> Response {
    let id = incoming(&req).unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    req.headers_mut().insert(HEADER, header_value(&id));

    let span = tracing::info_span!(
        "http",
        request_id = %id,
        method = %req.method(),
        path = %req.uri().path(),
    );

    let is_metrics = req.uri().path() == "/metrics";
    let started = Instant::now();

    let mut response = next.run(req).instrument(span).await;
    response.headers_mut().insert(HEADER, header_value(&id));

    if !is_metrics {
        crate::metrics::record_http_duration_secs(started.elapsed().as_secs_f64());
    }

    response
}

/// Валидный входящий идентификатор (или `None` — тогда генерируем свой).
fn incoming(req: &Request) -> Option<String> {
    let raw = req.headers().get(&HEADER)?.to_str().ok()?;
    if raw.is_empty() || raw.len() > MAX_ID_LEN {
        return None;
    }
    Some(raw.to_owned())
}

/// Значение заголовка; невалидное значение невозможно (id — ASCII/uuid).
fn header_value(id: &str) -> HeaderValue {
    HeaderValue::from_str(id).unwrap_or_else(|_| HeaderValue::from_static("invalid"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_name_is_lowercase() {
        assert_eq!(HEADER.as_str(), "x-request-id");
    }

    #[test]
    fn generated_id_is_ascii_and_bounded() {
        let value = header_value(&uuid::Uuid::new_v4().to_string());
        let id = value.to_str().unwrap_or_default();
        assert!(id.is_ascii());
        assert!(id.len() <= MAX_ID_LEN);
    }
}
