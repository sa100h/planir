//! Статика Mini App (карта t_602d3a3b): отдача сборки `web/dist` сервером.
//!
//! Файлы отдаёт [`ServeDir`] — библиотека сама закрывает path traversal (`..`,
//! backslash), диапазонные запросы, `Content-Type` по расширению и `404` на
//! отсутствующее. Наш код добавляет к нему фолбэк для SPA и один WARN при
//! старте, если каталога нет вовсе.
//!
//! Почему нужен свой фолбэк, а не голая [`ServeDir`]:
//! `append_index_html_on_directories = true` отдаёт `index.html` только когда
//! путь указывает на *существующий* каталог — то есть `/` и `/assets/`.
//! Произвольный путь без расширения (`/some/route`) на диске не существует,
//! поэтому `ServeDir` возвращает `FileNotFound`, и клиентский роутер Mini App
//! получает 404 вместо экрана. Фолбэк [`ServeDir::fallback`] (в отличие от
//! `not_found_service`) **не переписывает статус** ответа — значит, `index.html`
//! уезжает с `200`, как и положено SPA.
//!
//! Правило разбора пути (его воспроизводит CI-шаг «Статика Mini App отдаётся
//! сервером» в `.github/workflows/ci.yml`):
//!
//! - есть файл на диске → отдаётся как есть (`/assets/index-<hash>.js` →
//!   `200`, `Content-Type: text/javascript`);
//! - пути нет, расширения в последнем сегменте нет → `index.html` (`/`,
//!   `/some/route`) со статусом `200`;
//! - пути нет, расширение есть → `404` без подмены на `index.html`
//!   (`/нет-такого.js`): 404 файла не должен превращаться в HTML-страницу.
//!
//! Слои приложения: каркасные маршруты (`/healthz`, `/readyz`), API, webhook и
//! `/privacy-policy` смонтированы **до** этого фолбэка, поэтому статика не может
//! перекрыть работающий маршрут — она отвечает только на то, что роутер не
//! разобрал.

use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use tower_http::services::{ServeDir, ServeFile};

use crate::state::AppState;

/// Точка входа SPA — файл, который отдаётся вместо ненайденного пути.
const SPA_ENTRY: &str = "index.html";

/// CSP и гигиенические заголовки Mini App.
///
/// Значение политики совпадает с `web/CSP.md` и `web/vite.config.js`:
/// один источник правды — `web/vite.config.js`, копия здесь нужна, потому что
/// прод-площадка (Caddy) не обязана их отдавать (см. таблицу «Кто отдаёт
/// заголовки» в `web/CSP.md`). Задаём заголовки на самом ответе статики —
/// тогда Mini App открывается под CSP на каждом стенде, а не только
/// там, где стоит Caddy, и сборка `deploy/staging/miniapp-smoke.py`
/// проходит против локалки.
const CSP_POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none'; worker-src 'self'; manifest-src 'self'; frame-ancestors 'self' https://web.telegram.org https://*.telegram.org";
const PERMISSIONS_POLICY: &str = "microphone=(self), camera=(), geolocation=()";

/// Заголовки безопасности на статических ответах.
///
/// Middleware применяется к ответу целиком, включая SPA-фолбэк и 404ы от
/// `ServeDir`: SPA обязан иметь CSP, иначе человек увидит голый HTML без
/// защитных директив.
async fn static_security_headers(req: Request, next: Next) -> Response {
    let mut response = next.run(req).await;
    let headers = response.headers_mut();
    headers.insert(
        HeaderName::from_static("content-security-policy"),
        HeaderValue::from_static(CSP_POLICY),
    );
    headers.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        HeaderName::from_static("referrer-policy"),
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static(PERMISSIONS_POLICY),
    );
    response
}

/// Собрать фолбэк роутера: статика `web/dist` и SPA поверх неё.
///
/// Вызывается один раз при сборке роутера (`crate::http::router`), поэтому
/// предупреждение об отсутствующем каталоге печатается ровно один раз — на
/// старте процесса, а не на каждый запрос. Стенд без собранного фронта должен
/// подниматься: вместо статики он честно отдаёт 404.
///
/// Возвращает `Router`, потому что его ветки SPA и `ServeDir` нужно обернуть
/// единой цепочкой заголовков безопасности.
pub fn route(state: &AppState) -> Router {
    let static_dir = state.config().static_dir.clone();

    if !std::path::Path::new(&static_dir).is_dir() {
        tracing::warn!(
            static_dir = %static_dir,
            "static: каталог статики не найден — `/` и пути Mini App отдадут 404"
        );
    }

    let spa = Router::new().fallback(spa).with_state(state.clone());

    // `call_fallback_on_method_not_allowed(true)` — чтобы фолбэк видел и
    // POST/PUT/DELETE: иначе `ServeDir` сам отвечает на них `405 Method Not
    // Allowed`, а прежнее поведение роутера на неразобранный путь — `404`
    // (`tests/webhook_security.rs` это проверяет на ненастроенном webhook).
    let serve = ServeDir::new(static_dir)
        .call_fallback_on_method_not_allowed(true)
        .fallback(spa);

    Router::new()
        .fallback_service(serve)
        .layer(axum::middleware::from_fn(static_security_headers))
}

/// Фолбэк [`ServeDir`]: SPA-путь отдаёт `index.html`, путь с расширением — 404.
///
/// Вызывается только когда файла на диске нет, и получает исходный запрос
/// целиком (метод, URI, заголовки), поэтому решение принимается по настоящему
/// пути запроса, а не по пути файла.
async fn spa(State(state): State<AppState>, req: Request) -> Response {
    // Статика — только чтение: любой другой метод на неразобранном пути
    // остаётся `404`, как было до появления фолбэка.
    if req.method() != Method::GET && req.method() != Method::HEAD {
        return StatusCode::NOT_FOUND.into_response();
    }

    let path = req.uri().path().to_owned();

    // Путь серверной зоны (`/api`, `/webhook`) — не экран Mini App: неразобранный
    // путь здесь это опечатка в маршруте, и честный ответ — `404`, как было до
    // появления фолбэка. Иначе `200 text/html` с `index.html` превращает опечатку
    // в `JSON.parse` HTML у `web/src/api.js` вместо внятного `ApiError`
    // (находки 3 и 4 ревью t_0cf6af12).
    if is_server_owned(&path) {
        return StatusCode::NOT_FOUND.into_response();
    }

    // Путь с расширением — это запрос файла, а не экрана: отдаём 404, чтобы
    // клиент не получил HTML вместо, например, картинки или модуля.
    if has_extension(&path) {
        return StatusCode::NOT_FOUND.into_response();
    }

    let index = std::path::Path::new(state.config().static_dir.as_str()).join(SPA_ENTRY);
    // `ServeFile` отдаёт конкретный файл независимо от URI запроса и умеет
    // всё то же, что `ServeDir` (mime по расширению, диапазоны, потоковая
    // отдача). Запрос ему нужен только ради заголовков и метода.
    let mut file = ServeFile::new(&index);

    match file.try_call(Request::new(Body::empty())).await {
        Ok(response) => response.map(Body::new),
        Err(err) => {
            tracing::warn!(
                path = %index.display(),
                error = %err,
                "static: точка входа SPA недоступна — отдаю 404"
            );
            StatusCode::NOT_FOUND.into_response()
        }
    }
}

/// Есть ли расширение у последнего сегмента пути.
///
/// Точка в начале сегмента — начало скрытого файла, а не расширение (`/.env`);
/// точка в конце расширением не считается (`/foo.`). Оба случая уходят в SPA,
/// ровно как и путь без точки вовсе.
fn has_extension(path: &str) -> bool {
    let last_segment = path.rsplit('/').next().unwrap_or_default();

    match last_segment.rfind('.') {
        Some(dot) => dot > 0 && dot + 1 < last_segment.len(),
        None => false,
    }
}

/// Префиксы путей, которыми владеет сервер, а не клиентский роутер.
const SERVER_PREFIXES: [&str; 2] = ["/api", "/webhook"];

/// Лежит ли путь в серверной зоне: сам префикс или сегмент под ним.
///
/// Граница проверяется по `/`, поэтому `/webhookish` и `/api-docs` серверными
/// не считаются и уходят в SPA-фолбэк как обычные экраны.
fn is_server_owned(path: &str) -> bool {
    let path = path.trim_end_matches('/');
    SERVER_PREFIXES
        .iter()
        .any(|prefix| path == *prefix || path.starts_with(&format!("{prefix}/")))
}

#[cfg(test)]
mod tests {
    use super::{has_extension, is_server_owned};

    #[test]
    fn server_zone_paths_are_not_spa_screens() {
        // API и вебхук — зона сервера: неразобранный путь отдаёт 404, а не index.html.
        assert!(is_server_owned("/api"));
        assert!(is_server_owned("/api/"));
        assert!(is_server_owned("/api/v1/нет-такой-ручки"));
        assert!(is_server_owned("/webhook"));
        assert!(is_server_owned("/webhook/not-configured-path"));

        // Экраны клиентского роутера и похожие на префикс имена — не зона сервера.
        assert!(!is_server_owned("/"));
        assert!(!is_server_owned("/some/route"));
        assert!(!is_server_owned("/webhookish"));
        assert!(!is_server_owned("/api-docs"));
    }

    #[test]
    fn extension_is_read_from_the_last_segment_only() {
        // Реальные файлы сборки Vite.
        assert!(has_extension("/assets/index-DiwrgTda.js"));
        assert!(has_extension("/assets/index-DiwrgTda.css"));
        assert!(has_extension("/favicon.svg"));

        // SPA-пути клиентского роутера.
        assert!(!has_extension("/"));
        assert!(!has_extension("/some/route"));
        assert!(!has_extension("/tasks/42"));
        assert!(!has_extension("/v1.2/route"));

        // Точка не делает путь файлом, если это скрытый файл или хвостовая точка.
        assert!(!has_extension("/.env"));
        assert!(!has_extension("/foo."));
    }
}
