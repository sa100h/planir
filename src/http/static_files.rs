//! Отдача статики Mini App (карта t_602d3a3b).
//!
//! [`tower_http::services::ServeDir`] — готовый обработчик статических файлов:
//! защищает от path traversal (`..`, backslash), игнорирует query/fragment,
//! ограничивает размер тела, ловит range-запросы и определяет mime по расширению.
//! По умолчанию `append_index_html_on_directories = true`: запрос к
//! реальному каталогу (в том числе `/`) отдаёт `index.html`, поэтому SPA-фолбэк
//! уже встроен — `GET /` → `web/dist/index.html`.
//!
//! Дизайн карты: каркасные (`/healthz`, `/readyz`, `/api/v1/*`, webhook,
//! `/privacy-policy`) и бизнес-маршруты остаются *поведенчески* симметричными —
//! все ответы через единый [`crate::error::AppError`] и копирование тела. Отсюда
//! архитектурное разделение: API-проверка живёт в [`crate::http::router`], а
//! «всё остальное» — в [`axum::Router::fallback`], где сидит [`ServeDir`].
//!
//! API-запросы без подписи уже обработаны extractor'ом
//! [`crate::auth::AuthUser`] в [`crate::http::router`], а `/healthz` и `/readyz`
//! записаны в нём же. Поэтому fallback — это *финал*: тихий 404 или файл
//! статики, без путей к внутренностям.
//!
//! Проверка безопасности (`..`, backslash) находится внутри [`ServeDir`]; от
//! path traversal-атак защищает библиотека, автор не ответствен за ослабление
//! её поведения.

use tower_http::services::ServeDir;

use crate::state::AppState;

/// Отдать статику Mini App через fallback.
///
/// `GET /` → `index.html` (SPA); путь с расширением → файл или 404.
///
/// Возвращает [`ServeDir`] как есть — это `tower::Service`, а не axum `Handler`,
/// поэтому он монтируется через [`axum::Router::fallback_service`] в
/// [`crate::http::router`].
pub fn route(state: &AppState) -> ServeDir {
    let static_dir = state.config().static_dir.clone();

    // Один warn при старте: стенд без фронта должен включиться, но владелец
    // должен увидеть, что `/` теперь отдаёт 404. Директорию проверяем один раз —
    // route() вызывается в `src/bin/server.rs`.
    if !std::path::Path::new(&static_dir).is_dir() {
        tracing::warn!(
            static_dir = %static_dir,
            "static: каталог статики не найден — `/` и другие пути отдадут 404"
        );
    }

    ServeDir::new(static_dir)
}
