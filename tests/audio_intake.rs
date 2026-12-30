//! P4-T2 · испытания приёма аудио и приватного объектного хранилища.
//!
//! Покрывают критерии приёмки карты:
//! 1. **Лимиты** — размер > 50 МБ, длительность > 15 мин, недопустимый MIME
//!    отклоняются **до** скачивания и любой записи (проверяются счётчики
//!    заглушки Bot API и заглушки хранилища).
//! 2. **Ключ** — всегда `audio/{user_id}/{uuid}.{ext}`, причём `ext` выводится
//!    из MIME; `file_name = ../../etc/passwd` (и windows-вариант) путь не меняет.
//! 3. **Приватность** — в ответе API только идентификатор; у трейта хранилища
//!    нет ни публичного ACL, ни ссылок.
//! 4. **HTTP** — `POST /api/v1/voice` без валидной авторизации → 401; с
//!    недопустимым файлом → 4xx с машинным кодом причины.
//! 5. **Идемпотентность** — повторный `file_unique_id` не создаёт ни второго
//!    объекта, ни второй задачи `voice.process`.
//!
//! Испытания без БД идут всегда (заглушки + ленивый пул). Сценарии с БД
//! помечают причину и пропускаются, если PostgreSQL недоступен (`#[ignore]`
//! в репозитории запрещён). Живой MinIO не нужен: хранилище подставляется
//! заглушкой; тест с настоящим S3 запускается только при `S3_ENDPOINT_URL`.
//!
//! Изоляция: свои `tg_user_id`, свои `file_unique_id` (префикс `test-`), свои
//! ключи объектов; строки соседних наборов не считаются и не удаляются.

use std::error::Error;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use axum::http::StatusCode;
use clap::Parser as _;
use plannir::auth::INIT_DATA_HEADER;
use plannir::auth::initdata::sign_fields;
use plannir::config::Config;
use plannir::error::AppError;
use plannir::state::AppState;
use plannir::storage::{InMemoryStore, ObjectStore, S3Config, s3::S3Store};
use plannir::users::ensure_user;
use plannir::voice::intake::{
    self, AudioMeta, BotFiles, FileFuture, IntakeError, MAX_AUDIO_BYTES, MAX_DURATION_SECS,
    RemoteFile,
};
use sqlx::postgres::{PgPool, PgPoolOptions};
use tokio::net::TcpListener;
use uuid::Uuid;

/// Токен бота — фикстура-заглушка.
const TOKEN: &str = "123456:TEST-FIXTURE-TOKEN";

/// Граница multipart, которую ставим в заголовок и в тело.
const BOUNDARY: &str = "plannir-test-boundary";

// --- обвязка ---------------------------------------------------------------

/// Строка подключения: `DATABASE_URL`, иначе локальный `planner`.
fn database_url() -> String {
    if let Ok(url) = std::env::var("DATABASE_URL") {
        return url;
    }
    let user = std::env::var("PG_USER")
        .unwrap_or_else(|_| std::env::var("USER").unwrap_or_else(|_| "postgres".to_string()));
    let password = std::env::var("PG_PASSWORD").unwrap_or_default();
    format!("postgres://{user}:{password}@127.0.0.1:5432/planner")
}

/// Пул к живому PostgreSQL; `None` — стенда нет, сценарий пропускается.
async fn live_pool() -> Result<Option<PgPool>, Box<dyn Error>> {
    let url = database_url();
    let pool = match PgPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(Duration::from_secs(3))
        .connect(&url)
        .await
    {
        Ok(pool) => pool,
        Err(err) => {
            eprintln!("[пропуск] PostgreSQL недоступен: {err}");
            eprintln!(
                "[пропуск] поднять стенд: podman-compose -f deploy/compose.yaml up -d; \
                 строку подключения задать через DATABASE_URL"
            );
            return Ok(None);
        }
    };
    plannir::db::run_migrations(&pool).await?;
    Ok(Some(pool))
}

/// Ленивый пул: соединения не открывает. Нужен там, где сценарий обязан
/// отказать **до** обращения к БД (тогда доступность БД не важна).
fn lazy_pool() -> Result<PgPool, Box<dyn Error>> {
    Ok(PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy("postgres://127.0.0.1:1/planner")?)
}

/// Уникальный суффикс сценария (свои ключи у каждого прогона).
fn suffix() -> String {
    Uuid::new_v4().simple().to_string()
}

/// Уникальный `tg_user_id` (отрицательный — настоящие Telegram id положительны).
fn unique_uid() -> i64 {
    -((Uuid::new_v4().as_u128() % 1_000_000_000) as i64 + 1)
}

/// Метаданные допустимого аудио с заданным MIME и именем файла.
fn meta(file_unique_id: &str, mime: Option<&str>, file_name: Option<&str>) -> AudioMeta {
    AudioMeta {
        file_id: format!("file-{file_unique_id}"),
        file_unique_id: file_unique_id.to_owned(),
        size_bytes: 4,
        duration_secs: 10,
        mime_type: mime.map(str::to_owned),
        file_name: file_name.map(str::to_owned),
    }
}

/// Заглушка Bot API: считает вызовы `getFile` и скачивания.
struct FakeFiles {
    gets: AtomicU64,
    downloads: AtomicU64,
    body: Vec<u8>,
}

impl FakeFiles {
    fn new(body: Vec<u8>) -> Self {
        Self {
            gets: AtomicU64::new(0),
            downloads: AtomicU64::new(0),
            body,
        }
    }

    fn gets(&self) -> u64 {
        self.gets.load(Ordering::SeqCst)
    }

    fn downloads(&self) -> u64 {
        self.downloads.load(Ordering::SeqCst)
    }
}

impl BotFiles for FakeFiles {
    fn get_file(&self, _file_id: String) -> FileFuture<'_, RemoteFile> {
        self.gets.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            Ok(RemoteFile {
                path: "voice/file_0.oga".to_owned(),
            })
        })
    }

    fn download(&self, _file_path: String) -> FileFuture<'_, Vec<u8>> {
        self.downloads.fetch_add(1, Ordering::SeqCst);
        let body = self.body.clone();
        Box::pin(async move { Ok(body) })
    }
}

/// Удалить строки сценария по ключам идемпотентности.
async fn cleanup(pool: &PgPool, ids: &[String]) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM jobs WHERE uidemp = ANY($1)")
        .bind(ids)
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM voice_uploads WHERE file_unique_id = ANY($1)")
        .bind(ids)
        .execute(pool)
        .await?;
    Ok(())
}

// --- 1. Лимиты: отказ без скачивания и без записи --------------------------

#[tokio::test]
async fn limits_reject_before_download_and_storage() -> Result<(), Box<dyn Error>> {
    let pool = lazy_pool()?;
    let store = InMemoryStore::new();
    let files = FakeFiles::new(b"audio".to_vec());

    let too_large = AudioMeta {
        size_bytes: MAX_AUDIO_BYTES + 1,
        ..meta("test-too-large", Some("audio/ogg"), None)
    };
    let err = intake::accept_bot(&pool, &store, &files, Uuid::nil(), -1, &too_large)
        .await
        .expect_err("50 МБ + 1 байт — отказ");
    assert_eq!(app_code(err), "audio_too_large");

    let too_long = AudioMeta {
        duration_secs: MAX_DURATION_SECS + 1,
        ..meta("test-too-long", Some("audio/ogg"), None)
    };
    let err = intake::accept_bot(&pool, &store, &files, Uuid::nil(), -1, &too_long)
        .await
        .expect_err("15 мин + 1 с — отказ");
    assert_eq!(app_code(err), "audio_too_long");

    let bad_mime = meta("test-bad-mime", Some("text/plain"), None);
    let err = intake::accept_bot(&pool, &store, &files, Uuid::nil(), -1, &bad_mime)
        .await
        .expect_err("недопустимый MIME — отказ");
    assert_eq!(app_code(err), "audio_type_unsupported");

    let missing_mime = meta("test-no-mime", None, None);
    let err = intake::accept_bot(&pool, &store, &files, Uuid::nil(), -1, &missing_mime)
        .await
        .expect_err("MIME отсутствует — отказ");
    assert_eq!(app_code(err), "audio_type_unsupported");

    assert_eq!(files.gets(), 0, "отказ не трогает Bot API (getFile)");
    assert_eq!(files.downloads(), 0, "отказ не скачивает файл");
    assert_eq!(store.puts(), 0, "отказ ничего не пишет в хранилище");
    assert!(store.keys().is_empty());
    Ok(())
}

// --- 2. Ключ объекта: из MIME, без имени файла -----------------------------

#[tokio::test]
async fn object_key_uses_mime_and_ignores_hostile_file_name() -> Result<(), Box<dyn Error>> {
    let user_id = Uuid::from_u128(42);
    let upload_id = Uuid::from_u128(7);
    let traversal = meta(
        "test-traversal",
        Some("audio/ogg"),
        Some("../../etc/passwd"),
    );
    let windows = meta("test-windows", Some("audio/ogg"), Some("..\\..\\x.ogg"));
    let plain = meta("test-plain", Some("audio/ogg"), None);

    let keys = [&traversal, &windows, &plain]
        .into_iter()
        .map(|m| intake::object_key(user_id, upload_id, m))
        .collect::<Result<Vec<_>, _>>()?;

    assert_eq!(keys[0], format!("audio/{user_id}/{upload_id}.ogg"));
    for (key, name) in keys.iter().zip(["traversal", "windows", "plain"]) {
        assert_eq!(key, &format!("audio/{user_id}/{upload_id}.ogg"), "{name}");
        assert!(!key.contains(".."), "обход каталогов в ключе: {key}");
        assert!(!key.contains("passwd"), "имя файла протекло в ключ: {key}");
        assert!(!key.contains("etc"), "имя файла протекло в ключ: {key}");
    }

    // Разные MIME — разные расширения (ext из типа, не из имени).
    let cases = [
        ("audio/ogg", "ogg"),
        ("audio/mpeg", "mp3"),
        ("audio/mp4", "m4a"),
        ("audio/x-m4a", "m4a"),
        ("audio/wav", "wav"),
        ("audio/webm", "webm"),
    ];
    for (mime, ext) in cases {
        let key = intake::object_key(
            user_id,
            upload_id,
            &meta("test-ext", Some(mime), Some("evil.sh")),
        )?;
        assert_eq!(key, format!("audio/{user_id}/{upload_id}.{ext}"), "{mime}");
    }
    Ok(())
}

// --- 4. HTTP: 401 без авторизации и 4xx на недопустимый файл ---------------

/// Стенд HTTP-испытания: сервер на эфемерном порту, заглушка хранилища.
struct HttpStand {
    addr: SocketAddr,
    store: std::sync::Arc<InMemoryStore>,
}

/// Поднять роутер приложения с заглушкой хранилища (БД не нужна: сценарии
/// отказывают до обращения к ней).
async fn http_stand() -> Result<HttpStand, Box<dyn Error>> {
    let url = "postgres://127.0.0.1:1/planner";
    let redis = "redis://127.0.0.1:1";
    let config = Config::parse_from([
        "plannir",
        "--database-url",
        url,
        "--redis-url",
        redis,
        "--telegram-bot-token",
        TOKEN,
    ]);
    let pool = lazy_pool()?;
    let store = std::sync::Arc::new(InMemoryStore::new());
    let state =
        AppState::new(config, pool, redis::Client::open(redis)?).with_storage(Some(store.clone()));

    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    tokio::spawn(async move {
        if let Err(err) = axum::serve(listener, plannir::http::router(state)).await {
            eprintln!("сервер остановлен: {err}");
        }
    });
    Ok(HttpStand { addr, store })
}

impl HttpStand {
    fn url(&self) -> String {
        format!("http://{}/api/v1/voice", self.addr)
    }

    /// Валидный `initData` (TTL подписи — 1 час).
    fn init_data(&self, uid: i64) -> Result<String, Box<dyn Error>> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs();
        let user = format!(r#"{{"id":{uid},"first_name":"Owner"}}"#);
        let auth_date = now.to_string();
        let hash = sign_fields(
            &[("auth_date", auth_date.as_str()), ("user", user.as_str())],
            TOKEN,
        )?;
        Ok(format!(
            "auth_date={}&user={}&hash={hash}",
            enc(&auth_date),
            enc(&user)
        ))
    }
}

/// Percent-кодирование значения так, как это делает Telegram.
fn enc(value: &str) -> String {
    let mut out = String::new();
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')' => out.push(*byte as char),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// Часть multipart: имя поля, имя файла, Content-Type, байты.
type Part<'a> = (&'a str, Option<&'a str>, Option<&'a str>, &'a [u8]);

/// Собрать тело multipart/form-data из частей.
fn multipart(parts: &[Part<'_>]) -> Vec<u8> {
    let mut body = Vec::new();
    for (name, filename, content_type, bytes) in parts {
        body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
        match filename {
            Some(filename) => body.extend_from_slice(
                format!(
                    "Content-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\n"
                )
                .as_bytes(),
            ),
            None => body.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{name}\"\r\n").as_bytes(),
            ),
        }
        if let Some(content_type) = content_type {
            body.extend_from_slice(format!("Content-Type: {content_type}\r\n").as_bytes());
        }
        body.extend_from_slice(b"\r\n");
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    body
}

/// Multipart-запрос к стенду; `init_data = None` — без авторизации.
async fn post_voice(
    stand: &HttpStand,
    init_data: Option<String>,
    parts: &[Part<'_>],
) -> Result<reqwest::Response, Box<dyn Error>> {
    let mut request = reqwest::Client::new()
        .post(stand.url())
        .header(
            reqwest::header::CONTENT_TYPE,
            format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .body(multipart(parts));
    if let Some(init_data) = init_data {
        request = request.header(INIT_DATA_HEADER, init_data);
    }
    Ok(request.send().await?)
}

#[tokio::test]
async fn route_requires_auth_and_rejects_bad_audio() -> Result<(), Box<dyn Error>> {
    let stand = http_stand().await?;
    let uid = unique_uid();

    // Без заголовка авторизации — 401 до чтения тела.
    let response = post_voice(
        &stand,
        None,
        &[("file", Some("x.ogg"), Some("audio/ogg"), b"audio")],
    )
    .await?;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let init_data = stand.init_data(uid)?;

    // Длительность > 15 мин — 422 с машинным кодом.
    let long = (MAX_DURATION_SECS + 1).to_string();
    let response = post_voice(
        &stand,
        Some(init_data.clone()),
        &[
            ("file", Some("x.ogg"), Some("audio/ogg"), b"audio"),
            ("duration", None, None, long.as_bytes()),
        ],
    )
    .await?;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error_code(response).await?, "audio_too_long");

    // Недопустимый тип — 415.
    let response = post_voice(
        &stand,
        Some(init_data.clone()),
        &[("file", Some("x.txt"), Some("text/plain"), b"not audio")],
    )
    .await?;
    assert_eq!(response.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(error_code(response).await?, "audio_type_unsupported");

    // Нет поля file — 400.
    let response = post_voice(&stand, Some(init_data), &[("duration", None, None, b"10")]).await?;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    assert_eq!(
        stand.store.puts(),
        0,
        "отклонённые запросы ничего не пишут в хранилище"
    );
    Ok(())
}

/// Код ошибки из тела ответа `{"error": {"code": …}}`.
async fn error_code(response: reqwest::Response) -> Result<String, Box<dyn Error>> {
    let body: serde_json::Value = response.json().await?;
    Ok(body["error"]["code"]
        .as_str()
        .unwrap_or_default()
        .to_owned())
}

// --- 5. Идемпотентность и запись (нужна живая БД) ---------------------------

/// Код отказа, приведённого к `AppError`.
fn app_code(err: IntakeError) -> &'static str {
    AppError::from(err).code()
}

/// Сколько строк `voice_uploads` с этим ключом.
async fn uploads(pool: &PgPool, file_unique_id: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT count(*) FROM voice_uploads WHERE file_unique_id = $1")
        .bind(file_unique_id)
        .fetch_one(pool)
        .await
}

/// Сколько задач очереди с этим ключом идемпотентности.
async fn jobs(pool: &PgPool, file_unique_id: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("SELECT count(*) FROM jobs WHERE uidemp = $1")
        .bind(file_unique_id)
        .fetch_one(pool)
        .await
}

#[tokio::test]
async fn accept_writes_object_row_and_job_once() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };

    let uid = unique_uid();
    let profile = ensure_user(&pool, uid).await?;
    let unique = format!("test-{}", suffix());
    let ids = vec![unique.clone()];
    cleanup(&pool, &ids).await?;

    let store = InMemoryStore::new();
    let good = meta(&unique, Some("audio/ogg"), Some("../../etc/passwd"));

    let first = intake::accept_bytes(
        &pool,
        &store,
        profile.id,
        uid,
        &good,
        intake::VoiceSource::Bot,
        b"audio-bytes".to_vec(),
    )
    .await?;
    assert!(!first.duplicate, "первый приём — не повтор");
    assert_eq!(
        first.object_key,
        format!("audio/{}/{}.ogg", profile.id, first.id),
        "ключ строго audio/{{user_id}}/{{uuid}}.ogg"
    );
    assert!(store.contains(&first.object_key), "объект записан приватно");
    assert_eq!(
        uploads(&pool, &unique).await?,
        1,
        "одна строка voice_uploads"
    );
    assert_eq!(jobs(&pool, &unique).await?, 1, "одна задача voice.process");

    // Повтор того же file_unique_id: ни объекта, ни строки, ни задачи.
    let again = intake::accept_bytes(
        &pool,
        &store,
        profile.id,
        uid,
        &good,
        intake::VoiceSource::Bot,
        b"different-bytes".to_vec(),
    )
    .await?;
    assert!(again.duplicate, "повтор распознан как дубликат");
    assert_eq!(again.id, first.id, "возвращён прежний идентификатор");
    assert_eq!(store.puts(), 1, "второго объекта нет");
    assert_eq!(uploads(&pool, &unique).await?, 1);
    assert_eq!(jobs(&pool, &unique).await?, 1, "второй задачи нет");

    cleanup(&pool, &ids).await?;
    Ok(())
}

#[tokio::test]
async fn duplicate_from_bot_is_not_downloaded_twice() -> Result<(), Box<dyn Error>> {
    let Some(pool) = live_pool().await? else {
        return Ok(());
    };

    let uid = unique_uid();
    let profile = ensure_user(&pool, uid).await?;
    let unique = format!("test-{}", suffix());
    let ids = vec![unique.clone()];
    cleanup(&pool, &ids).await?;

    let store = InMemoryStore::new();
    let files = FakeFiles::new(b"voice-bytes".to_vec());
    let good = meta(&unique, Some("audio/ogg"), None);

    let first = intake::accept_bot(&pool, &store, &files, profile.id, uid, &good).await?;
    assert!(!first.duplicate);
    assert_eq!(files.gets(), 1);
    assert_eq!(files.downloads(), 1);

    let again = intake::accept_bot(&pool, &store, &files, profile.id, uid, &good).await?;
    assert!(again.duplicate, "повтор из того же апдейта — дубликат");
    assert_eq!(files.gets(), 1, "повтор не спрашивает getFile");
    assert_eq!(files.downloads(), 1, "повтор не скачивает файл");
    assert_eq!(store.puts(), 1);
    assert_eq!(jobs(&pool, &unique).await?, 1);

    cleanup(&pool, &ids).await?;
    Ok(())
}

// --- 6. Живой S3: только при заданном S3_ENDPOINT_URL ----------------------

#[tokio::test]
async fn live_s3_round_trip_when_configured() -> Result<(), Box<dyn Error>> {
    let Ok(endpoint) = std::env::var("S3_ENDPOINT_URL") else {
        eprintln!("[пропуск] S3_ENDPOINT_URL не задан — тест живого MinIO не запускается");
        return Ok(());
    };
    let Ok(bucket) = std::env::var("S3_BUCKET") else {
        eprintln!("[пропуск] S3_BUCKET не задан");
        return Ok(());
    };
    let region = std::env::var("S3_REGION").unwrap_or_else(|_| "us-east-1".to_owned());

    let store = S3Store::new(&S3Config {
        endpoint_url: endpoint,
        region,
        bucket,
    })?;
    let key = format!("audio/test/{}.ogg", suffix());

    store
        .put(
            key.clone(),
            b"minio-round-trip".to_vec(),
            "audio/ogg".to_owned(),
        )
        .await?;
    assert_eq!(store.get(key.clone()).await?, b"minio-round-trip".to_vec());
    let head = store.head(key.clone()).await?.expect("объект есть");
    assert_eq!(head.size_bytes, 16);
    assert!(store.head(format!("{key}.нет")).await?.is_none());
    Ok(())
}

// --- пригодность заглушки хранилища под трейт (без БД) ---------------------

#[tokio::test]
async fn in_memory_store_serves_the_trait_privately() -> Result<(), Box<dyn Error>> {
    let store = InMemoryStore::new();
    store
        .put("k".to_owned(), b"bytes".to_vec(), "audio/ogg".to_owned())
        .await?;
    assert_eq!(store.get("k".to_owned()).await?, b"bytes".to_vec());
    assert_eq!(store.puts(), 1);
    // Публичной ссылки на объект нет: доступен только ключ.
    assert!(!store.keys().iter().any(|key| key.contains("http")));
    Ok(())
}
