//! 0.4.0-10 · интеграционные испытания статики и заголовков безопасности.
//!
//! Собирают полный роутер приложения на эфемерном порту, поднимают его
//! и проверяют, что Mini App отдаёт ровно те заголовки, которые описаны в
//! `web/CSP.md` (CSP, nosniff, no-referrer, permissions-policy) — прямо на
//! ответе `/` и на ответе `/assets/*`. Это проверка противоположного
//! `deploy/staging/miniapp-smoke.py`: скрипт визуализирует стенд, испытание
//! закрепляет контракт в CI.

use std::error::Error;
use std::net::SocketAddr;

use clap::Parser as _;
use plannir::config::Config;
use plannir::state::AppState;
use sqlx::postgres::PgPoolOptions;
use tokio::net::TcpListener;

/// Заведомо недоступный Redis (loopback, порт 1) — state строится, но не соединяется.
const UNREACHABLE_REDIS: &str = "redis://127.0.0.1:1";
/// Строка PG, до которой соединение не устанавливается (`connect_lazy`).
const UNUSED_PG: &str = "postgres://unused:***@127.0.0.1:5432/unused";

/// Строка подключения для испытания: всегда ленивая, соединение не устанавливается.
fn test_config() -> Config {
    Config::parse_from([
        "plannir",
        "--database-url",
        UNUSED_PG,
        "--redis-url",
        UNREACHABLE_REDIS,
    ])
}

async fn app() -> Result<(), Box<dyn Error>> {
    // Не нужен доступный пул: static-слой отвечает только на пути статики
    // и SPA-фолбэка, в него пул никогда не лезет.
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_lazy(UNUSED_PG)?;
    let redis = redis::Client::open(UNREACHABLE_REDIS)?;
    let app_state = AppState::new(test_config(), pool, redis);

    let app = plannir::http::router(app_state);
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    tokio::spawn(async move {
        let service = app.into_make_service_with_connect_info::<SocketAddr>();
        let _ = axum::serve(listener, service).await;
    });

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()?;

    // Сначала CSP и hygiene-заголовки на `/`.
    let root = client.get(format!("http://{addr}/")).send().await?;
    let status = root.status();
    let headers = root.headers().clone();
    let body = root.text().await?;

    assert_eq!(
        status.as_u16(),
        200,
        "GET / должен отдавать 200, а не {status}"
    );
    assert!(
        body.contains("<html") || body.contains("<!doctype") || body.contains("<!DOCTYPE"),
        "GET / должен отдавать HTML"
    );
    let csp = headers
        .get("content-security-policy")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    assert!(
        csp.contains("default-src 'self'")
            && csp.contains("script-src 'self'")
            && csp.contains("frame-ancestors 'self'"),
        "CSP на `/` должен содержать default-src/script-src/frame-ancestors, получил: {csp:?}"
    );
    let nosniff = headers
        .get("x-content-type-options")
        .and_then(|v| v.to_str().ok());
    assert_eq!(
        nosniff,
        Some("nosniff"),
        "нужен X-Content-Type-Options: nosniff"
    );
    let referrer = headers.get("referrer-policy").and_then(|v| v.to_str().ok());
    assert_eq!(
        referrer,
        Some("no-referrer"),
        "нужен Referrer-Policy: no-referrer"
    );
    let permissions = headers
        .get("permissions-policy")
        .and_then(|v| v.to_str().ok());
    assert!(
        permissions.is_some_and(|v| v.contains("microphone")),
        "нужен Permissions-Policy с microphone, получил: {permissions:?}"
    );

    // Теперь `/assets/*`: один реальный файл из `web/dist/assets`.
    // Если статика в worktree не собрана — проверка пропускается с честным
    // сообщением, а не молча падает (CI собирает фронтенд перед этим тестом).
    let assets_dir = std::path::Path::new("web/dist/assets");
    if assets_dir.is_dir() {
        let mut js_asset: Option<std::path::PathBuf> = None;
        for entry in std::fs::read_dir(assets_dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("js") {
                js_asset = Some(path);
                break;
            }
        }
        if let Some(asset) = js_asset {
            let name = asset
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            let asset_resp = client
                .get(format!("http://{addr}/assets/{name}"))
                .send()
                .await?;
            assert_eq!(
                asset_resp.status().as_u16(),
                200,
                "ассет должен отдавать 200"
            );
            let ct = asset_resp
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_owned();
            assert!(
                ct.contains("javascript") || ct.contains("ecmascript"),
                "ассет JS должен отдаваться как javascript, получил: {ct:?}"
            );
            let asset_csp = asset_resp
                .headers()
                .get("content-security-policy")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_owned();
            assert!(
                asset_csp.contains("default-src 'self'"),
                "у ассета тоже должна стоять CSP, получил: {asset_csp:?}"
            );
        } else {
            eprintln!("static: web/dist/assets/*.js не найден — проверка ассета пропущена");
        }
    } else {
        eprintln!(
            "static: web/dist/assets не найден целиком — проверка ассета пропущена (собирает CI)"
        );
    }

    Ok(())
}

#[tokio::test]
async fn static_responses_carry_csp_and_hygiene_headers() -> Result<(), Box<dyn Error>> {
    app().await
}
