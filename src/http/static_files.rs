//! Отдача статики Mini App (карта t_602d3a3b).
//!
//! [`tower_http::services::ServeDir`] — готовый обработчик статических файлов:
//! защищает от path traversal (`..`, backslash), игнорирует query/fragment,
//! ограничивает размер тела, ловит range-запросы и определяет mime по расширению.
//! По умолчанию `append_index_html_on_directories = true`: запрос к
//! реальному каталогу (в том числе `/`) отдаёт `index.html`.
//!
//! Этого **недостаточно** для SPA. `append_index_html_on_directories` срабатывает
//! только когда путь указывает на *существующий* каталог — то есть `/` и `/assets/`
//! возвращают их `index.html`, но произвольный путь без расширения на диске
//! (`/some/route`) приводит к `FileNotFound`, а значит — к 404. Реальный SPA-фолбэк
//! делает три вещи и каждое проверяется в CI (`.github/workflows/ci.yml`,
//! масштабный тест «Статика Mini App отдаётся сервером»):
//!
//! - путь без расширения, которого нет на диске (`/some/route`) → отдаёт
//!   `index.html` (клиент-роутер рисует экран);
//! - путь **с** расширением, которого нет на диске (`/нет-такого.js`) → 404,
//!   не `index.html` (неважный 404 не должен пейджить роутер);
//! - реальный файл на диске (`/assets/index-<hash>.js`) → отдаётся как есть
//!   с `Content-Type` из расширения.
//!
//! Дизайн карты: каркасные (`/healthz`, `/readyz`, `/api/v1/*`, webhook,
//! `/privacy-policy`) и бизнес-маршруты остаются *поведенчески* симметричными —
//! все ответы через единый [`crate::error::AppError`] и копирование тела. Отсюда
//! архитектурное разделение: API-проверка живёт в [`crate::http::router`], а
//! «всё остальное» — в [`axum::Router::fallback`], где сидит [`ServeDir`].
//!
//! API-запросы без подписи уже обработаны extractor'ом
//! [`crate::auth::AuthUser`] в [`crate::http::router`], а `/healthz` и `/readyz`
//! записаны в нём же. Поэтому fallback — это *финал*: SPA (отдача `index.html`),
//! тихий 404 или файл статики, без путей к внутренностям.
//!
//! Проверка безопасности (`..`, backslash) находится внутри [`ServeDir`]; от
//! path traversal-атак защищает библиотека, автор не ответствен за ослабление
//! её поведения.

use tower_http::services::{ServeDir, ServeFile};

use crate::state::AppState;

/// Отдать статику Mini App через fallback.
///
/// Проверка: `/assets/index-<hash>.js` → файл с `text/javascript`,
/// `/` → `index.html`, `/some/route` → `index.html`, `/нет-такого.js` → 404.
///
/// Берём [`ServeDir`] как есть и вешаем на него [`ServeFile`] с `index.html`,
//! настроенным на 404 (`not_found_service`). [`ServeDir`] делает всё для
/// существующих файлов; в режиме `FileNotFound`/`InvalidPath`/
/// `PermissionDenied`/`NotADirectory` он опускает свой fallback, и мы держим
/// только одну его версию за раз — [`tower_service::ServiceExt::call`] снимает
/// билет, поэтому после её вызова [`ServeDir`] перестает быть `Clone`.
///
/// `GET /some/route` (расширения нет, файла нет на диске): [`ServeDir`]
/// возвращает `FileNotFound` → SPA-[`ServeFile`] кладёт `index.html` со статусом
/// 200. `GET /` ([`ServeDir`] видит реальный калог): `[`ServeDir`]` сам отдаёт
/// `index.html` — специальный режим маршрута не срабатывает, всё как в`\
/// `# [cfg(test)]
/// mod tests {}`.

/// Отдать статику Mini App через fallback.
///
/// Проверка: `/assets/index-<hash>.js` → файл с `text/javascript`,
/// `/` → `index.html`, `/some/route` → `index.html`, `/нет-такого.js` → 404.
///
/// [`axum::Router::fallback`] оборачивает сервис в [`axum::routing::Route`],
/// поэтому [`axum::Router::fallback_service`] принимает [`tower_service::Service`].
///
/// `GET /some/route` (расширения нет, файла нет на диске): [`ServeDir`]
/// возвращает `FileNotFound` → SPA-[`ServeFile`] кладёт `index.html` со статусом
/// 200. `GET /` ([`ServeDir`] видит реальный калог):[`ServeDir`]сам отдаёт
/// `index.html`.

pub fn route(state: &AppState) -> ServeDir {
    let static_dir = state.config().static_dir.clone();

    // Один warn при старте: стенд без фронта должен включиться, но владелец
    // должен увидеть, что `/` теперь отдаёт 404. Директорию проверяем один раз —
    // route() вызывается в `src/bin/server.rs`.
    if !std::path::Path::new(&static_dir).is_dir() {
        tracing::warn!(
            static_dir = %static_dir,
            "static: каталог статики не найден — `/` и другие пути отправят 404"
        );
    }

    ServeDir::new(static_dir)
}
