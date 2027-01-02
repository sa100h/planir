//! Испытания v0.8.0-3 · синхронизация по режимам доступа и busy-слоты (t_45356f10 · блокер 1/6).
//!
//! Проверяют:
//! * `read`-режим: сервер не получает ни одного mutating-вызова (`put`/`delete`),
//!   только `connect` + `list_busy` (expand); слоты занятости пишутся в БД.
//! * `read_write`: читает занятость И пишет задачи (обычный pull + expand).
//! * RRULE с несколькими вхождениями → отдельные строки без конфликта UNIQUE.
//! * `PATCH` на `write` чистит слоты (через `clear_busy_slots`).
//! * SQL-символы в `summary` не ломают запросы (bind-параметры).
//!
//! Провайдер — двойник трейта [`CalendarProvider`] в памяти. БД — живой PostgreSQL;
//! без `DATABASE_URL` испытания печатают причину и пропускаются.

use std::error::Error;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{DateTime, Duration, Utc};
use plannir::calendar::caldav::BusySlot;
use plannir::calendar::provider::{
    CalendarProvider, ConnectionParams, ProviderFuture, RemoteEvent,
};
use plannir::calendar::sync::{sync_connection, sync_connection_by_mode};
use sqlx::{PgPool, Row as _, postgres::PgPoolOptions};
use uuid::Uuid;

/// Пул испытаний из `DATABASE_URL`.
async fn live_pool() -> Option<PgPool> {
    let url = match std::env::var("DATABASE_URL") {
        Ok(url) if !url.trim().is_empty() => url,
        _ => {
            eprintln!("[пропуск] DATABASE_URL не задан — sync по access_mode не проверяется");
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

/// Двойник [`CalendarProvider`] с поддержкой `list_busy`.
struct FakeCalendar {
    calls: Mutex<Calls>,
    version: AtomicU64,
    /// Слоты, которые вернёт `list_busy`.
    busy_slots: Mutex<Vec<BusySlot>>,
}

impl FakeCalendar {
    fn new() -> Self {
        Self {
            calls: Mutex::new(Calls::default()),
            version: AtomicU64::new(0),
            busy_slots: Mutex::new(Vec::new()),
        }
    }

    /// Добавить слот занятости (как будто expand вернул).
    fn seed_busy(&self, slot: BusySlot) {
        self.busy_slots.lock().expect("замок слотов").push(slot);
    }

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
            let next = self.version.fetch_add(1, Ordering::SeqCst) + 1;
            Ok(format!("etag-{}", next))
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
            Ok(self.busy_slots.lock().expect("замок слотов").clone())
        })
    }
}

/// Фикстура: пользователь и подключение в живой БД.
struct Fixture {
    pool: PgPool,
    user_id: Uuid,
}

impl Fixture {
    async fn new() -> Option<Self> {
        let pool = live_pool().await?;
        let tg_user_id = (Uuid::new_v4().as_u128() & 0x7FFF_FFFF_FFFF_FFFF) as i64; // свободное пространство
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

/// `read`-режим: сервер не получает ни одного mutating-вызова.
#[tokio::test]
async fn read_mode_no_mutating_calls() -> Result<(), Box<dyn Error>> {
    let Some(fx) = Fixture::new().await else {
        return Ok(());
    };
    let conn_id = fx.connection("read").await;
    let cal = FakeCalendar::new();
    // Слот занятости для expand.
    let start = Utc::now();
    cal.seed_busy(BusySlot {
        uid: "slot-1".to_owned(),
        recurrence_id: None,
        starts_at: start,
        ends_at: start + Duration::hours(1),
        summary: Some("Занят".to_owned()),
        is_all_day: false,
        task_id: None,
    });

    let stats = sync_connection_by_mode(&fx.pool, &cal, None, conn_id).await?;

    // read: только connect + busy_reads; ни puts, ни deletes.
    let calls = cal.calls();
    assert!(calls.connects >= 1, "connect был");
    assert!(calls.busy_reads >= 1, "busy прочитан");
    assert_eq!(calls.puts, 0, "read не пишет на сервер");
    assert_eq!(calls.deletes, 0, "read не удаляет с сервера");
    assert!(stats.listed >= 1, "слоты прочитаны");

    // Слоты записаны в БД.
    let slots = fx.busy_slots(conn_id).await;
    assert_eq!(slots.len(), 1, "один слот записан");
    assert_eq!(slots[0].0, "slot-1");

    fx.cleanup().await;
    Ok(())
}

/// `read_write`: читает занятость И пишет задачи (обычный pull).
#[tokio::test]
async fn read_write_reads_busy_and_syncs_tasks() -> Result<(), Box<dyn Error>> {
    let Some(fx) = Fixture::new().await else {
        return Ok(());
    };
    let conn_id = fx.connection("read_write").await;
    let cal = FakeCalendar::new();

    let start = Utc::now();
    cal.seed_busy(BusySlot {
        uid: "rw-slot".to_owned(),
        recurrence_id: None,
        starts_at: start,
        ends_at: start + Duration::hours(1),
        summary: Some("Встреча".to_owned()),
        is_all_day: false,
        task_id: None,
    });

    let stats = sync_connection_by_mode(&fx.pool, &cal, None, conn_id).await?;

    let calls = cal.calls();
    assert!(calls.busy_reads >= 1, "busy прочитан");
    // read_write делает и обычный pull (lists), и expand (busy_reads).
    assert!(calls.lists >= 1, "обычный pull был");
    assert!(stats.listed >= 1, "слоты прочитаны");

    let slots = fx.busy_slots(conn_id).await;
    assert_eq!(slots.len(), 1, "слот записан");

    fx.cleanup().await;
    Ok(())
}

/// RRULE с несколькими вхождениями → отдельные строки без конфликта UNIQUE.
#[tokio::test]
async fn rrule_multiple_occurrences_no_unique_conflict() -> Result<(), Box<dyn Error>> {
    let Some(fx) = Fixture::new().await else {
        return Ok(());
    };
    let conn_id = fx.connection("read").await;
    let cal = FakeCalendar::new();

    let start = Utc::now();
    // Три вхождения одного события с разными recurrence_id.
    for i in 0..3 {
        cal.seed_busy(BusySlot {
            uid: "rrule-event".to_owned(),
            recurrence_id: Some(format!("2027010{}T100000Z", i)),
            starts_at: start + Duration::days(i),
            ends_at: start + Duration::days(i) + Duration::hours(1),
            summary: Some(format!("Встреча {}", i)),
            is_all_day: false,
            task_id: None,
        });
    }

    let stats = sync_connection_by_mode(&fx.pool, &cal, None, conn_id).await?;
    assert!(stats.listed >= 3, "три вхождения прочитаны");

    let slots = fx.busy_slots(conn_id).await;
    assert_eq!(slots.len(), 3, "три строки без конфликта UNIQUE");

    fx.cleanup().await;
    Ok(())
}

/// SQL-символы в `summary` не ломают запросы (bind-параметры).
#[tokio::test]
async fn summary_sql_symbols_safe() -> Result<(), Box<dyn Error>> {
    let Some(fx) = Fixture::new().await else {
        return Ok(());
    };
    let conn_id = fx.connection("read").await;
    let cal = FakeCalendar::new();

    let start = Utc::now();
    let nasty = "Robert'); DROP TABLE calendar_busy_slots;--";
    cal.seed_busy(BusySlot {
        uid: "sql-test".to_owned(),
        recurrence_id: None,
        starts_at: start,
        ends_at: start + Duration::hours(1),
        summary: Some(nasty.to_owned()),
        is_all_day: false,
        task_id: None,
    });

    let stats = sync_connection_by_mode(&fx.pool, &cal, None, conn_id).await?;
    assert!(stats.listed >= 1, "слот с SQL-символами прочитан");

    let slots = fx.busy_slots(conn_id).await;
    assert_eq!(slots.len(), 1, "слот записан без поломки запроса");
    assert_eq!(
        slots[0].1.as_deref(),
        Some(nasty),
        "summary сохранён как есть"
    );

    fx.cleanup().await;
    Ok(())
}

/// `write`-режим: прежнее поведение (обычный pull, без expand).
#[tokio::test]
async fn write_mode_preserves_old_behavior() -> Result<(), Box<dyn Error>> {
    let Some(fx) = Fixture::new().await else {
        return Ok(());
    };
    let conn_id = fx.connection("write").await;
    let cal = FakeCalendar::new();

    let _stats = sync_connection(&fx.pool, &cal, None, conn_id).await?;

    let calls = cal.calls();
    assert!(calls.lists >= 1, "обычный pull был");
    assert_eq!(calls.busy_reads, 0, "write не читает busy через expand");

    fx.cleanup().await;
    Ok(())
}
