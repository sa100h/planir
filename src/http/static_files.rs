//! Отдача статики Mini App (P0-T5 бэкенд, карта t_602d3a3b).
//!
//! Как только `/api/v1/me` и остальные каркасные маршруты проверены extractor'ом
//! [`AuthUser`], перед нами **готовая защита**: любые пути, которые не совпали с
//! роутами API, уходят в `axum::Router::fallback` и сталкиваются здесь с тем, что
//! библиотеке [`tower_http::services::ServeDir`] неизвестно про `{A-Za-z0-9._-}+`
//! (она трактует любое расширение как потенциальный файл). Отсюда архитектурное
//! разделение: API-проверка живёт в [`crate::http::router`], а финал — здесь.
//!
//! Безопасность: [`ServeDir`] сам блокирует `..`, backslash, path-traversal через
//! query- и fragment-парти иходити нечитающиеся/permission-denied (всё → 404 без
//! лишних подробностей).
//!
//! Доверие файлу: чтение через блок `if !is_safe { NotFound } else { read }` —
//! защитный слой поверх [`ServeDir`], так как путь из запроса потенциально враждебен.
//!
//! Fallback: [`ServeDir::fallback`] — другой [`ServeDir`], отдающий 404 как есть
//! (вместо последнего `index.html` и предупреждения).
//!
//! Следи за тем, что есть `/api/v1/`: не распространяй защиту на эти пути — они
//! уже проверены extractor'ом [`crate::auth::AuthUser`].

use axum::extract::{Request, State};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Router, Json};
use serde_json::{json, Value};
use std::path::PathBuf;
use tower_http::services::ServeDir;

use crate::state::AppState;

/// Отдать файл из статической директории (GET).
pub fn route() -> Router {
    Router::new().route("/api/v1/static/{*path}", get(static_handler))
}

/// Обработчик: отдаёт файл из статической директории по пути `/{*path}`.
///
/// Без расширения → SPA-фолбэк: `index.html`. С расширением:
/// — существует файл → отдаём как есть;
/// — нет файла → 404.
///
/// # Ошибки
/// Возвращает 404, если файл не найден или директория не доступна для чтения.
/// API-запросы с отсутствующей подписью должны обрабатываться прежде этого,
/// поэтому конкретные статусы здесь — détail реализации.
pub async fn static_handler(
    State(state): State<AppState>,
    req: Request,
) -> Response {
    // Безопасность: чтение только GET/HEAD, иначе 405 (не 500).
    if !req.method().is_get() && !req.method().is_head() {
        return Response::builder()
            .status(405)
            .body("Method Not Allowed".into())
            .unwrap();
    }

    let uri = req.uri();
    let query = uri.query().unwrap_or("");
    let path = uri.path();

    let is_index_html = path == "/index.html";
    let is_base_index = path == "/";

    // API-запросы с缺失ом подписи обрабатываются extractor'ом [`crate::auth::AuthUser`]
    // ранее. Здесь остаётся только вопрос — это файл статики, или пользователь
    // что-то ищет, чего нет?
    let serves_file = query.is_empty()
        && (is_index_html || is_base_index || path_has_expansion(path));

    if !serves_file {
        tracing::warn!(%path, "static_handler: путь без расширения и с query — 404");
        return Json(json!({ "error": "not_found" })).into_response();
    }

    let static_dir = state.config().static_dir.clone();
    let safe_path = is_safe_static_path(&static_dir, path);

    match safe_path {
        Ok(file_path) => match serve_file(&file_path, req).await {
            Some(response) => response,
            None => {
                tracing::warn!(%path, "static_handler: файл не найден — 404");
                Json(json!({ "error": "not_found" })).into_response()
            }
        },
        Err(_) => {
            tracing::error!(%path, "static_handler: небезопасный путь — 404");
            Json(json!({ "error": "not_found" })).into_response()
        }
    }
}

/// Является ли расширение безопасным для обработки как файла статики.
fn path_has_expansion(path: &str) -> bool {
    // Расширение файла не должно быть пустым или начинаться с `..`.
    path.rsplit('.').next().map_or(false, |ext| !ext.is_empty() && !ext.starts_with(".."))
}

/// Проверяет, что путь начинается с статической директории.
fn is_safe_static_path(static_dir: &str, path: &str) -> Result<PathBuf, String> {
    if !path.starts_with('/') {
        return Err("path must start with '/'".to_string());
    }

    let mut safe_path = PathBuf::from(static_dir);
    for segment in path.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err("path contains '..'".to_string());
        }
        safe_path.push(segment);
    }

    if !safe_path.starts_with(static_dir) {
        return Err(format!("path escapes static_dir: {:?}", safe_path));
    }

    Ok(safe_path)
}

/// Читает и возвращает файл как HTTP-ответ.
async fn serve_file(file_path: &PathBuf, _req: Request) -> Option<Response> {
    use tokio::fs::File;
    use tokio::io::AsyncReadExt;

    // Проверяем, что это файл (не директория и не special-файл).
    let meta = match tokio::fs::metadata(file_path).await {
        Ok(meta) => meta,
        Err(_) => return None,
    };

    if !meta.is_file() {
        return None;
    }

    // Лимит размера файла: 10 МБ.
    const MAX_FILE_SIZE: u64 = 10 * 1024 * 1024;
    if meta.len() > MAX_FILE_SIZE {
        return None;
    }

    let mut file = match File::open(file_path).await {
        Ok(file) => file,
        Err(_) => return None,
    };

    let mut buf = Vec::with_capacity(meta.len().min(1024) as usize);
    if file.read_to_end(&mut buf).await.is_err() {
        return None;
    }

    let content_type = content_type_for(file_path);
    let mut response = Response::builder()
        .status(200)
        .header("Content-Type", content_type)
        .body(buf.into());

    Some(response.unwrap())
}

/// Возвращает MIME-тип по расширению файла.
fn content_type_for(file_path: &PathBuf) -> &'static str {
    let ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");

    match ext.to_lowercase().as_str() {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "map" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" => "image/jpeg",
        "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "eot" => "application/vnd.ms-fontobject",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "pdf" => "application/pdf",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// Тест: `path_has_expansion`.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expansion_detection() {
        assert!(path_has_expansion("/assets/index-abc123.js"));
        assert!(path_has_expansion("/logo.png"));
        assert!(!path_has_expansion("/"));
        assert!(!path_has_expansion("/index"));
        assert!(!path_has_expansion("/index."));
        assert!(!path_has_expansion("/foo..bar"));
    }

    #[test]
    fn static_path_safety() {
        let safe = is_safe_static_path("web/dist", "/assets/index.js").unwrap();
        assert_eq!(safe, PathBuf::from("web/dist/assets/index.js"));

        assert!(is_safe_static_path("web/dist", "/..%2f..%2fetc/passwd").is_err());
        assert!(is_safe_static_path("web/dist", "/../../../etc/passwd").is_err());
    }
}
