//! 0.4.0-10 · интеграционные испытания статики и заголовков безопасности.
//!
//! Собирают полный роутер приложения на эфемерном порту, поднимают его
//! и проверяют, что Mini App отдаёт ровно те заголовки, которые описаны в
//! `web/CSP.md` (CSP, nosniff, no-referrer, permissions-policy) — прямо на
//! ответе `/` и на ответе `/assets/*`. Это проверка противоположного
//! `deploy/staging/miniapp-smoke.py`: скрипт визуализирует стенд, испытание
//! закрепляет контракт в CI.
//!
//! Каталог статики испытание собирает само (временный `index.html` +
//! `assets/app.js`): в CI джобы `test` и `web` разные, сборки фронтенда в
//! джобе испытаний нет. Зависеть от артефакта другой джобы нельзя — иначе
//! `GET /` отвечает 404 и контракт заголовков не проверяется.

use std::error::Error;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use clap::Parser as _;
use plannir::config::Config;
use plannir::state::AppState;
use sqlx::postgres::PgPoolOptions;
use tokio::net::TcpListener;

/// Заведомо недоступный Redis (loopback, порт 1) — state строится, но не соединяется.
const UNREACHABLE_REDIS: &str = "redis://127.0.0.1:1";
/// Строка PG, до которой соединение не устанавливается (`connect_lazy`).
const UNUSED_PG: &str = "postgres://unused:***@127.0.0.1:5432/unused";

/// Собрать временный каталог статики: минимальный `index.html` и один JS-ассет.
fn static_fixture() -> Result<PathBuf, Box<dyn Error>> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("plannir-static-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(dir.join("assets"))?;
    std::fs::write(
        dir.join("index.html"),
        "<!doctype html>\n<html><head><title>Планир</title></head><body>ok</body></html>\n",
    )?;
    std::fs::write(dir.join("assets/app.js"), "console.log('ok');\n")?;
    Ok(dir)
}

/// Конфигурация испытания: ленивый PG, недоступный Redis, свой каталог статики.
fn test_config(static_dir: &Path) -> Config {
    Config::parse_from([
        "plannir",
        "--database-url",
        UNUSED_PG,
        "--redis-url",
        UNREACHABLE_REDIS,
        "--static-dir",
        static_dir.to_str().expect("путь статики в UTF-8"),
    ])
}

async fn app() -> Result<(), Box<dyn Error>> {
    let static_dir = static_fixture()?;

    // Не нужен доступный пул: static-слой отвечает только на пути статики
    // и SPA-фолбэк, в него пул никогда не лезет.
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_lazy(UNUSED_PG)?;
    let redis = redis::Client::open(UNREACHABLE_REDIS)?;
    let app_state = AppState::new(test_config(&static_dir), pool, redis);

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
            && csp.contains("worker-src 'self'")
            && csp.contains("manifest-src 'self'")
            && csp.contains("frame-ancestors 'self'"),
        "CSP на `/` должен содержать default-src/script-src/worker-src/manifest-src/frame-ancestors, получил: {csp:?}"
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

    // Теперь `/assets/*`: единственный файл из собранного фикстурой каталога.
    let asset_resp = client
        .get(format!("http://{addr}/assets/app.js"))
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

    let _ = std::fs::remove_dir_all(&static_dir);
    Ok(())
}

#[tokio::test]
async fn static_responses_carry_csp_and_hygiene_headers() -> Result<(), Box<dyn Error>> {
    app().await
}
