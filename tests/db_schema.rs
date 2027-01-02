//! P0-T3 · интеграционный тест схемы БД.
//!
//! Источник требований: docs/telegram-planner-tz.md §5 (модель данных).
//! Миграции: migrations/*.sql (накатываются compile-time макросом `sqlx::migrate!`).
//!
//! Тест строится на runtime-вызовах sqlx (`query`/`query_scalar`), а не на
//! `query!`, поэтому сборка `cargo test` не требует `DATABASE_URL` в момент
//! компиляции — строка подключения читается из среды на этапе выполнения.
//!
//! Поток: идепотентный сброс объектов схемы → накаты миграции → проверки.
//!
//! Все испытания последовательно прогоняются через общий `Mutex`, потому что
//! схема БД одна — одна таблица на пользователя. Без сериализации тесты в
//! `tokio::test` стартуют параллельно и «бьют» друг у друга только что накатанную
//! схему.

use std::sync::OnceLock;

use sqlx::postgres::PgPool;
use tokio::sync::Mutex;

/// Строка подключения из `DATABASE_URL`, с фоллбеком на локальный `planner`.
///
/// Секрет (пароль) читается из переменной окружения на машине исполнителя,
/// никогда не захардкожен (см. §12 ТЗ).
fn database_url() -> String {
    if let Ok(url) = std::env::var("DATABASE_URL") {
        return url;
    }
    let user = std::env::var("PG_USER")
        .unwrap_or_else(|_| std::env::var("USER").unwrap_or_else(|_| "postgres".to_string()));
    let password = std::env::var("PG_PASSWORD").unwrap_or_default();
    format!("postgres://{user}:{password}@127.0.0.1:5432/planner")
}

/// Сериализует сброс схемы и проверки: схема БД одна, поэтому «сброс + накат +
/// утверждения» должны быть ОДНОЙ критической секцией.
///
/// Лок берёт само испытание и держит guard до конца тела: если брать лок внутри
/// `fresh_pool`, guard отпускается на выходе из функции, и тогда утверждения
/// одного испытания идут параллельно со сбросом схемы в другом — так и ловится
/// `индекс public.audit_log_pkey отсутствует` (таблица уже пересоздана, индексы ещё нет).
fn schema_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

/// Идепотентный сброс: удаляет объекты схемы и таблицы миграций sqlx, затем
/// накатывает миграции заново. Повторный прогон теста не падает.
///
/// Вызывающий ОБЯЗАН держать `schema_lock()` на всё время работы со схемой.
async fn fresh_pool() -> PgPool {
    let url = database_url();
    let pool = PgPool::connect(&url)
        .await
        .expect("не удалось подключиться к БД (проверьте DATABASE_URL/PG_*).");

    // Сброс трекинга sqlx и объектов схемы (имена — статические literal,
    // динамической сборки SQL нет). Удаление таблиц миграций sqlx (`_sqlx_migrations`,
    // одиночный нижний подчёркивает) заставляет `sqlx::migrate!` перезапустить
    // применение закоммиченных миграций, даже если ранее они уже были пометены
    // как применённые (см. §2 данного файла).
    sqlx::query("DROP TABLE IF EXISTS _sqlx_migrations CASCADE")
        .execute(&pool)
        .await
        .expect("drop _sqlx_migrations");
    sqlx::query("DROP TABLE IF EXISTS audit_log CASCADE")
        .execute(&pool)
        .await
        .expect("drop audit_log");
    sqlx::query("DROP TABLE IF EXISTS calendar_connections CASCADE")
        .execute(&pool)
        .await
        .expect("drop calendar_connections");
    sqlx::query("DROP TABLE IF EXISTS calendar_events CASCADE")
        .execute(&pool)
        .await
        .expect("drop calendar_events");
    sqlx::query("DROP TABLE IF EXISTS jobs CASCADE")
        .execute(&pool)
        .await
        .expect("drop jobs");
    sqlx::query("DROP TABLE IF EXISTS pending_confirms CASCADE")
        .execute(&pool)
        .await
        .expect("drop pending_confirms");
    sqlx::query("DROP TABLE IF EXISTS voice_uploads CASCADE")
        .execute(&pool)
        .await
        .expect("drop voice_uploads");
    sqlx::query("DROP TABLE IF EXISTS task_subtasks CASCADE")
        .execute(&pool)
        .await
        .expect("drop task_subtasks");
    sqlx::query("DROP TABLE IF EXISTS tasks CASCADE")
        .execute(&pool)
        .await
        .expect("drop tasks");
    sqlx::query("DROP TABLE IF EXISTS users CASCADE")
        .execute(&pool)
        .await
        .expect("drop users");
    sqlx::query("DROP TABLE IF EXISTS categories CASCADE")
        .execute(&pool)
        .await
        .expect("drop categories");

    // Накат всех миграций из migrations/ относительно CARGO_MANIFEST_DIR.
    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .expect("миграции не накаты");

    pool
}

/// Существует ли объект (таблица/индекс) в БД по полностью qualified имени.
async fn object_exists(pool: &PgPool, qualified_name: &str) -> bool {
    let exists: Option<bool> =
        sqlx::query_scalar("SELECT to_regclass($1::text) IS NOT NULL AS exists")
            .bind(qualified_name)
            .fetch_optional(pool)
            .await
            .expect("object_exists query");
    exists.unwrap_or(false)
}

#[tokio::test]
async fn all_tables_and_indexes_exist() {
    let _guard = schema_lock().lock().await;
    let pool = fresh_pool().await;

    let tables = [
        "public.users",
        "public.tasks",
        "public.calendar_connections",
        "public.calendar_events",
        "public.jobs",
        "public.pending_confirms",
        "public.voice_uploads",
        "public.audit_log",
        "public.categories",
    ];
    for t in tables {
        assert!(object_exists(&pool, t).await, "таблица {t} отсутствует");
    }

    let indexes = [
        // UUID PKs для UUID-таблиц.
        "public.users_pkey",
        "public.tasks_pkey",
        "public.calendar_connections_pkey",
        "public.calendar_events_pkey",
        "public.pending_confirms_pkey",
        "public.audit_log_pkey",
        // уникальные/внешние ключи
        "public.users_tg_user_id_key",
        "public.calendar_events_connection_id_remote_uid_key",
        "public.jobs_unique_uid",
        // индексы под паттерны запросов
        "public.tasks_user_status_due",
        "public.tasks_user_status_prior",
        "public.ce_task",
        "public.jobs_poll",
        // P4-T2: идемпотентность приёма аудио + выборка по пользователю.
        "public.voice_uploads_unique_file",
        "public.voice_uploads_user",
        "public.categories_user",
    ];
    for idx in indexes {
        assert!(object_exists(&pool, idx).await, "индекс {idx} отсутствует");
    }
}

#[tokio::test]
async fn check_constraints_reject_bad_data() {
    let _guard = schema_lock().lock().await;
    let pool = fresh_pool().await;

    // bad status outside the enumerated domain.
    let r = sqlx::query("INSERT INTO tasks (user_id, title, status) VALUES ($1, $2, $3)")
        .bind(uuid_v4())
        .bind("хорошая задача")
        .bind("banana")
        .execute(&pool)
        .await;
    assert!(r.is_err(), "CHECK(status) должен отклонять 'banana'");

    // priority outside 0..3.
    let r = sqlx::query("INSERT INTO tasks (user_id, title, priority) VALUES ($1, $2, $3)")
        .bind(uuid_v4())
        .bind("хорошая задача")
        .bind(9i64)
        .execute(&pool)
        .await;
    assert!(r.is_err(), "CHECK(priority) должен отклонять 9");

    // title too short (< 3 chars).
    let r = sqlx::query("INSERT INTO tasks (user_id, title) VALUES ($1, $2)")
        .bind(uuid_v4())
        .bind("а")
        .execute(&pool)
        .await;
    assert!(
        r.is_err(),
        "CHECK(char_length) должен отклонять короткие названия"
    );

    // confirm row must NOT be null (enforced domain CHECK).
    let r = sqlx::query(
        "INSERT INTO pending_confirms (user_id, tg_user_id, chat_type, payload, expires_at) VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(uuid_v4())
    .bind(123i64)
    .bind("sibbling")
    .bind(serde_json::json!({}))
    .bind(chrono::Utc::now().timestamp_millis())
    .execute(&pool)
    .await;
    assert!(r.is_err(), "CHECK(chat_type) должен отклонять 'sibbling'");
}

/// Две задачи с разными `job_id` → разные `uidemp`; одинаковый → конфликт
/// уникальности (idempotency key).
#[tokio::test]
async fn uidemp_generator_is_unique() {
    let _guard = schema_lock().lock().await;
    let pool = fresh_pool().await;

    let now = chrono::Utc::now();
    let payload_a = serde_json::json!({"job_id": "a-1"});
    let payload_b = serde_json::json!({"job_id": "b-2"});

    let id_a: i64 = sqlx::query_scalar(
        "INSERT INTO jobs (kind, payload, scheduled_at) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind("voice.process")
    .bind(payload_a)
    .bind(now)
    .fetch_one(&pool)
    .await
    .expect("insert job a");

    let id_b: i64 = sqlx::query_scalar(
        "INSERT INTO jobs (kind, payload, scheduled_at) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind("voice.process")
    .bind(payload_b)
    .bind(now)
    .fetch_one(&pool)
    .await
    .expect("insert job b");

    let uidemp_a: String = sqlx::query_scalar("SELECT uidemp FROM jobs WHERE id = $1")
        .bind(id_a)
        .fetch_one(&pool)
        .await
        .expect("read uidemp a");
    let uidemp_b: String = sqlx::query_scalar("SELECT uidemp FROM jobs WHERE id = $1")
        .bind(id_b)
        .fetch_one(&pool)
        .await
        .expect("read uidemp b");

    assert_eq!(uidemp_a, "a-1", "uidemp должен отражать payload->>'job_id'");
    assert_eq!(uidemp_b, "b-2");
    assert_ne!(uidemp_a, uidemp_b, "разные job_id → разные uidemp");

    // Повтор вставки того же job_id → нарушение UNIQUE(kind, uidemp).
    let dup = sqlx::query("INSERT INTO jobs (kind, payload, scheduled_at) VALUES ($1, $2, $3)")
        .bind("voice.process")
        .bind(serde_json::json!({"job_id": "a-1"}))
        .bind(now)
        .execute(&pool)
        .await;
    assert!(dup.is_err(), "двойной uidemp должен нарушать уникальность");
}

/// P4-T4b: `users.tz_offset_minutes` появляется на чистой БД с дефолтом +180
/// (MSK), `NOT NULL` и CHECK в −1080..=1080 минут.
#[tokio::test]
async fn users_tz_offset_column_defaults_and_check() {
    let _guard = schema_lock().lock().await;
    let pool = fresh_pool().await;

    // Колонка объявлена NOT NULL с дефолтом 180 (миграция накатана на чистой БД).
    let (is_nullable, column_default): (String, Option<String>) = sqlx::query_as(
        "SELECT is_nullable, column_default FROM information_schema.columns \
         WHERE table_name = 'users' AND column_name = 'tz_offset_minutes'",
    )
    .fetch_one(&pool)
    .await
    .expect("колонка tz_offset_minutes существует");
    assert_eq!(is_nullable, "NO", "колонка обязана быть NOT NULL");
    let default = column_default.unwrap_or_default();
    assert!(default.contains("180"), "дефолт колонки — 180: {default}");

    // Строка без явной настройки получает дефолт.
    let tz: i32 = sqlx::query_scalar(
        "INSERT INTO users (tg_user_id) VALUES ($1) RETURNING tz_offset_minutes",
    )
    .bind(-9_000_000_001_i64)
    .fetch_one(&pool)
    .await
    .expect("пользователь без настроек получает дефолт");
    assert_eq!(tz, 180, "дефолт из схемы — +180 (MSK)");

    // CHECK: значения вне −1080..=1080 отклоняет БД.
    for bad in [1_081_i64, -1_081, 100_000, -100_000] {
        let r = sqlx::query("UPDATE users SET tz_offset_minutes = $1 WHERE tg_user_id = $2")
            .bind(bad)
            .bind(-9_000_000_001_i64)
            .execute(&pool)
            .await;
        assert!(
            r.is_err(),
            "CHECK(tz_offset_minutes) должен отклонять {bad}"
        );
    }
}

/// P4-T4b: миграция накатывается и на БД, где уже есть пользователи — их строки
/// получают дефолт `+180`, ограничение снова на месте.
///
/// Схема уже мигрирована (`fresh_pool`); колонку снимаем и накатываем ровно файл
/// миграции карты заново — это и есть «накат на БД с существующими строками».
#[tokio::test]
async fn users_tz_offset_migration_backfills_existing_rows() {
    let _guard = schema_lock().lock().await;
    let pool = fresh_pool().await;

    // Пользователь, живущий до повторного наката миграции.
    sqlx::query("INSERT INTO users (tg_user_id, consent_at) VALUES ($1, now())")
        .bind(-9_000_000_002_i64)
        .execute(&pool)
        .await
        .expect("существующий пользователь");

    // Возвращаем схему к состоянию «до P4-T4b»: колонки ещё нет.
    sqlx::query("ALTER TABLE users DROP COLUMN tz_offset_minutes")
        .execute(&pool)
        .await
        .expect("колонка снята");

    // Накатываем файл миграции карты на непустую таблицу.
    sqlx::raw_sql(include_str!(
        "../migrations/20261014000000_users_time_zone.sql"
    ))
    .execute(&pool)
    .await
    .expect("миграция накатывается на БД с пользователями");

    // Существующая строка получила дефолт.
    let tz: i32 = sqlx::query_scalar("SELECT tz_offset_minutes FROM users WHERE tg_user_id = $1")
        .bind(-9_000_000_002_i64)
        .fetch_one(&pool)
        .await
        .expect("значение читается");
    assert_eq!(tz, 180, "существующая строка получила дефолт +180");

    // Ограничение восстановлено вместе с колонкой.
    let r = sqlx::query("UPDATE users SET tz_offset_minutes = 2000 WHERE tg_user_id = $1")
        .bind(-9_000_000_002_i64)
        .execute(&pool)
        .await;
    assert!(r.is_err(), "CHECK восстановлен вместе с колонкой");
}

/// Генератор UUID v4 (для foreign keys); для FOREIGN KEY несущественен.
fn uuid_v4() -> uuid::Uuid {
    uuid::Uuid::new_v4()
}
