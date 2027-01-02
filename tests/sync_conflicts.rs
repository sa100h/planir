//! P5-T5 · синхронизация календаря (job `calendar.sync`): фаза pull.
//!
//! Проверяется поведение, а не «вызвался ли обработчик»:
//! 1. **чужое событие** (нет маркера) не попадает ни в `calendar_events`, ни в
//!    календарь — его не перезаписывают и не удаляют;
//! 2. **своё событие** принимается: строка `calendar_events` появляется вместе
//!    с `ETag` версии, которую вернул провайдер;
//! 3. **повторный прогон** на неизменённых данных не пишет ничего: ни `put`, ни
//!    `delete`, ни изменений задач (идемпотентность);
//! 4. **изменение в календаре** события с маркером перезаписывается из задачи
//!    (**task-wins**), сама задача не меняется;
//! 5. **событие-сирота** (задачи больше нет) удаляется из календаря вместе со
//!    строкой привязки;
//! 6. **у задачи сняли срок** (`PUT {"dueAt": null}` — задача без срока живёт в
//!    бэклоге без события): наше событие удаляется из календаря и привязка
//!    убирается, даже если само событие не менялось; чужое событие не трогается;
//! 7. отказы: выключенное подключение, чужой провайдер, `config` без секретов;
//! 8. обработчик очереди: `payload` с `user_id` синхронизирует активное
//!    подключение, `payload` без `user_id` — постоянный отказ.
//!
//! Провайдер — свой двойник трейта [`CalendarProvider`] в памяти: проверяются
//! решения синхронизации (что писать и что не писать), а не транспорт — его
//! закрывает `caldav_integration.rs` на живом Radicale. БД — живой PostgreSQL.
//! Без `DATABASE_URL` испытания печатают причину и пропускаются (`#[ignore]` в
//! репозитории запрещён).

use std::error::Error;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{DateTime, Duration, Utc};
use plannir::calendar::ics::{TASK_MARKER, event_from_task, uid_for_task};
use plannir::calendar::provider::{
    CalendarProvider, ConnectionParams, ProviderError, ProviderFuture, RemoteEvent,
};
use plannir::calendar::sync::{
    AlertFuture, CalendarSyncHandler, NotifyAlert, SYNC_DEBOUNCE_WINDOW_SECS, SYNC_JOB_KIND,
    SyncEnqueue, SyncError, enqueue_sync, realign_connections, sync_connection,
};
use plannir::crypto::envelope::{EnvelopeKey, Keyring};
use plannir::jobs::worker::{JobError, JobHandler};
use plannir::tasks::domain::{NewTask, TaskPatch};
use plannir::tasks::repo as tasks_repo;
use serde_json::{Value, json};
use sqlx::{PgPool, Row as _, postgres::PgPoolOptions};
use uuid::Uuid;

/// Ключ конверта для испытаний (32 байта; секретов в репозитории нет).
const TEST_KEY: [u8; 32] = [9u8; 32];

/// Пул испытаний из `DATABASE_URL`.
///
/// `None` — переменной нет: испытание печатает причину и пропускается.
async fn live_pool() -> Option<PgPool> {
    let url = match std::env::var("DATABASE_URL") {
        Ok(url) if !url.trim().is_empty() => url,
        _ => {
            eprintln!("[пропуск] DATABASE_URL не задан — синхронизация календаря не проверяется");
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

/// Одно событие в двойнике календаря.
#[derive(Debug, Clone)]
struct StoredEvent {
    /// `UID` события.
    uid: String,
    /// Версия (`ETag`), как её отдал бы сервер.
    etag: String,
    /// iCalendar-текст.
    ics: String,
}

/// Счётчики обращений к двойнику: ими меряется «писал ли прогон что-нибудь».
#[derive(Debug, Default, Clone, Copy)]
struct Calls {
    /// `connect` — discovery/авторизация.
    connects: usize,
    /// `list` — листинг.
    lists: usize,
    /// `put` — создание/обновление события.
    puts: usize,
    /// `delete` — удаление события.
    deletes: usize,
}

/// Двойник [`CalendarProvider`] в памяти.
///
/// `put` ведёт себя как CalDAV: обновление без совпадающего `ETag` → `Conflict`,
/// создание поверх существующего `UID` → `Conflict`, а `delete` несуществующего
/// события → `NotFound`. Без этой строгости «идемпотентность» проверялась бы на
/// провайдере, который всё принимает.
struct FakeCalendar {
    /// Содержимое «календаря».
    events: Mutex<Vec<StoredEvent>>,
    /// Счётчики обращений.
    calls: Mutex<Calls>,
    /// Генератор версий.
    version: AtomicU64,
}

impl FakeCalendar {
    /// Пустой календарь.
    fn new() -> Self {
        Self {
            events: Mutex::new(Vec::new()),
            calls: Mutex::new(Calls::default()),
            version: AtomicU64::new(0),
        }
    }

    /// Положить событие в календарь (как будто оно пришло извне).
    fn seed(&self, uid: &str, ics: &str) -> String {
        let etag = self.bump();
        let mut events = self.events.lock().expect("замок календаря");
        events.push(StoredEvent {
            uid: uid.to_owned(),
            etag: etag.clone(),
            ics: ics.to_owned(),
        });
        etag
    }

    /// Изменить событие извне (другая сторона): новый текст и новая версия.
    fn edit_outside(&self, uid: &str, ics: &str) -> String {
        let etag = self.bump();
        let mut events = self.events.lock().expect("замок календаря");
        let Some(event) = events.iter_mut().find(|item| item.uid == uid) else {
            panic!("событие {uid} не найдено для внешней правки");
        };
        event.ics = ics.to_owned();
        event.etag = etag.clone();
        etag
    }

    /// Убрать событие из календаря — как будто его удалили с другой стороны.
    fn remove(&self, uid: &str) -> bool {
        let mut events = self.events.lock().expect("замок календаря");
        let before = events.len();
        events.retain(|item| item.uid != uid);
        events.len() != before
    }

    /// Текст события в календаре (`None` — события нет).
    fn contains(&self, uid: &str) -> Option<String> {
        self.events
            .lock()
            .expect("замок календаря")
            .iter()
            .find(|item| item.uid == uid)
            .map(|item| item.ics.clone())
    }

    /// Счётчики обращений.
    fn calls(&self) -> Calls {
        *self.calls.lock().expect("замок счётчиков")
    }

    /// Следующая версия события.
    fn bump(&self) -> String {
        let next = self.version.fetch_add(1, Ordering::SeqCst) + 1;
        format!("etag-{next}")
    }

    /// Учесть обращение.
    fn count(&self, pick: impl Fn(&mut Calls) -> &mut usize) {
        let mut calls = self.calls.lock().expect("замок счётчиков");
        *pick(&mut calls) += 1;
    }
}

impl CalendarProvider for FakeCalendar {
    fn connect<'a>(&'a self, _params: &'a ConnectionParams) -> ProviderFuture<'a, ()> {
        Box::pin(async move {
            self.count(|calls| &mut calls.connects);
            Ok(())
        })
    }

    fn list<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        _since: Option<DateTime<Utc>>,
    ) -> ProviderFuture<'a, Vec<RemoteEvent>> {
        Box::pin(async move {
            self.count(|calls| &mut calls.lists);
            let events = self.events.lock().expect("замок календаря");
            Ok(events
                .iter()
                .map(|item| RemoteEvent {
                    uid: item.uid.clone(),
                    etag: Some(item.etag.clone()),
                    ics: item.ics.clone(),
                })
                .collect())
        })
    }

    fn put<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        event: &'a RemoteEvent,
    ) -> ProviderFuture<'a, String> {
        Box::pin(async move {
            self.count(|calls| &mut calls.puts);
            let etag = self.bump();
            let mut events = self.events.lock().expect("замок календаря");

            match events.iter_mut().find(|item| item.uid == event.uid) {
                // Обновление: без совпадающего `ETag` — конфликт версий.
                Some(stored) => {
                    if event.etag.as_deref() != Some(stored.etag.as_str()) {
                        return Err(ProviderError::Conflict {
                            etag: Some(stored.etag.clone()),
                        });
                    }
                    stored.ics = event.ics.clone();
                    stored.etag = etag.clone();
                }
                // Создание: `ETag` передан — значит, мы думали, что событие есть.
                None => {
                    if event.etag.is_some() {
                        return Err(ProviderError::NotFound);
                    }
                    events.push(StoredEvent {
                        uid: event.uid.clone(),
                        etag: etag.clone(),
                        ics: event.ics.clone(),
                    });
                }
            }

            Ok(etag)
        })
    }

    fn delete<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        uid: &'a str,
        _etag: Option<&'a str>,
    ) -> ProviderFuture<'a, ()> {
        Box::pin(async move {
            self.count(|calls| &mut calls.deletes);
            let mut events = self.events.lock().expect("замок календаря");
            let before = events.len();
            events.retain(|item| item.uid != uid);
            if events.len() == before {
                return Err(ProviderError::NotFound);
            }
            Ok(())
        })
    }

    fn pull<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        uid: &'a str,
    ) -> ProviderFuture<'a, Option<RemoteEvent>> {
        Box::pin(async move {
            let events = self.events.lock().expect("замок календаря");
            Ok(events
                .iter()
                .find(|item| item.uid == uid)
                .map(|item| RemoteEvent {
                    uid: item.uid.clone(),
                    etag: Some(item.etag.clone()),
                    ics: item.ics.clone(),
                }))
        })
    }
}

/// Фикстура испытания: пользователь, подключение и задачи в живой БД.
struct Fixture {
    /// Пул PostgreSQL.
    pool: PgPool,
    /// Владелец данных.
    user_id: Uuid,
}

impl Fixture {
    /// Создать пользователя (уникальный отрицательный `tg_user_id`).
    async fn new() -> Option<Self> {
        let pool = live_pool().await?;
        let tg_user_id = unique_tg_user_id();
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

    /// Убрать данные испытания: строки пользователя уходят каскадом
    /// (`tasks`, `calendar_connections`, `calendar_events`).
    async fn cleanup(&self) {
        sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(self.user_id)
            .execute(&self.pool)
            .await
            .expect("уборка данных испытания");
    }

    /// Создать задачу со сроком.
    async fn task(&self, title: &str) -> Uuid {
        let mut new = NewTask::new(title);
        new.due_at = Some(Utc::now() + Duration::hours(3));
        tasks_repo::insert(&self.pool, self.user_id, &new, 60)
            .await
            .expect("задача испытания")
            .id
    }

    /// Задача из БД (`None` — удалена).
    async fn task_row(&self, task_id: Uuid) -> Option<plannir::tasks::domain::Task> {
        tasks_repo::get(&self.pool, self.user_id, task_id)
            .await
            .expect("чтение задачи")
    }

    /// Переписать заголовок задачи: локальное изменение с новым `updated_at`.
    async fn retitle(&self, task_id: Uuid, title: &str) {
        let patch = TaskPatch {
            title: Some(title.to_owned()),
            ..TaskPatch::default()
        };
        let updated = tasks_repo::update(&self.pool, self.user_id, task_id, &patch, 60)
            .await
            .expect("правка задачи");
        assert!(updated.is_some(), "задача была и обновилась");
    }

    /// Снять срок у задачи — то же, что делает `PUT {"dueAt": null}` в API.
    async fn clear_due_at(&self, task_id: Uuid) {
        let clear = plannir::tasks::domain::TaskClear {
            description: false,
            due_at: true,
            start_at: false,
            recurrence_rule: false,
        };
        let updated = tasks_repo::update_with_clear(
            &self.pool,
            self.user_id,
            task_id,
            &TaskPatch::default(),
            &clear,
            60,
            0,
        )
        .await
        .expect("снятие срока");
        let task = updated.expect("задача была");
        assert!(task.due_at.is_none(), "срок снят: {:?}", task.due_at);
    }

    /// Удалить задачу (событие у провайдера при этом остаётся — так выглядит
    /// удаление задачи со стороны календаря).
    async fn delete_task(&self, task_id: Uuid) {
        let removed = tasks_repo::delete(&self.pool, self.user_id, task_id)
            .await
            .expect("удаление задачи");
        assert!(removed, "задача была и удалилась");
    }

    /// Активное подключение календаря с открытым (dev) `config`.
    async fn connect_caldav(&self, active: bool) -> Uuid {
        self.connection(
            "caldav",
            json!({"base_url": "https://caldav.test.invalid"}),
            active,
        )
        .await
    }

    /// Подключение заданного провайдера.
    async fn connection(&self, provider: &str, config: Value, active: bool) -> Uuid {
        sqlx::query(
            "INSERT INTO calendar_connections (user_id, provider, config, folder, active) \
             VALUES ($1, $2, $3, '/tasks', $4) RETURNING id",
        )
        .bind(self.user_id)
        .bind(provider)
        .bind(config)
        .bind(active)
        .fetch_one(&self.pool)
        .await
        .expect("подключение календаря")
        .try_get("id")
        .expect("id подключения")
    }

    /// Строки `calendar_events` подключения.
    async fn bindings(&self, connection_id: Uuid) -> Vec<(String, Option<String>, Option<Uuid>)> {
        sqlx::query(
            "SELECT remote_uid, e_tag, task_id FROM calendar_events \
             WHERE connection_id = $1 ORDER BY remote_uid",
        )
        .bind(connection_id)
        .fetch_all(&self.pool)
        .await
        .expect("строки привязки")
        .into_iter()
        .map(|row| {
            (
                row.try_get("remote_uid").expect("uid"),
                row.try_get("e_tag").expect("etag"),
                row.try_get("task_id").expect("task_id"),
            )
        })
        .collect()
    }

    /// `last_sync_at` подключения.
    async fn last_sync_at(&self, connection_id: Uuid) -> Option<DateTime<Utc>> {
        sqlx::query_scalar("SELECT last_sync_at FROM calendar_connections WHERE id = $1")
            .bind(connection_id)
            .fetch_one(&self.pool)
            .await
            .expect("last_sync_at")
    }
}

/// Событие «наше»: построено из задачи и помечено маркером.
fn our_event(task: &plannir::tasks::domain::Task) -> String {
    event_from_task(task).expect("событие из задачи")
}

/// База для `tg_user_id` этого прогона: снимается с часов ровно один раз.
static BASE: std::sync::OnceLock<i64> = std::sync::OnceLock::new();

/// Счётчик вызовов внутри прогона: каждое испытание получает своё значение.
static SEQ: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// Уникальный отрицательный `tg_user_id` (настоящие id положительны).
///
/// Основа — наносекунды, снятые один раз, дальше строго монотонный счётчик:
/// значение монотонно убывает и не повторяется. Складывать `nanos + step` было
/// нельзя: два потока читают часы до `fetch_add` в разном порядке, и суммы
/// сходятся (ловлено в CI: `users_tg_user_id_key` — duplicate key). Для
/// нескольких прогонов база разная (сдвиг на 10⁷ вызовов не даёт пересечься).
fn unique_tg_user_id() -> i64 {
    use std::sync::atomic::Ordering as AtomicOrdering;
    let base = *BASE.get_or_init(|| {
        let nanos = Utc::now()
            .timestamp_nanos_opt()
            .unwrap_or_default()
            .rem_euclid(1_000_000_000_000);
        // −(10×наносекунды + 10⁷): вниз от базы ещё 10⁷ уникальных значений
        -(nanos * 10 + 10_000_000)
    });
    base + SEQ.fetch_add(1, AtomicOrdering::SeqCst)
}

fn keyring() -> Keyring {
    Keyring::new(EnvelopeKey::new("sync-test", &TEST_KEY).expect("ключ испытания"))
}

#[tokio::test]
async fn foreign_events_are_ignored() -> Result<(), Box<dyn Error>> {
    let Some(fixture) = Fixture::new().await else {
        return Ok(());
    };
    let connection_id = fixture.connect_caldav(true).await;
    let calendar = FakeCalendar::new();
    let foreign = "BEGIN:VCALENDAR
VERSION:2.0
BEGIN:VEVENT
UID:chuzhoe@example.com
SUMMARY:Чужое событие
DTSTART:20261012T090000Z
END:VEVENT
END:VCALENDAR
";
    calendar.seed("chuzhoe@example.com", foreign);

    let stats = sync_connection(&fixture.pool, &calendar, None, connection_id).await?;

    assert_eq!(stats.ignored, 1, "чужое событие пропущено: {stats}");
    assert_eq!(stats.listed, 1);
    assert!(
        fixture.bindings(connection_id).await.is_empty(),
        "в calendar_events чужое событие не пишется"
    );
    assert_eq!(
        calendar.calls().puts,
        0,
        "чужое событие не перезаписывается"
    );
    assert_eq!(calendar.calls().deletes, 0, "чужое событие не удаляется");
    assert_eq!(
        calendar.contains("chuzhoe@example.com").as_deref(),
        Some(foreign),
        "текст чужого события не изменён"
    );
    assert!(
        fixture.last_sync_at(connection_id).await.is_some(),
        "граница прогона записана"
    );
    println!(
        "чужое событие: {stats}, put {}, delete {}",
        calendar.calls().puts,
        calendar.calls().deletes
    );
    fixture.cleanup().await;
    Ok(())
}

#[tokio::test]
async fn own_event_is_adopted_and_repeat_run_is_idempotent() -> Result<(), Box<dyn Error>> {
    let Some(fixture) = Fixture::new().await else {
        return Ok(());
    };
    let connection_id = fixture.connect_caldav(true).await;
    let task_id = fixture.task("Задача с событием").await;
    let task = fixture.task_row(task_id).await.expect("задача есть");
    let calendar = FakeCalendar::new();
    // Событие уже в календаре (например, его положил прошлый сеанс).
    let seed_etag = calendar.seed(&uid_for_task(task_id), &our_event(&task));

    let first = sync_connection(&fixture.pool, &calendar, None, connection_id).await?;
    let after_first = calendar.calls();
    let task_after_first = fixture.task_row(task_id).await.expect("задача есть");

    assert_eq!(first.adopted, 1, "событие принято: {first}");
    assert_eq!(first.overwritten, 0);
    let bindings = fixture.bindings(connection_id).await;
    assert_eq!(bindings.len(), 1, "строка привязки одна");
    assert_eq!(bindings[0].0, uid_for_task(task_id));
    assert_eq!(bindings[0].2, Some(task_id));
    assert!(
        bindings[0]
            .1
            .as_deref()
            .is_some_and(|etag| etag != seed_etag),
        "сохранён ETag новой версии, а не исходный"
    );
    assert_eq!(after_first.puts, 1, "первый прогон записал событие");

    // Второй прогон: в календаре и в задачах ничего не менялось.
    let second = sync_connection(&fixture.pool, &calendar, None, connection_id).await?;
    let after_second = calendar.calls();

    assert_eq!(second.unchanged, 1, "второй прогон: {second}");
    assert_eq!(second.adopted, 0);
    assert_eq!(second.overwritten, 0);
    assert_eq!(second.deleted, 0);
    assert_eq!(
        after_second.puts, after_first.puts,
        "второй прогон не пишет в календарь"
    );
    assert_eq!(after_second.deletes, after_first.deletes);
    assert_eq!(
        fixture
            .task_row(task_id)
            .await
            .expect("задача есть")
            .updated_at,
        task_after_first.updated_at,
        "задача не менялась: источник истины — она сама"
    );
    println!(
        "первый прогон: {first} (put {}), второй: {second} (put {})",
        after_first.puts, after_second.puts
    );
    fixture.cleanup().await;
    Ok(())
}

#[tokio::test]
async fn remote_change_of_marked_event_is_overwritten_from_task() -> Result<(), Box<dyn Error>> {
    let Some(fixture) = Fixture::new().await else {
        return Ok(());
    };
    let connection_id = fixture.connect_caldav(true).await;
    let task_id = fixture.task("Правило task-wins").await;
    let task = fixture.task_row(task_id).await.expect("задача есть");
    let uid = uid_for_task(task_id);
    let calendar = FakeCalendar::new();
    calendar.seed(&uid, &our_event(&task));
    sync_connection(&fixture.pool, &calendar, None, connection_id).await?;

    // Кто-то поправил наше событие в календаре: заголовок и время.
    let changed = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:\
                   {UID}\r\nSUMMARY:Правка из календаря\r\nDTSTART:20261012T100000Z\r\n\
                   {MARKER}:{TASK}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        .replace("{UID}", &uid)
        .replace("{TASK}", &task_id.to_string())
        .replace("{MARKER}", TASK_MARKER);
    calendar.edit_outside(&uid, &changed);
    let puts_before = calendar.calls().puts;

    let stats = sync_connection(&fixture.pool, &calendar, None, connection_id).await?;

    assert_eq!(
        stats.overwritten, 1,
        "правка календаря перекрыта задачей: {stats}"
    );
    assert_eq!(stats.unchanged, 0);
    assert_eq!(
        calendar.calls().puts,
        puts_before + 1,
        "ровно одна перезапись"
    );
    let in_calendar = calendar.contains(&uid).expect("событие на месте");
    assert!(
        in_calendar.contains("Правило task-wins"),
        "в календаре снова задача: {in_calendar}"
    );
    assert!(
        !in_calendar.contains("Правка из календаря"),
        "правка из календаря не осталась"
    );
    let task_after = fixture.task_row(task_id).await.expect("задача есть");
    assert_eq!(
        task_after.title, task.title,
        "задача не переписана календарём"
    );
    assert_eq!(
        task_after.updated_at, task.updated_at,
        "задача не менялась — правило task-wins"
    );
    println!(
        "task-wins: {stats}, puts {puts_before} → {}",
        calendar.calls().puts
    );
    fixture.cleanup().await;
    Ok(())
}

#[tokio::test]
async fn orphan_event_is_deleted_when_task_is_gone() -> Result<(), Box<dyn Error>> {
    let Some(fixture) = Fixture::new().await else {
        return Ok(());
    };
    let connection_id = fixture.connect_caldav(true).await;
    let task_id = fixture.task("Удаляемая задача").await;
    let task = fixture.task_row(task_id).await.expect("задача есть");
    let uid = uid_for_task(task_id);
    let calendar = FakeCalendar::new();
    calendar.seed(&uid, &our_event(&task));
    sync_connection(&fixture.pool, &calendar, None, connection_id).await?;
    assert_eq!(fixture.bindings(connection_id).await.len(), 1);

    // Задача удалена, событие в календаре осталось.
    fixture.delete_task(task_id).await;

    let stats = sync_connection(&fixture.pool, &calendar, None, connection_id).await?;

    assert_eq!(stats.deleted, 1, "сирота удалена: {stats}");
    assert!(
        calendar.contains(&uid).is_none(),
        "событие убрано из календаря"
    );
    assert!(
        fixture.bindings(connection_id).await.is_empty(),
        "строка привязки убрана"
    );

    // Повтор: удалять уже нечего, прогон ничего не пишет.
    let again = sync_connection(&fixture.pool, &calendar, None, connection_id).await?;
    assert_eq!(again.deleted, 0, "повторный прогон: {again}");
    assert_eq!(again.listed, 0, "события в календаре больше нет");
    println!("сирота: {stats}, повтор: {again}");
    fixture.cleanup().await;
    Ok(())
}

#[tokio::test]
async fn clearing_due_at_deletes_own_event() -> Result<(), Box<dyn Error>> {
    let Some(fixture) = Fixture::new().await else {
        return Ok(());
    };
    let connection_id = fixture.connect_caldav(true).await;
    let task_id = fixture.task("Задача со снятым сроком").await;
    let task = fixture.task_row(task_id).await.expect("задача есть");
    let uid = uid_for_task(task_id);
    let calendar = FakeCalendar::new();
    calendar.seed(&uid, &our_event(&task));

    // Первый прогон: событие принято, привязка записана вместе с `ETag`.
    let first = sync_connection(&fixture.pool, &calendar, None, connection_id).await?;
    assert_eq!(fixture.bindings(connection_id).await.len(), 1, "{first}");

    // Срок снимают. Событие в календаре при этом не менялось — его `ETag`
    // совпадает с сохранённым, и проверка срока обязана стоять до сравнения
    // версий, иначе прогон выйдет «писать нечего» и событие останется призраком.
    fixture.clear_due_at(task_id).await;

    let stats = sync_connection(&fixture.pool, &calendar, None, connection_id).await?;

    assert_eq!(
        stats.deleted, 1,
        "событие задачи без срока удалено: {stats}"
    );
    assert!(
        calendar.contains(&uid).is_none(),
        "событие убрано из календаря"
    );
    assert!(
        fixture.bindings(connection_id).await.is_empty(),
        "строка привязки убрана"
    );
    assert_eq!(
        calendar.calls().deletes,
        1,
        "провайдер получил ровно один delete"
    );

    // Повтор: удалять уже нечего, прогон ничего не пишет.
    let again = sync_connection(&fixture.pool, &calendar, None, connection_id).await?;
    assert_eq!(again.deleted, 0, "повторный прогон: {again}");
    assert_eq!(again.listed, 0, "события в календаре больше нет");
    println!("снятие срока: {stats}, повтор: {again}");
    fixture.cleanup().await;
    Ok(())
}

#[tokio::test]
async fn clearing_due_at_keeps_foreign_event() -> Result<(), Box<dyn Error>> {
    let Some(fixture) = Fixture::new().await else {
        return Ok(());
    };
    let connection_id = fixture.connect_caldav(true).await;
    let task_id = fixture
        .task("Задача со снятым сроком и чужим соседом")
        .await;
    let task = fixture.task_row(task_id).await.expect("задача есть");
    let uid = uid_for_task(task_id);
    let calendar = FakeCalendar::new();
    let foreign = "BEGIN:VCALENDAR
VERSION:2.0
BEGIN:VEVENT
UID:chuzhoe@example.com
SUMMARY:Чужое событие
DTSTART:20261012T090000Z
END:VEVENT
END:VCALENDAR
";
    calendar.seed("chuzhoe@example.com", foreign);
    calendar.seed(&uid, &our_event(&task));
    sync_connection(&fixture.pool, &calendar, None, connection_id).await?;

    fixture.clear_due_at(task_id).await;
    let stats = sync_connection(&fixture.pool, &calendar, None, connection_id).await?;

    assert_eq!(stats.deleted, 1, "наше событие удалено: {stats}");
    assert!(calendar.contains(&uid).is_none(), "нашего события нет");
    assert_eq!(
        calendar.contains("chuzhoe@example.com").as_deref(),
        Some(foreign),
        "чужое событие не изменено"
    );
    println!("снятие срока при чужом соседе: {stats}");
    fixture.cleanup().await;
    Ok(())
}

#[tokio::test]
async fn marker_with_foreign_uid_is_never_deleted() -> Result<(), Box<dyn Error>> {
    let Some(fixture) = Fixture::new().await else {
        return Ok(());
    };
    let connection_id = fixture.connect_caldav(true).await;
    let task_id = fixture.task("Задача с чужой копией").await;
    let task = fixture.task_row(task_id).await.expect("задача есть");
    // Маркер наш, `UID` — чужой: копию создал кто-то другой, хозяева не мы.
    let foreign_uid = format!("{task_id}@example.com");
    let ics = our_event(&task).replace(&uid_for_task(task_id), &foreign_uid);
    let calendar = FakeCalendar::new();
    calendar.seed(&foreign_uid, &ics);

    let stats = sync_connection(&fixture.pool, &calendar, None, connection_id).await?;

    assert_eq!(stats.ignored, 1, "чужой UID — пропуск: {stats}");
    assert_eq!(calendar.calls().deletes, 0, "чужое событие не удаляем");
    assert!(
        calendar.contains(&foreign_uid).is_some(),
        "событие чужого UID осталось в календаре"
    );
    assert!(fixture.bindings(connection_id).await.is_empty());
    // Вторая копия той же задачи не создаётся: в календаре пользователя было
    // бы два события об одной задаче.
    assert_eq!(
        stats.push_skipped, 1,
        "задача не отправлена второй раз: {stats}"
    );
    assert!(
        calendar.contains(&uid_for_task(task_id)).is_none(),
        "своей копии события не появилось"
    );
    println!("чужой UID: {stats}");
    fixture.cleanup().await;
    Ok(())
}

#[tokio::test]
async fn inactive_connection_and_foreign_provider_are_refused() -> Result<(), Box<dyn Error>> {
    let Some(fixture) = Fixture::new().await else {
        return Ok(());
    };
    let calendar = FakeCalendar::new();

    let inactive = fixture.connect_caldav(false).await;
    let err = sync_connection(&fixture.pool, &calendar, None, inactive)
        .await
        .expect_err("выключенное подключение");
    assert!(matches!(err, SyncError::NotActive(_)), "отказ: {err}");

    let google = fixture
        .connection(
            "google",
            json!({"base_url": "https://google.test.invalid"}),
            true,
        )
        .await;
    let err = sync_connection(&fixture.pool, &calendar, None, google)
        .await
        .expect_err("провайдер v1.1");
    assert!(
        matches!(err, SyncError::UnsupportedProvider(_)),
        "отказ: {err}"
    );
    assert_eq!(calendar.calls().connects, 0, "до провайдера дело не дошло");
    println!("отказы: неактивное и google — как ожидалось");
    fixture.cleanup().await;
    Ok(())
}

#[tokio::test]
async fn encrypted_config_needs_the_keyring() -> Result<(), Box<dyn Error>> {
    let Some(fixture) = Fixture::new().await else {
        return Ok(());
    };
    let inner = json!({"base_url": "https://caldav.test.invalid", "secret": "app-pass"});
    let sealed = keyring()
        .seal(serde_json::to_vec(&inner)?.as_slice())
        .expect("шифрование");
    let config = json!({
        "v": 1,
        "key_id": "sync-test",
        "blob": base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            &sealed
        ),
    });
    let connection_id = fixture.connection("caldav", config, true).await;
    let calendar = FakeCalendar::new();

    // Без ключа — явный отказ, а не «попробуем как открытый текст».
    let err = sync_connection(&fixture.pool, &calendar, None, connection_id)
        .await
        .expect_err("конверт без ключа");
    assert!(matches!(err, SyncError::Config(_)), "отказ: {err}");
    assert_eq!(calendar.calls().connects, 0);

    // С ключом — прогон проходит.
    let stats = sync_connection(&fixture.pool, &calendar, Some(&keyring()), connection_id).await?;
    assert_eq!(stats.listed, 0, "пустой календарь: {stats}");
    assert_eq!(calendar.calls().connects, 1, "подключились один раз");
    println!("конверт: без ключа отказ, с ключом прогон прошёл");
    fixture.cleanup().await;
    Ok(())
}

#[tokio::test]
async fn handler_resolves_connection_by_payload_user_id() -> Result<(), Box<dyn Error>> {
    let Some(fixture) = Fixture::new().await else {
        return Ok(());
    };
    let connection_id = fixture.connect_caldav(true).await;
    let task_id = fixture.task("Задача подтверждения").await;
    let task = fixture.task_row(task_id).await.expect("задача есть");
    let calendar = std::sync::Arc::new(FakeCalendar::new());
    calendar.seed(&uid_for_task(task_id), &our_event(&task));

    let handler = CalendarSyncHandler::new(fixture.pool.clone(), calendar.clone(), None);

    // payload как у подтверждения голосовой задачи (P4-T5).
    let payload = json!({
        "job_id": format!("{SYNC_JOB_KIND}:{task_id}"),
        "task_id": task_id.to_string(),
        "user_id": fixture.user_id.to_string(),
    });
    JobHandler::handle(&handler, payload).await?;
    assert_eq!(
        fixture.bindings(connection_id).await.len(),
        1,
        "обработчик нашёл подключение по user_id и синхронизировал его"
    );

    // payload без user_id — постоянный отказ, а не молчаливый «успех».
    let err = JobHandler::handle(
        &handler,
        json!({"job_id": "calendar.sync:без-пользователя"}),
    )
    .await
    .expect_err("payload без user_id");
    assert!(err.is_permanent(), "отказ постоянный: {err}");

    // Пользователь без подключения — не отказ: синхронизировать нечего.
    let stranger = Uuid::new_v4();
    JobHandler::handle(&handler, json!({"user_id": stranger.to_string()})).await?;
    println!("обработчик: синхронизация по user_id, отказ без user_id");
    fixture.cleanup().await;
    Ok(())
}

#[tokio::test]
async fn new_local_task_is_created_in_calendar() -> Result<(), Box<dyn Error>> {
    let Some(fixture) = Fixture::new().await else {
        return Ok(());
    };
    let connection_id = fixture.connect_caldav(true).await;
    let calendar = FakeCalendar::new();

    // Пустой прогон: подключение синхронизировано, задач и событий нет.
    let empty = sync_connection(&fixture.pool, &calendar, None, connection_id).await?;
    assert_eq!(empty.pushed, 0, "отправлять нечего: {empty}");

    // Задача появляется после прогона — это и есть локальное изменение.
    // Пауза отделяет `updated_at` задачи от `last_sync_at` прогона: сравнение
    // в `changed_tasks` строгое (`updated_at > last_sync_at`).
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    let task_id = fixture.task("Задача отправляется в календарь").await;
    let puts_before = calendar.calls().puts;

    let stats = sync_connection(&fixture.pool, &calendar, None, connection_id).await?;

    assert_eq!(stats.pushed, 1, "задача отправлена: {stats}");
    assert_eq!(stats.listed, 0, "в календаре нечего было читать");
    assert_eq!(calendar.calls().puts, puts_before + 1, "ровно одна запись");
    let uid = uid_for_task(task_id);
    let ics = calendar
        .contains(&uid)
        .expect("событие создано в календаре");
    assert!(
        ics.contains("Задача отправляется в календарь"),
        "в событии заголовок задачи: {ics}"
    );
    assert!(
        ics.contains(TASK_MARKER),
        "событие помечено маркером: {ics}"
    );
    let bindings = fixture.bindings(connection_id).await;
    assert_eq!(bindings.len(), 1, "появилась строка привязки");
    assert_eq!(bindings[0].0, uid);
    assert!(
        bindings[0].1.is_some(),
        "сохранена версия, которую вернул провайдер"
    );

    // Повтор без изменений: событие уже в календаре, писать нечего.
    let again = sync_connection(&fixture.pool, &calendar, None, connection_id).await?;
    assert_eq!(again.pushed, 0, "повторный прогон: {again}");
    assert_eq!(again.unchanged, 1, "событие узнано по версии: {again}");
    assert_eq!(
        calendar.calls().puts,
        puts_before + 1,
        "повторный прогон не пишет в календарь"
    );
    println!("новая задача: {stats}; повтор: {again}");
    fixture.cleanup().await;
    Ok(())
}

#[tokio::test]
async fn local_edit_is_pushed_even_when_event_is_untouched() -> Result<(), Box<dyn Error>> {
    let Some(fixture) = Fixture::new().await else {
        return Ok(());
    };
    let connection_id = fixture.connect_caldav(true).await;
    let task_id = fixture.task("Исходный заголовок").await;
    let calendar = FakeCalendar::new();
    // Первый прогон создаёт событие (задача появилась раньше первой синхронизации).
    let first = sync_connection(&fixture.pool, &calendar, None, connection_id).await?;
    assert_eq!(first.pushed, 1, "событие создано первым прогоном: {first}");
    let uid = uid_for_task(task_id);
    assert!(calendar.contains(&uid).is_some());

    // Правим задачу: событие в календаре никто не трогал, его версия совпадает
    // с сохранённой. Такую задачу pull не увидит как изменение — её обязан
    // отправить push.
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    fixture.retitle(task_id, "Заголовок после правки").await;
    let puts_before = calendar.calls().puts;

    let stats = sync_connection(&fixture.pool, &calendar, None, connection_id).await?;

    assert_eq!(stats.unchanged, 1, "pull писать нечего: {stats}");
    assert_eq!(stats.pushed, 1, "правку отправил push: {stats}");
    assert_eq!(calendar.calls().puts, puts_before + 1, "ровно одна запись");
    let ics = calendar.contains(&uid).expect("событие на месте");
    assert!(
        ics.contains("Заголовок после правки"),
        "в календаре новая формулировка: {ics}"
    );
    assert!(
        !ics.contains("Исходный заголовок"),
        "старой формулировки не осталось: {ics}"
    );
    println!("правка задачи: {stats}");
    fixture.cleanup().await;
    Ok(())
}

#[tokio::test]
async fn local_and_remote_edit_give_exactly_one_write() -> Result<(), Box<dyn Error>> {
    let Some(fixture) = Fixture::new().await else {
        return Ok(());
    };
    let connection_id = fixture.connect_caldav(true).await;
    let task_id = fixture.task("Правка с двух сторон").await;
    let calendar = FakeCalendar::new();
    sync_connection(&fixture.pool, &calendar, None, connection_id).await?;
    let uid = uid_for_task(task_id);

    // Одновременно: задача изменена локально, событие — в календаре.
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    fixture.retitle(task_id, "Локальная правка").await;
    let remote = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:{UID}\r\n\
                  SUMMARY:Правка из календаря\r\nDTSTART:20261012T100000Z\r\n\
                  {MARKER}:{TASK}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        .replace("{UID}", &uid)
        .replace("{TASK}", &task_id.to_string())
        .replace("{MARKER}", TASK_MARKER);
    calendar.edit_outside(&uid, &remote);
    let puts_before = calendar.calls().puts;

    let stats = sync_connection(&fixture.pool, &calendar, None, connection_id).await?;

    assert_eq!(stats.overwritten, 1, "pull перезаписал событие: {stats}");
    assert_eq!(stats.pushed, 0, "push не пишет второй раз: {stats}");
    assert_eq!(stats.push_skipped, 1, "задача пропущена в push: {stats}");
    assert_eq!(
        calendar.calls().puts,
        puts_before + 1,
        "ровно одна запись за прогон"
    );
    let ics = calendar.contains(&uid).expect("событие на месте");
    assert!(
        ics.contains("Локальная правка"),
        "в календаре формулировка задачи (task-wins): {ics}"
    );
    println!("правка с двух сторон: {stats}");
    fixture.cleanup().await;
    Ok(())
}

#[tokio::test]
async fn event_deleted_in_calendar_is_restored() -> Result<(), Box<dyn Error>> {
    let Some(fixture) = Fixture::new().await else {
        return Ok(());
    };
    let connection_id = fixture.connect_caldav(true).await;
    let task_id = fixture.task("Задача с удалённым событием").await;
    let calendar = FakeCalendar::new();
    sync_connection(&fixture.pool, &calendar, None, connection_id).await?;
    let uid = uid_for_task(task_id);
    assert!(calendar.remove(&uid), "событие было и удалено извне");
    let puts_before = calendar.calls().puts;

    let stats = sync_connection(&fixture.pool, &calendar, None, connection_id).await?;

    assert_eq!(stats.listed, 0, "в календаре события нет: {stats}");
    assert_eq!(stats.pushed, 1, "событие восстановлено: {stats}");
    assert_eq!(calendar.calls().puts, puts_before + 1, "одна запись");
    let ics = calendar
        .contains(&uid)
        .expect("событие вернулось в календарь");
    assert!(
        ics.contains("Задача с удалённым событием"),
        "событие собрано из задачи: {ics}"
    );
    let bindings = fixture.bindings(connection_id).await;
    assert_eq!(bindings.len(), 1, "привязка одна, версия обновлена");
    assert!(bindings[0].1.is_some());

    // И повтор: событие на месте, писать нечего.
    let again = sync_connection(&fixture.pool, &calendar, None, connection_id).await?;
    assert_eq!(again.pushed, 0, "повтор: {again}");
    assert_eq!(calendar.calls().puts, puts_before + 1);
    println!("восстановление события: {stats}; повтор: {again}");
    fixture.cleanup().await;
    Ok(())
}

/// Провайдер, который всегда отказывает: нужен для алерта о серии неудач.
struct BrokenCalendar;

impl CalendarProvider for BrokenCalendar {
    fn connect<'a>(&'a self, _params: &'a ConnectionParams) -> ProviderFuture<'a, ()> {
        Box::pin(async move {
            Err(ProviderError::Transport(
                "нет связи с календарём".to_owned(),
            ))
        })
    }

    fn list<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        _since: Option<DateTime<Utc>>,
    ) -> ProviderFuture<'a, Vec<RemoteEvent>> {
        Box::pin(async move {
            Err(ProviderError::Transport(
                "нет связи с календарём".to_owned(),
            ))
        })
    }

    fn put<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        _event: &'a RemoteEvent,
    ) -> ProviderFuture<'a, String> {
        Box::pin(async move {
            Err(ProviderError::Transport(
                "нет связи с календарём".to_owned(),
            ))
        })
    }

    fn delete<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        _uid: &'a str,
        _etag: Option<&'a str>,
    ) -> ProviderFuture<'a, ()> {
        Box::pin(async move {
            Err(ProviderError::Transport(
                "нет связи с календарём".to_owned(),
            ))
        })
    }

    fn pull<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        _uid: &'a str,
    ) -> ProviderFuture<'a, Option<RemoteEvent>> {
        Box::pin(async move {
            Err(ProviderError::Transport(
                "нет связи с календарём".to_owned(),
            ))
        })
    }
}

/// Запись отправленных алертов вместо телеграма.
#[derive(Default)]
struct AlertRecorder {
    /// Что отправлено: получатель и текст.
    sent: Mutex<Vec<(i64, String)>>,
}

impl AlertRecorder {
    fn sent(&self) -> Vec<(i64, String)> {
        self.sent.lock().expect("замок записей").clone()
    }
}

impl NotifyAlert for AlertRecorder {
    fn alert<'a>(&'a self, tg_user_id: i64, _user_id: Uuid, text: String) -> AlertFuture<'a> {
        Box::pin(async move {
            self.sent
                .lock()
                .expect("замок записей")
                .push((tg_user_id, text));
            Ok(())
        })
    }
}

#[tokio::test]
async fn debounce_collapses_three_triggers_into_one_job() -> Result<(), Box<dyn Error>> {
    let Some(fixture) = Fixture::new().await else {
        return Ok(());
    };
    let connection_id = fixture.connect_caldav(true).await;
    // Три подтверждения подряд: три задачи, три триггера синхронизации.
    let first = fixture.task("Первая за окно").await;
    let second = fixture.task("Вторая за окно").await;
    let third = fixture.task("Третья за окно").await;

    let a = enqueue_sync(&fixture.pool, fixture.user_id, Some(first)).await?;
    let b = enqueue_sync(&fixture.pool, fixture.user_id, Some(second)).await?;
    let c = enqueue_sync(&fixture.pool, fixture.user_id, Some(third)).await?;

    assert!(
        matches!(a, SyncEnqueue::Queued(_)),
        "первый триггер ставит задачу: {a:?}"
    );
    assert_eq!(
        b,
        SyncEnqueue::AlreadyQueued,
        "второй триггер окна строки не создаёт"
    );
    assert_eq!(
        c,
        SyncEnqueue::AlreadyQueued,
        "третий триггер окна строки не создаёт"
    );
    assert!(
        c.has_connection(),
        "для текста подтверждения подключение считается активным"
    );

    // Нет подключения — ставить нечего, и об этом честно сказано вызывающему.
    let stranger = Uuid::new_v4();
    assert_eq!(
        enqueue_sync(&fixture.pool, stranger, None).await?,
        SyncEnqueue::NoConnection
    );

    let rows: Vec<(i64, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT id, payload->>'job_id', scheduled_at FROM jobs \
         WHERE kind = 'calendar.sync' AND payload->>'connection_id' = $1",
    )
    .bind(connection_id.to_string())
    .fetch_all(&fixture.pool)
    .await?;
    assert_eq!(rows.len(), 1, "одна строка очереди на окно: {rows:?}");
    let (_, job_id, scheduled_at) = &rows[0];
    assert!(
        job_id.contains(&connection_id.to_string()),
        "ключ окна привязан к подключению: {job_id}"
    );
    // Ключ окна = номер окна, в которое триггер попал; запуск — на его конец,
    // то есть на (номер + 1) * окно.
    assert_eq!(
        scheduled_at.timestamp() % SYNC_DEBOUNCE_WINDOW_SECS,
        0,
        "запуск назначен ровно на границу окна: {scheduled_at}"
    );
    assert!(
        job_id.ends_with(&format!(
            ":{}",
            scheduled_at.timestamp() / SYNC_DEBOUNCE_WINDOW_SECS - 1
        )),
        "ключ окна содержит номер окна: {job_id}"
    );
    let now = Utc::now();
    assert!(
        *scheduled_at > now,
        "запуск отложен на конец окна: {scheduled_at}"
    );
    assert!(
        (*scheduled_at - now).num_seconds() <= SYNC_DEBOUNCE_WINDOW_SECS,
        "ждать больше окна нечего: {} с",
        (*scheduled_at - now).num_seconds()
    );
    println!("дебаунс: 3 триггера → 1 строка {job_id}, запуск в {scheduled_at}");
    fixture.cleanup().await;
    Ok(())
}

#[tokio::test]
async fn realign_queues_stale_connection_once_a_day() -> Result<(), Box<dyn Error>> {
    let Some(fixture) = Fixture::new().await else {
        return Ok(());
    };
    // Подключение, которое ни разу не синхронизировалось.
    let connection_id = fixture.connect_caldav(true).await;

    realign_connections(&fixture.pool).await?;
    let first: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM jobs WHERE kind = 'calendar.sync' \
         AND payload->>'connection_id' = $1 AND payload->>'job_id' LIKE '%realign%'",
    )
    .bind(connection_id.to_string())
    .fetch_one(&fixture.pool)
    .await?;
    assert_eq!(first, 1, "подключение без синхронизации выравнивается");

    // Повторный тик в те же сутки — второй строки нет.
    realign_connections(&fixture.pool).await?;
    let again: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM jobs WHERE kind = 'calendar.sync' \
         AND payload->>'connection_id' = $1 AND payload->>'job_id' LIKE '%realign%'",
    )
    .bind(connection_id.to_string())
    .fetch_one(&fixture.pool)
    .await?;
    assert_eq!(again, 1, "повторный тик строки не плодит");

    // Свежая синхронизация — выравнивать нечего.
    sqlx::query("UPDATE calendar_connections SET last_sync_at = now() WHERE id = $1")
        .bind(connection_id)
        .execute(&fixture.pool)
        .await?;
    realign_connections(&fixture.pool).await?;
    let after_sync: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM jobs WHERE kind = 'calendar.sync' \
         AND payload->>'connection_id' = $1 AND payload->>'job_id' LIKE '%realign%'",
    )
    .bind(connection_id.to_string())
    .fetch_one(&fixture.pool)
    .await?;
    assert_eq!(
        after_sync, 1,
        "свежее подключение не выравнивается повторно"
    );

    // Выключенное подключение выравниванию не подлежит.
    sqlx::query("UPDATE calendar_connections SET active = false WHERE id = $1")
        .bind(connection_id)
        .execute(&fixture.pool)
        .await?;
    realign_connections(&fixture.pool).await?;
    let after_off: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM jobs WHERE kind = 'calendar.sync' \
         AND payload->>'connection_id' = $1 AND payload->>'job_id' LIKE '%realign%'",
    )
    .bind(connection_id.to_string())
    .fetch_one(&fixture.pool)
    .await?;
    assert_eq!(after_off, 1, "выключенное подключение не синхронизируется");
    println!("realign: строк для подключения — {first} / {again} / {after_sync} / {after_off}");
    fixture.cleanup().await;
    Ok(())
}

#[tokio::test]
async fn alert_after_three_failures_is_sent_exactly_once() -> Result<(), Box<dyn Error>> {
    let Some(fixture) = Fixture::new().await else {
        return Ok(());
    };
    // Подключение нужно: без него `enqueue_sync` задачу не ставит.
    fixture.connect_caldav(true).await;
    let job_id = match enqueue_sync(&fixture.pool, fixture.user_id, None).await? {
        SyncEnqueue::Queued(id) => id,
        other => panic!("задача синхронизации поставлена, а её нет: {other:?}"),
    };
    let payload: Value = sqlx::query_scalar("SELECT payload FROM jobs WHERE id = $1")
        .bind(job_id)
        .fetch_one(&fixture.pool)
        .await?;

    let recorder = Arc::new(AlertRecorder::default());
    let handler = CalendarSyncHandler::new(fixture.pool.clone(), Arc::new(BrokenCalendar), None)
        .with_notifier(Some(recorder.clone()));

    // Попытки считает очередь: обработчик видит `attempts` строки.
    let set_attempts = |attempts: i32| {
        let pool = fixture.pool.clone();
        async move {
            sqlx::query("UPDATE jobs SET attempts = $2 WHERE id = $1")
                .bind(job_id)
                .bind(attempts)
                .execute(&pool)
                .await
                .expect("счётчик попыток");
        }
    };

    set_attempts(2).await;
    let err = JobHandler::handle(&handler, payload.clone())
        .await
        .expect_err("провайдер недоступен");
    assert!(
        matches!(err, JobError::Transient { .. }),
        "отказ временный: {err}"
    );
    assert!(
        recorder.sent().is_empty(),
        "на второй попытке алерта нет: {:?}",
        recorder.sent()
    );

    set_attempts(3).await;
    JobHandler::handle(&handler, payload.clone())
        .await
        .expect_err("провайдер недоступен");
    let sent = recorder.sent();
    assert_eq!(
        sent.len(),
        1,
        "на третьей попытке алерт отправлен: {sent:?}"
    );
    let tg_user_id: i64 = sqlx::query_scalar("SELECT tg_user_id FROM users WHERE id = $1")
        .bind(fixture.user_id)
        .fetch_one(&fixture.pool)
        .await?;
    assert_eq!(sent[0].0, tg_user_id, "алерт ушёл владельцу подключения");
    assert!(
        sent[0].1.contains("3 неудачные попытки"),
        "в тексте названо число попыток: {}",
        sent[0].1
    );
    assert!(
        !sent[0].1.contains("app-pass") && !sent[0].1.contains("base_url"),
        "в алерте нет ни секрета, ни параметров подключения: {}",
        sent[0].1
    );

    // Четвёртая попытка (повторный claim) второго алерта не даёт.
    set_attempts(4).await;
    JobHandler::handle(&handler, payload)
        .await
        .expect_err("провайдер недоступен");
    assert_eq!(
        recorder.sent().len(),
        1,
        "об одной и той же серии неудач сообщаем один раз"
    );
    println!(
        "алерт: попытки 2 → 0 сообщений, 3 → 1, 4 → 1; текст: {}",
        sent[0].1.replace('\n', " ")
    );
    fixture.cleanup().await;
    Ok(())
}
