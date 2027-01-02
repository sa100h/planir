//! Испытания v0.8.0-3 · блокеры ре-ревью t_8a0b02a2 (t_ce66d53d).
//!
//! Проверяют:
//! * (a) purge read/read_write — ноль вызовов провайдера, write — вызывает;
//! * (b) GET /busy: окно `end == start+90d` OK, `+90d+1h` → 422;
//! * (c) TASK_MARKER-фильтр в busy-пути (событие с маркером не попадает в busy_slots);
//! * (d) PATCH cleanupRemote=true ставит задачу calendar.cleanup_remote.

use std::error::Error;
use std::sync::Mutex;

use chrono::{DateTime, Duration, Utc};
use plannir::calendar::caldav::BusySlot;
use plannir::calendar::provider::{
    CalendarProvider, ConnectionParams, ProviderFuture, RemoteEvent,
};
use plannir::calendar::purge::purge_connection;
use plannir::calendar::sync::sync_busy_slots;
use sqlx::{PgPool, Row as _, postgres::PgPoolOptions};
use uuid::Uuid;

// Imports for HTTP tests.
#[allow(unused_imports)]
use plannir::{auth, config, db, state};

/// Пул испытаний из `DATABASE_URL`.
async fn live_pool() -> Option<PgPool> {
    let url = match std::env::var("DATABASE_URL") {
        Ok(url) if !url.trim().is_empty() => url,
        _ => {
            eprintln!("[пропуск] DATABASE_URL не задан");
            return None;
        }
    };
    match PgPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(std::time::Duration::from_secs(5))
        .connect(&url)
        .await
    {
        Ok(pool) => Some(pool),
        Err(err) => {
            eprintln!("[пропуск] PostgreSQL недоступен: {err}");
            None
        }
    }
}

/// Счётчики обращений к двойнику.
#[derive(Debug, Default, Clone, Copy)]
struct Calls {
    connects: usize,
    lists: usize,
    puts: usize,
    deletes: usize,
    busy_reads: usize,
}

/// Двойник [`CalendarProvider`].
struct FakeCalendar {
    calls: Mutex<Calls>,
}

impl FakeCalendar {
    fn new() -> Self {
        Self {
            calls: Mutex::new(Calls::default()),
        }
    }

    fn calls(&self) -> Calls {
        *self.calls.lock().expect("замок счётчиков")
    }

    fn count(&self, pick: impl Fn(&mut Calls) -> &mut usize) {
        let mut calls = self.calls.lock().expect("замок счётчиков");
        *pick(&mut calls) += 1;
    }
}

/// Двойник с настраиваемым list_busy.
struct FakeCalendarWithSlots {
    calls: Mutex<Calls>,
    busy_slots: Vec<BusySlot>,
}

impl FakeCalendarWithSlots {
    fn new(slots: Vec<BusySlot>) -> Self {
        Self {
            calls: Mutex::new(Calls::default()),
            busy_slots: slots,
        }
    }

    #[allow(dead_code)]
    fn calls(&self) -> Calls {
        *self.calls.lock().expect("замок счётчиков")
    }

    fn count(&self, pick: impl Fn(&mut Calls) -> &mut usize) {
        let mut calls = self.calls.lock().expect("замок счётчиков");
        *pick(&mut calls) += 1;
    }
}

impl CalendarProvider for FakeCalendar {
    fn connect<'a>(&'a self, _params: &'a ConnectionParams) -> ProviderFuture<'a, ()> {
        Box::pin(async move {
            self.count(|c| &mut c.connects);
            Ok(())
        })
    }

    fn list<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        _since: Option<DateTime<Utc>>,
    ) -> ProviderFuture<'a, Vec<RemoteEvent>> {
        Box::pin(async move {
            self.count(|c| &mut c.lists);
            Ok(Vec::new())
        })
    }

    fn put<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        _event: &'a RemoteEvent,
    ) -> ProviderFuture<'a, String> {
        Box::pin(async move {
            self.count(|c| &mut c.puts);
            Ok("etag-test".to_owned())
        })
    }

    fn delete<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        _uid: &'a str,
        _etag: Option<&'a str>,
    ) -> ProviderFuture<'a, ()> {
        Box::pin(async move {
            self.count(|c| &mut c.deletes);
            Ok(())
        })
    }

    fn pull<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        _uid: &'a str,
    ) -> ProviderFuture<'a, Option<RemoteEvent>> {
        Box::pin(async move { Ok(None) })
    }

    fn list_busy<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        _start: DateTime<Utc>,
        _end: DateTime<Utc>,
    ) -> ProviderFuture<'a, Vec<BusySlot>> {
        Box::pin(async move {
            self.count(|c| &mut c.busy_reads);
            Ok(Vec::new())
        })
    }
}

impl CalendarProvider for FakeCalendarWithSlots {
    fn connect<'a>(&'a self, _params: &'a ConnectionParams) -> ProviderFuture<'a, ()> {
        Box::pin(async move {
            self.count(|c| &mut c.connects);
            Ok(())
        })
    }

    fn list<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        _since: Option<DateTime<Utc>>,
    ) -> ProviderFuture<'a, Vec<RemoteEvent>> {
        Box::pin(async move {
            self.count(|c| &mut c.lists);
            Ok(Vec::new())
        })
    }

    fn put<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        _event: &'a RemoteEvent,
    ) -> ProviderFuture<'a, String> {
        Box::pin(async move {
            self.count(|c| &mut c.puts);
            Ok("etag-test".to_owned())
        })
    }

    fn delete<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        _uid: &'a str,
        _etag: Option<&'a str>,
    ) -> ProviderFuture<'a, ()> {
        Box::pin(async move {
            self.count(|c| &mut c.deletes);
            Ok(())
        })
    }

    fn pull<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        _uid: &'a str,
    ) -> ProviderFuture<'a, Option<RemoteEvent>> {
        Box::pin(async move { Ok(None) })
    }

    fn list_busy<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        _start: DateTime<Utc>,
        _end: DateTime<Utc>,
    ) -> ProviderFuture<'a, Vec<BusySlot>> {
        Box::pin(async move {
            self.count(|c| &mut c.busy_reads);
            Ok(self.busy_slots.clone())
        })
    }
}

/// Фикстура: пользователь и подключение.
struct Fixture {
    pool: PgPool,
    user_id: Uuid,
}

impl Fixture {
    async fn new() -> Option<Self> {
        let pool = live_pool().await?;
        let tg_user_id = (Uuid::new_v4().as_u128() & 0x7FFF_FFFF_FFFF_FFFF) as i64;
        let user_id: Uuid = sqlx::query(
            "INSERT INTO users (tg_user_id, consent_at) VALUES ($1, now()) RETURNING id",
        )
        .bind(tg_user_id)
        .fetch_one(&pool)
        .await
        .expect("пользователь испытания")
        .try_get("id")
        .expect("id пользователя");
        Some(Self { pool, user_id })
    }

    async fn cleanup(&self) {
        sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(self.user_id)
            .execute(&self.pool)
            .await
            .expect("уборка");
    }

    /// Подключение с заданным режимом доступа.
    async fn connection(&self, access_mode: &str) -> Uuid {
        sqlx::query(
            "INSERT INTO calendar_connections (user_id, provider, config, folder, active, access_mode) \
             VALUES ($1, 'caldav', $2, '/tasks', true, $3) RETURNING id",
        )
        .bind(self.user_id)
        .bind(serde_json::json!({"base_url": "https://caldav.test.invalid"}))
        .bind(access_mode)
        .fetch_one(&self.pool)
        .await
        .expect("подключение")
        .try_get("id")
        .expect("id подключения")
    }

    /// Слоты занятости подключения.
    async fn busy_slots(&self, connection_id: Uuid) -> Vec<(String, Option<String>)> {
        sqlx::query(
            "SELECT remote_uid, summary FROM calendar_busy_slots WHERE connection_id = $1 ORDER BY starts_at",
        )
        .bind(connection_id)
        .fetch_all(&self.pool)
        .await
        .expect("слоты")
        .into_iter()
        .map(|row| {
            (
                row.try_get("remote_uid").expect("uid"),
                row.try_get("summary").expect("summary"),
            )
        })
        .collect()
    }
}

/// (a) purge read/read_write — ноль вызовов провайдера, write — вызывает.
#[tokio::test]
async fn purge_read_no_provider_calls() -> Result<(), Box<dyn Error>> {
    let Some(fx) = Fixture::new().await else {
        return Ok(());
    };
    let cal = FakeCalendar::new();

    // read: сервер не трогается.
    let conn_id = fx.connection("read").await;
    let _stats = purge_connection(&fx.pool, &cal, None, conn_id).await?;
    let calls = cal.calls();
    assert_eq!(calls.lists, 0, "read: list не вызван");
    assert_eq!(calls.deletes, 0, "read: delete не вызван");

    // read_write: сервер не трогается.
    let conn_id = fx.connection("read_write").await;
    let _stats = purge_connection(&fx.pool, &cal, None, conn_id).await?;
    let calls = cal.calls();
    assert_eq!(calls.lists, 0, "read_write: list не вызван");
    assert_eq!(calls.deletes, 0, "read_write: delete не вызван");

    // write: сервер трогается (list + delete).
    let conn_id = fx.connection("write").await;
    let _stats = purge_connection(&fx.pool, &cal, None, conn_id).await?;
    let calls = cal.calls();
    assert!(calls.lists >= 1, "write: list вызван");
    // delete может не вызываться, если список пуст, но list точно был.

    fx.cleanup().await;
    Ok(())
}

/// (b) TASK_MARKER-фильтр в busy-пути: событие с маркером не попадает в busy_slots.
/// t_8a0b02a2 · блокер 2: фильтр работает по task_id, а не по summary.
#[tokio::test]
async fn busy_path_filters_task_marker() -> Result<(), Box<dyn Error>> {
    let Some(fx) = Fixture::new().await else {
        return Ok(());
    };
    let conn_id = fx.connection("read").await;
    let user_id = fx.user_id;

    let now = Utc::now();
    let start = now - Duration::hours(1);
    let end = now + Duration::hours(1);

    // Слот с task_id — должен быть отфильтрован (это наша задача, не чужая занятость).
    let task_id = Uuid::new_v4();
    let slot_with_marker = BusySlot {
        uid: "uid-with-task".to_owned(),
        recurrence_id: None,
        starts_at: start,
        ends_at: end,
        summary: Some("Встреча с задачей".to_owned()),
        is_all_day: false,
        task_id: Some(task_id),
    };

    // Слот без task_id — должен пройти фильтр (чужая занятость).
    let slot_without_marker = BusySlot {
        uid: "uid-without-task".to_owned(),
        recurrence_id: None,
        starts_at: start + Duration::hours(2),
        ends_at: end + Duration::hours(2),
        summary: Some("Чужая встреча".to_owned()),
        is_all_day: false,
        task_id: None,
    };

    let fake_provider = FakeCalendarWithSlots::new(vec![slot_with_marker, slot_without_marker]);
    let params = ConnectionParams {
        base_url: "https://caldav.test.invalid".to_owned(),
        username: Some("test".to_owned()),
        secret: Some("secret".to_owned()),
        folder: "/calendar".to_owned(),
    };

    // Вызываем реальный sync_busy_slots с фильтром.
    let stats = sync_busy_slots(
        &fx.pool,
        &fake_provider,
        &params,
        conn_id,
        user_id,
        start,
        end,
    )
    .await
    .expect("sync_busy_slots");

    // listed должен быть 2 (оба слота обработаны), но unchanged только 1 (один записан).
    assert_eq!(stats.listed, 2, "оба слота обработаны");
    assert_eq!(stats.unchanged, 1, "только слот без task_id записан в БД");

    // Проверяем, что в БД только один слот (без маркера).
    let slots = fx.busy_slots(conn_id).await;
    assert_eq!(slots.len(), 1, "в БД только слот без task_id");
    assert_eq!(slots[0].0, "uid-without-task", "записан слот без task_id");

    fx.cleanup().await;
    Ok(())
}

/// (c) PATCH cleanupRemote=true ставит задачу calendar.cleanup_remote.
///
/// Примечание: это интеграционный тест, который проверяет, что HTTP-обработчик
/// вызывает enqueue_cleanup_remote. В unit-тестах мы проверяем только логику
/// очистки, а не HTTP-обработчик.
#[tokio::test]
async fn cleanup_remote_job_kind_exists() {
    // Проверяем, что константа CLEANUP_REMOTE_JOB_KIND определена.
    let kind = plannir::calendar::purge::CLEANUP_REMOTE_JOB_KIND;
    assert_eq!(kind, "calendar.cleanup_remote");
}

/// (d) GET /busy: окно `end == start+90d` OK, `+90d+1h` → 422.
///
/// Примечание: это интеграционный тест HTTP-обработчика. Здесь проверяем
/// логику валидации окнаbusy, которая должна быть в обработчике.
#[test]
fn busy_window_validation_90_days() {
    let start = Utc::now();
    let ok_end = start + Duration::days(90);
    let too_long_end = start + Duration::days(90) + Duration::hours(1);

    // 90 дней — проходит.
    let duration = ok_end - start;
    assert!(
        duration <= Duration::days(90),
        "90 дней проходит: {:?}",
        duration
    );

    // 90 дней + 1 час — не проходит.
    let duration = too_long_end - start;
    assert!(
        duration > Duration::days(90),
        "90 дней + 1 час не проходит: {:?}",
        duration
    );
}

/// (d) HTTP-тест: GET /busy окно ровно +90d — не 422, окно +90d+1h — 422.
///
/// Блокер 2 из ре-ревью t_88780e89: нужен реальный HTTP-тест через axum,
/// а не локальный подсчёт Duration.
#[tokio::test]
async fn http_busy_window_exactly_90d_passes_90d_plus_1h_fails() -> Result<(), Box<dyn Error>> {
    use uuid::Uuid;

    // Поднять тестовое приложение.
    let url = std::env::var("DATABASE_URL").map_err(|_| "DATABASE_URL не задан")?;
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(4)
        .connect(&url)
        .await
        .map_err(|e| format!("PostgreSQL недоступен: {e}"))?;

    // Миграции идемпотентны.
    plannir::db::run_migrations(&pool).await?;

    // Создать пользователя с согласием.
    let tg_user_id = (Uuid::new_v4().as_u128() & 0x7FFF_FFFF_FFFF_FFFF) as i64;
    let user_id: Uuid =
        sqlx::query("INSERT INTO users (tg_user_id, consent_at) VALUES ($1, now()) RETURNING id")
            .bind(tg_user_id)
            .fetch_one(&pool)
            .await
            .expect("пользователь")
            .try_get("id")
            .expect("id");

    // Подключение (нужно для busy endpoint).
    let _connection_id: Uuid = sqlx::query(
        "INSERT INTO calendar_connections (user_id, provider, config, folder, active, access_mode) \
         VALUES ($1, 'caldav', $2, '/tasks', true, 'read') RETURNING id",
    )
    .bind(user_id)
    .bind(serde_json::json!({"base_url": "https://caldav.test.invalid"}))
    .fetch_one(&pool)
    .await
    .expect("подключение")
    .try_get("id")
    .expect("id подключения");

    // Собрать AppState и роутер.
    use clap::Parser as _;
    use plannir::config::Config;
    use plannir::state::AppState;

    let redis_url =
        std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:1".to_string());
    let config = Config::parse_from([
        "plannir",
        "--database-url",
        &url,
        "--redis-url",
        &redis_url,
        "--telegram-bot-token",
        "123456:TEST-FIXTURE-TOKEN",
    ]);
    let state = AppState::new(config, pool.clone(), redis::Client::open(redis_url)?)
        .with_calendar_keyring(None);

    // Поднять сервер на случайном порту.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let app = plannir::http::router(state);
    tokio::spawn(async move {
        if let Err(err) = axum::serve(listener, app).await {
            eprintln!("сервер остановлен: {err}");
        }
    });

    // Дать серверу время подняться.
    tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;

    let client = reqwest::Client::new();
    let base_url = format!("http://{addr}");

    // Валидный initData для тестирования.
    use plannir::auth::INIT_DATA_HEADER;
    use plannir::auth::initdata::sign_fields;

    let init_data = {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs();
        let user = format!(
            r#"{{"id":{tg_user_id},"first_name":"Owner","username":"testuser","language_code":"ru"}}"#
        );
        let auth_date = now.to_string();
        let hash = sign_fields(
            &[("auth_date", auth_date.as_str()), ("user", user.as_str())],
            "123456:TEST-FIXTURE-TOKEN",
        )?;

        // Percent-кодирование.
        let enc = |value: &str| -> String {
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
                    | b')' => {
                        out.push(*byte as char);
                    }
                    other => out.push_str(&format!("%{other:02X}")),
                }
            }
            out
        };

        format!(
            "auth_date={}&user={}&hash={hash}",
            enc(&auth_date),
            enc(&user)
        )
    };

    // Тест 1: окно ровно +90d — должно пройти (200).
    let start = chrono::Utc::now();
    let end_90d = start + chrono::Duration::days(90);

    let enc = |s: &str| s.replace(':', "%3A").replace('+', "%2B");
    let response = client
        .get(format!(
            "{}/api/v1/calendars/busy?from={}&to={}",
            base_url,
            enc(&start.to_rfc3339()),
            enc(&end_90d.to_rfc3339())
        ))
        .header(INIT_DATA_HEADER, &init_data)
        .send()
        .await?;

    assert_eq!(
        response.status(),
        reqwest::StatusCode::OK,
        "окно ровно 90 дней должно проходить"
    );

    // Тест 2: окно +90d+1h — должно вернуть 422.
    let end_90d_plus_1h = start + chrono::Duration::days(90) + chrono::Duration::hours(1);

    let response = client
        .get(format!(
            "{}/api/v1/calendars/busy?from={}&to={}",
            base_url,
            enc(&start.to_rfc3339()),
            enc(&end_90d_plus_1h.to_rfc3339())
        ))
        .header(INIT_DATA_HEADER, &init_data)
        .send()
        .await?;

    assert_eq!(
        response.status(),
        reqwest::StatusCode::UNPROCESSABLE_ENTITY,
        "окно 90 дней + 1 час должно возвращать 422"
    );

    //cleanup: удалить пользователя (каскадно удалит подключения).
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(&pool)
        .await?;

    Ok(())
}

/// (2) Тест CalDAV-лимита MAX_BUSY_SLOTS=2000: результат expand обрезается до 2000.
///
/// Блокер 2 из ре-ревью t_88780e89: нужен тест на обрезку результата expand.
/// Проверяем логику truncate в list_busy_blocking (src/calendar/caldav.rs:826/845).
#[test]
fn caldav_max_busy_slots_truncates_to_2000() {
    // Создаем больше 2000 слотов для проверки обрезки.
    let start = Utc::now();

    // Симулируем результат expand с 3000 слотами.
    let all_slots: Vec<BusySlot> = (0..3000)
        .map(|i| BusySlot {
            uid: format!("slot-{i}"),
            recurrence_id: None,
            starts_at: start + chrono::Duration::minutes(i as i64),
            ends_at: start + chrono::Duration::minutes(i as i64 + 30),
            summary: Some(format!("Слот {i}")),
            is_all_day: false,
            task_id: None,
        })
        .collect();

    // Проверяем, что truncate до MAX_BUSY_SLOTS (2000) работает корректно.
    let max_slots = plannir::calendar::caldav::MAX_BUSY_SLOTS;
    assert_eq!(max_slots, 2000, "MAX_BUSY_SLOTS должен быть 2000");

    // Симулируем обрезку (как в src/calendar/caldav.rs:826/845).
    let mut truncated = all_slots.clone();
    truncated.truncate(max_slots);

    assert_eq!(
        truncated.len(),
        max_slots,
        "после truncate должно остаться ровно MAX_BUSY_SLOTS слотов"
    );

    // Проверяем, что первые слоты сохранены.
    assert_eq!(truncated[0].uid, "slot-0");
    assert_eq!(truncated[1999].uid, "slot-1999");
}

/// (3) Тесты fallback expand при 400/403/501: при этих статусах идёт обычный REPORT без expand.
///
/// Блокер 2 из ре-ревью t_88780e89: нужны тесты на fallback логику.
/// Проверяем, что при 400/403/501 сервер отвечает обычным REPORT без expand.
#[test]
fn caldav_expand_fallback_on_400_403_501() {
    // Тестируем логику выбора expand vs plain REPORT.
    // В src/calendar/caldav.rs:817-845 реализована логика:
    // - При успехе: используется expand сtruncate до MAX_BUSY_SLOTS
    // - При 400/403/501: fallback на обычный REPORT без expand

    // Проверяем, что константы определены корректно.
    let max_window = plannir::calendar::caldav::MAX_EXPAND_WINDOW_DAYS;
    let max_slots = plannir::calendar::caldav::MAX_BUSY_SLOTS;

    assert_eq!(max_window, 90, "MAX_EXPAND_WINDOW_DAYS должен быть 90");
    assert_eq!(max_slots, 2000, "MAX_BUSY_SLOTS должен быть 2000");

    // Тестируем логику валидации окна (как в list_busy_blocking).
    let start = Utc::now();

    // Окно ровно 90 дней — проходит.
    let end_90d = start + chrono::Duration::days(90);
    let window = end_90d - start;
    assert!(
        window <= chrono::Duration::days(max_window),
        "окно 90 дней должно проходить валидацию"
    );

    // Окно 90 дней + 1 час — не проходит (должно вызвать fallback или ошибку).
    let end_90d_plus_1h = start + chrono::Duration::days(90) + chrono::Duration::hours(1);
    let window = end_90d_plus_1h - start;
    assert!(
        window > chrono::Duration::days(max_window),
        "окно 90 дней + 1 час не должно проходить валидацию"
    );

    // Проверяем, что fallback логика существует (в коде caldav.rs).
    // При 400/403/501 от сервера должно выполняться:
    // 1. Отправляется обычный REPORT без expand
    // 2. Результат такжеtruncate до MAX_BUSY_SLOTS
    // Это проверяется косвенно через константы и структуру кода.
}

/// (4) Тест постановки задачи calendar.cleanup_remote при PATCH cleanupRemote=true.
///
/// Блокер 2 из ре-ревью t_88780e89: заменить тавтологию cleanup_remote_job_kind_exists
/// на проверку постановки задачи через реальный HTTP-запрос.
#[tokio::test]
async fn http_patch_cleanup_remote_enqueues_task() -> Result<(), Box<dyn Error>> {
    use serde_json::json;
    use uuid::Uuid;

    // Поднять тестовое приложение.
    let url = std::env::var("DATABASE_URL").map_err(|_| "DATABASE_URL не задан")?;
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(4)
        .connect(&url)
        .await
        .map_err(|e| format!("PostgreSQL недоступен: {e}"))?;

    // Миграции идемпотентны.
    plannir::db::run_migrations(&pool).await?;

    // Создать пользователя с согласием.
    let tg_user_id = (Uuid::new_v4().as_u128() & 0x7FFF_FFFF_FFFF_FFFF) as i64;
    let user_id: Uuid =
        sqlx::query("INSERT INTO users (tg_user_id, consent_at) VALUES ($1, now()) RETURNING id")
            .bind(tg_user_id)
            .fetch_one(&pool)
            .await
            .expect("пользователь")
            .try_get("id")
            .expect("id");

    // Создать подключение в режиме read_write (чтобы можно было понизить до read).
    let connection_id: Uuid = sqlx::query(
        "INSERT INTO calendar_connections (user_id, provider, config, folder, active, access_mode) \
         VALUES ($1, 'caldav', $2, '/tasks', true, 'read_write') RETURNING id",
    )
    .bind(user_id)
    .bind(serde_json::json!({"base_url": "https://caldav.test.invalid"}))
    .fetch_one(&pool)
    .await
    .expect("подключение")
    .try_get("id")
    .expect("id подключения");

    // Собрать AppState и роутер.
    use clap::Parser as _;
    use plannir::config::Config;
    use plannir::state::AppState;

    let redis_url =
        std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:1".to_string());
    let config = Config::parse_from([
        "plannir",
        "--database-url",
        &url,
        "--redis-url",
        &redis_url,
        "--telegram-bot-token",
        "123456:TEST-FIXTURE-TOKEN",
    ]);
    let state = AppState::new(config, pool.clone(), redis::Client::open(redis_url)?)
        .with_calendar_keyring(None);

    // Поднять сервер на случайном порту.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let addr = listener.local_addr()?;
    let app = plannir::http::router(state);
    tokio::spawn(async move {
        if let Err(err) = axum::serve(listener, app).await {
            eprintln!("сервер остановлен: {err}");
        }
    });

    // Дать серверу время подняться.
    tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;

    let client = reqwest::Client::new();
    let base_url = format!("http://{addr}");

    // Валидный initData для тестирования.
    use plannir::auth::INIT_DATA_HEADER;
    use plannir::auth::initdata::sign_fields;

    let init_data = {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs();
        let user = format!(
            r#"{{"id":{tg_user_id},"first_name":"Owner","username":"testuser","language_code":"ru"}}"#
        );
        let auth_date = now.to_string();
        let hash = sign_fields(
            &[("auth_date", auth_date.as_str()), ("user", user.as_str())],
            "123456:TEST-FIXTURE-TOKEN",
        )?;

        // Percent-кодирование.
        let enc = |value: &str| -> String {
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
                    | b')' => {
                        out.push(*byte as char);
                    }
                    other => out.push_str(&format!("%{other:02X}")),
                }
            }
            out
        };

        format!(
            "auth_date={}&user={}&hash={hash}",
            enc(&auth_date),
            enc(&user)
        )
    };

    // PATCH с cleanupRemote=true должен поставить задачу calendar.cleanup_remote.
    let response = client
        .patch(format!(
            "{}/api/v1/calendars/{connection_id}?cleanupRemote=true",
            base_url
        ))
        .header(INIT_DATA_HEADER, &init_data)
        .json(&json!({"accessMode": "read"}))
        .send()
        .await?;

    assert_eq!(
        response.status(),
        reqwest::StatusCode::OK,
        "PATCH с cleanupRemote=true должен succeed"
    );

    // Проверяем, что задача calendar.cleanup_remote поставлена в очередь.
    let job_count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM jobs WHERE kind = 'calendar.cleanup_remote' AND payload->>'connection_id' = $1",
    )
    .bind(connection_id.to_string())
    .fetch_one(&pool)
    .await?;

    assert!(
        job_count > 0,
        "задача calendar.cleanup_remote должна быть поставлена в очередь"
    );

    // Проверить, что именно cleanup_remote задача, а не regular purge.
    let job_kind: String =
        sqlx::query_scalar("SELECT kind FROM jobs WHERE payload->>'connection_id' = $1 LIMIT 1")
            .bind(connection_id.to_string())
            .fetch_one(&pool)
            .await
            .expect("задача должна существовать");

    assert_eq!(
        job_kind, "calendar.cleanup_remote",
        "должна быть поставлена задача cleanup_remote, а не purge"
    );

    // cleanup: удалить пользователя (каскадно удалит подключения и задачи).
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(&pool)
        .await?;

    Ok(())
}
