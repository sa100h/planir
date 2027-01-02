//! Испытания команд бота (P3-T2) против mock Bot API и живой БД.
//!
//! Проверяется не «вызвался ли обработчик», а что именно уходит в Telegram
//! (`sendMessage` / `editMessageText` / `answerCallbackQuery` — тексты и
//! `callback_data` кнопок) и что происходит в БД.
//!
//! Отдельно закрывается ТЗ §12: `task_id` приходит из `callback_data`, то есть
//! из данных клиента. Чужая задача должна получить отказ **без изменений в БД** —
//! это проверяется чтением строки после нажатия.
//!
//! Моки подбираются по непересекающимся признакам тела запроса: httpmock берёт
//! первый подошедший мок в порядке ключей своей карты, поэтому «универсальный»
//! мок мог бы перехватить проверяемый вызов. На каждый ожидаемый вызов — свой
//! мок с фрагментом текста; «этого быть не должно» проверяется по `hits() == 0`.
//!
//! Без `DATABASE_URL` испытания печатают причину и пропускаются (инвариант
//! репозитория: `cargo test` без стенда не падает). Стенд чистит свои строки
//! перед прогоном: повторный запуск не должен видеть данные прошлого.

use std::sync::Arc;

use clap::Parser as _;
use httpmock::Method::POST;
use httpmock::MockServer;
use plannir::bot::handlers::callbacks::{CONSENT_ACCEPT, CallbackAction};
use plannir::bot::webhook::UpdateHandler;
use plannir::bot::{BotApi, Dispatcher};
use plannir::config::{Config, Secret};
use plannir::tasks::domain::{NewTask, TaskStatus};
use plannir::tasks::repo;
use plannir::users::repo as users_repo;
use serde_json::{Value, json};
use sqlx::{PgPool, Row as _};
use teloxide::types::Update;
use uuid::Uuid;

/// Фикстурный токен: настоящих секретов в испытаниях нет.
const TOKEN: &str = "123456:TEST-FIXTURE-TOKEN";
/// Фикстурный адрес Mini App — в артефактах только заглушки.
const MINI_APP: &str = "https://planner.example.com";

/// Стенд: mock Bot API + диспетчер поверх живой БД.
struct Stand {
    server: MockServer,
    dispatcher: Arc<Dispatcher>,
    pool: PgPool,
    tg_user_id: i64,
}

impl Stand {
    /// Стенд для одного пользователя. `tg_user_id` у каждого испытания свой:
    /// прогон параллельный, общие строки дали бы ложные падения.
    async fn start(tg_user_id: i64) -> Option<Self> {
        let url = std::env::var("DATABASE_URL")
            .ok()
            .filter(|url| !url.is_empty())?;
        let pool = match PgPool::connect(&url).await {
            Ok(pool) => pool,
            Err(err) => {
                println!("пропуск: PostgreSQL недоступен ({err})");
                return None;
            }
        };
        // Схема на чистой базе (как в CI) появляется только отсюда: миграции
        // идемпотентны, на уже накатанной базе это ничего не делает.
        if let Err(err) = plannir::db::run_migrations(&pool).await {
            println!("пропуск: миграции не накатаны ({err})");
            return None;
        }

        let server = MockServer::start();
        let config = Config::parse_from([
            "plannir",
            "--database-url",
            &url,
            "--telegram-bot-token",
            TOKEN,
            "--mini-app-url",
            MINI_APP,
        ]);
        let api = BotApi::with_base(Secret::new(TOKEN), server.base_url());
        let dispatcher = Arc::new(Dispatcher::new(pool.clone(), api, &config));

        let stand = Self {
            server,
            dispatcher,
            pool,
            tg_user_id,
        };
        stand.reset().await;
        Some(stand)
    }

    /// Убрать следы прошлых прогонов этого фикстурного пользователя.
    async fn reset(&self) {
        sqlx::query(
            "DELETE FROM tasks WHERE user_id IN (SELECT id FROM users WHERE tg_user_id = $1)",
        )
        .bind(self.tg_user_id)
        .execute(&self.pool)
        .await
        .expect("чистка задач");
        sqlx::query(
            "DELETE FROM calendar_connections \
             WHERE user_id IN (SELECT id FROM users WHERE tg_user_id = $1)",
        )
        .bind(self.tg_user_id)
        .execute(&self.pool)
        .await
        .expect("чистка подключений календаря");
        sqlx::query("DELETE FROM users WHERE tg_user_id = $1")
            .bind(self.tg_user_id)
            .execute(&self.pool)
            .await
            .expect("чистка пользователя");
    }

    /// Завести пользователя и выдать согласие.
    async fn consented_user(&self) -> Uuid {
        let profile = users_repo::ensure_user(&self.pool, self.tg_user_id)
            .await
            .expect("пользователь заводится");
        users_repo::grant_consent(&self.pool, self.tg_user_id)
            .await
            .expect("согласие выдаётся");
        profile.id
    }

    /// Создать задачу пользователя.
    ///
    /// Порядок списка — статус, срок, приоритет, создание, id; поэтому «пять
    /// ближайших» проверяются через `due_in_days`, а не через приоритет
    /// (приоритет ограничен схемой значениями 0..=3).
    async fn task(
        &self,
        user_id: Uuid,
        title: &str,
        status: TaskStatus,
        due_in_days: Option<i64>,
    ) -> Uuid {
        let new = NewTask {
            title: title.to_owned(),
            description: None,
            due_at: due_in_days.map(|days| chrono::Utc::now() + chrono::Duration::days(days)),
            due_has_time: true,
            start_at: None,
            start_has_time: false,
            recurrence_rule: None,
            recurrence_mode: plannir::tasks::domain::RecurrenceMode::default(),
            remind_at: None,
            priority: 0,
            tags: Vec::new(),
            status,
            priorities: Vec::new(),
        };
        repo::insert(&self.pool, user_id, &new, 60)
            .await
            .expect("задача создаётся")
            .id
    }

    /// Прогнать апдейт через тот же конвейер, что и webhook.
    async fn feed(&self, update: Update) {
        self.dispatcher.handle(update).await;
    }

    /// Статус задачи прямо из БД (проверка «БД не изменилась»).
    async fn status_of(&self, task_id: Uuid) -> Option<String> {
        sqlx::query("SELECT status FROM tasks WHERE id = $1")
            .bind(task_id)
            .fetch_optional(&self.pool)
            .await
            .expect("чтение статуса")
            .map(|row| row.get("status"))
    }

    /// Задача ещё есть в БД?
    async fn task_exists(&self, task_id: Uuid) -> bool {
        sqlx::query("SELECT 1 FROM tasks WHERE id = $1")
            .bind(task_id)
            .fetch_optional(&self.pool)
            .await
            .expect("чтение задачи")
            .is_some()
    }

    /// Профиль из БД: согласие, смещение напоминания, уведомления.
    async fn profile(&self) -> Option<(Option<chrono::DateTime<chrono::Utc>>, i32, bool)> {
        sqlx::query(
            "SELECT consent_at, reminder_offset_min, notify_enabled \
             FROM users WHERE tg_user_id = $1",
        )
        .bind(self.tg_user_id)
        .fetch_optional(&self.pool)
        .await
        .expect("чтение профиля")
        .map(|row| {
            (
                row.get("consent_at"),
                row.get("reminder_offset_min"),
                row.get("notify_enabled"),
            )
        })
    }
}

/// Путь метода Bot API с фикстурным токеном.
fn path(method: &str) -> String {
    format!("/bot{TOKEN}/{method}")
}

/// Успешный ответ Bot API.
fn ok_body() -> Value {
    json!({ "ok": true, "result": true })
}

fn user_json(tg_user_id: i64) -> Value {
    json!({
        "id": tg_user_id,
        "is_bot": false,
        "first_name": "Owner",
        "language_code": "ru",
    })
}

fn chat_json(tg_user_id: i64) -> Value {
    json!({ "id": tg_user_id, "type": "private", "first_name": "Owner" })
}

/// Разобрать апдейт так же, как это делает webhook.
///
/// Именно через строку: teloxide разбирает `Update` из заимствованных ключей
/// карты, а `serde_json::from_value` ключ занять не может — апдейт молча
/// превращается в `UpdateKind::Error` и до обработчика не доходит. Webhook
/// получает байты запроса, поэтому и здесь путь тот же.
fn parse_update(value: Value) -> Update {
    serde_json::from_str(&value.to_string()).expect("апдейт разбирается teloxide")
}

/// Апдейт с текстовым сообщением.
fn message_update(update_id: i64, tg_user_id: i64, text: &str) -> Update {
    parse_update(json!({
        "update_id": update_id,
        "message": {
            "message_id": 100,
            "date": 1_760_000_000,
            "chat": chat_json(tg_user_id),
            "from": user_json(tg_user_id),
            "text": text,
        }
    }))
}

/// Апдейт с сообщением без текста (стикер).
fn sticker_update(update_id: i64, tg_user_id: i64) -> Update {
    parse_update(json!({
        "update_id": update_id,
        "message": {
            "message_id": 101,
            "date": 1_760_000_000,
            "chat": chat_json(tg_user_id),
            "from": user_json(tg_user_id),
            "sticker": {
                "file_id": "fixture",
                "file_unique_id": "fixture",
                "width": 512,
                "height": 512,
                "is_animated": false,
                "is_video": false,
                "type": "regular",
            }
        }
    }))
}

/// Апдейт с нажатием инлайн-кнопки.
fn callback_update(update_id: i64, tg_user_id: i64, data: &str, message_id: i32) -> Update {
    parse_update(json!({
        "update_id": update_id,
        "callback_query": {
            "id": format!("cb-{update_id}"),
            "from": user_json(tg_user_id),
            "message": {
                "message_id": message_id,
                "date": 1_760_000_000,
                "chat": chat_json(tg_user_id),
                "text": "📋 Ближайшие задачи:",
            },
            "chat_instance": "fixture-chat-instance",
            "data": data,
        }
    }))
}

/// `/start` без согласия: бот просит согласие, кнопка кодирует `c:ok`,
/// в БД согласия нет.
#[tokio::test]
async fn start_without_consent_asks_for_consent() {
    let Some(stand) = Stand::start(910_100_001).await else {
        return;
    };

    let ask = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("sendMessage"))
            .body_includes("согласие на обработку данных")
            .body_includes(CONSENT_ACCEPT)
            .body_includes(MINI_APP);
        then.status(200).json_body(ok_body());
    });

    stand.feed(message_update(1, 910_100_001, "/start")).await;

    assert_eq!(ask.calls(), 1, "запрос согласия отправлен ровно один раз");
    let (consent_at, _, _) = stand.profile().await.expect("профиль заведён");
    assert!(
        consent_at.is_none(),
        "до нажатия кнопки согласия нет (ТЗ §3)"
    );
}

/// Нажатие «Согласен»: согласие появляется в БД, повторное нажатие его не сдвигает.
#[tokio::test]
async fn consent_button_grants_consent_once() {
    let Some(stand) = Stand::start(910_100_002).await else {
        return;
    };
    users_repo::ensure_user(&stand.pool, 910_100_002)
        .await
        .expect("профиль");

    let toast = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("answerCallbackQuery"))
            .body_includes("Согласие получено");
        then.status(200).json_body(ok_body());
    });
    let welcome = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("sendMessage"))
            .body_includes("Согласие получено")
            .body_includes(MINI_APP);
        then.status(200).json_body(ok_body());
    });
    let again = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("sendMessage"))
            .body_includes("Мы уже знакомы");
        then.status(200).json_body(ok_body());
    });

    stand
        .feed(callback_update(2, 910_100_002, CONSENT_ACCEPT, 100))
        .await;

    assert_eq!(toast.calls(), 1, "на нажатие отвечаем плашкой");
    assert_eq!(welcome.calls(), 1, "приветствие отправлено");
    let (consent_at, _, _) = stand.profile().await.expect("профиль");
    let granted = consent_at.expect("согласие записано в БД");

    // Повторное нажатие (кнопка из старого сообщения) дату не сдвигает.
    stand
        .feed(callback_update(3, 910_100_002, CONSENT_ACCEPT, 100))
        .await;
    let (consent_again, _, _) = stand.profile().await.expect("профиль");
    assert_eq!(
        consent_again.expect("согласие осталось"),
        granted,
        "согласие выдаётся один раз: история не переписывается"
    );
    assert_eq!(toast.calls(), 2, "на повторное нажатие тоже отвечаем");
    assert_eq!(
        again.calls(),
        1,
        "повторное нажатие — это вежливый ответ, а не новая выдача согласия"
    );
}

/// `/tasks` показывает пять ближайших по сроку и не показывает шестую.
#[tokio::test]
async fn tasks_command_shows_five_nearest() {
    let Some(stand) = Stand::start(910_100_003).await else {
        return;
    };
    let user_id = stand.consented_user().await;
    for index in 1..=7 {
        stand
            .task(
                user_id,
                &format!("Задача T{index}"),
                TaskStatus::Todo,
                Some(index),
            )
            .await;
    }

    let first_five = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("sendMessage"))
            .body_includes("Задача T1")
            .body_includes("Задача T5")
            .body_includes("tk:d:");
        then.status(200).json_body(ok_body());
    });
    let sixth = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("sendMessage"))
            .body_includes("Задача T6");
        then.status(200).json_body(ok_body());
    });

    stand.feed(message_update(4, 910_100_003, "/tasks")).await;

    assert_eq!(first_five.calls(), 1, "список задач отправлен");
    assert_eq!(
        sixth.calls(),
        0,
        "шестая задача в сообщении не упоминается: список — пять ближайших"
    );
}

/// Смена статуса кнопкой: статус в БД меняется, сообщение правится на месте.
#[tokio::test]
async fn status_button_changes_the_task() {
    let Some(stand) = Stand::start(910_100_004).await else {
        return;
    };
    let user_id = stand.consented_user().await;
    let task_id = stand
        .task(user_id, "Позвонить в банк", TaskStatus::Todo, None)
        .await;

    let toast = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("answerCallbackQuery"))
            .body_includes("Статус: в работе");
        then.status(200).json_body(ok_body());
    });
    let edited = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("editMessageText"))
            .body_includes("🚧")
            .body_includes("Позвонить в банк");
        then.status(200).json_body(ok_body());
    });

    let data = CallbackAction::TaskStatus {
        task_id,
        status: TaskStatus::Doing,
    }
    .encode();
    stand
        .feed(callback_update(5, 910_100_004, &data, 500))
        .await;

    assert_eq!(toast.calls(), 1, "нажатие подтверждено");
    assert_eq!(edited.calls(), 1, "список перерисован на месте");
    assert_eq!(
        stand.status_of(task_id).await.as_deref(),
        Some("doing"),
        "статус изменён в БД"
    );
}

/// Чужая задача в `callback_data` (ТЗ §12): отказ, БД не тронута, сообщение не правится.
#[tokio::test]
async fn foreign_task_id_in_callback_is_refused() {
    let Some(stand) = Stand::start(910_100_005).await else {
        return;
    };
    stand.consented_user().await;

    // Второй пользователь и его задача — «чужая» для нашего.
    let victim_tg_id = 910_100_995;
    let victim = users_repo::ensure_user(&stand.pool, victim_tg_id)
        .await
        .expect("второй пользователь");
    users_repo::grant_consent(&stand.pool, victim_tg_id)
        .await
        .expect("согласие второго");
    let victim_task = stand
        .task(victim.id, "Чужая задача", TaskStatus::Todo, None)
        .await;

    let refusal = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("answerCallbackQuery"))
            .body_includes("Задача не найдена");
        then.status(200).json_body(ok_body());
    });
    let leaked = stand.server.mock(|when, then| {
        when.method(POST).path(path("editMessageText"));
        then.status(200).json_body(ok_body());
    });

    for (update_id, action) in [
        (
            6,
            CallbackAction::TaskStatus {
                task_id: victim_task,
                status: TaskStatus::Doing,
            },
        ),
        (
            7,
            CallbackAction::TaskDelete {
                task_id: victim_task,
            },
        ),
    ] {
        stand
            .feed(callback_update(
                update_id,
                910_100_005,
                &action.encode(),
                500,
            ))
            .await;
    }

    assert_eq!(refusal.calls(), 2, "обе попытки получили отказ");
    assert_eq!(
        stand.status_of(victim_task).await.as_deref(),
        Some("todo"),
        "чужой статус не изменился"
    );
    assert!(
        stand.task_exists(victim_task).await,
        "чужая задача не удалена"
    );
    assert_eq!(
        leaked.calls(),
        0,
        "сообщение с чужим id не правится — никаких следов чужой задачи"
    );

    // Чистим за собой второй профиль.
    sqlx::query("DELETE FROM tasks WHERE user_id = $1")
        .bind(victim.id)
        .execute(&stand.pool)
        .await
        .expect("чистка чужой задачи");
    sqlx::query("DELETE FROM users WHERE tg_user_id = $1")
        .bind(victim_tg_id)
        .execute(&stand.pool)
        .await
        .expect("чистка второго пользователя");
}

/// Запрещённый переход статуса: отказ словами, БД не меняется.
#[tokio::test]
async fn forbidden_transition_is_refused_without_changes() {
    let Some(stand) = Stand::start(910_100_006).await else {
        return;
    };
    let user_id = stand.consented_user().await;
    let task_id = stand
        .task(user_id, "Задача в работе", TaskStatus::Doing, None)
        .await;

    let refusal = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("answerCallbackQuery"))
            .body_includes("Нельзя")
            .body_includes("в бэклоге");
        then.status(200).json_body(ok_body());
    });

    let data = CallbackAction::TaskStatus {
        task_id,
        status: TaskStatus::Backlog,
    }
    .encode();
    stand
        .feed(callback_update(8, 910_100_006, &data, 500))
        .await;

    assert_eq!(refusal.calls(), 1, "отказ объяснён словами");
    assert_eq!(
        stand.status_of(task_id).await.as_deref(),
        Some("doing"),
        "запрещённый переход не применён"
    );
}

/// Удаление кнопкой: строка исчезает, сообщение правится на список без задачи.
#[tokio::test]
async fn delete_button_removes_the_task() {
    let Some(stand) = Stand::start(910_100_007).await else {
        return;
    };
    let user_id = stand.consented_user().await;
    let task_id = stand
        .task(user_id, "Удалить меня", TaskStatus::Todo, None)
        .await;

    let toast = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("answerCallbackQuery"))
            .body_includes("Задача удалена");
        then.status(200).json_body(ok_body());
    });
    let edited = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("editMessageText"))
            .body_includes("Задач нет");
        then.status(200).json_body(ok_body());
    });

    let data = CallbackAction::TaskDelete { task_id }.encode();
    stand
        .feed(callback_update(9, 910_100_007, &data, 500))
        .await;

    assert_eq!(toast.calls(), 1, "удаление подтверждено");
    assert_eq!(edited.calls(), 1, "список перерисован без удалённой задачи");
    assert!(!stand.task_exists(task_id).await, "задача удалена из БД");
}

/// `/settings`: показать состояние и применить смещение из кнопки.
#[tokio::test]
async fn settings_shows_state_and_applies_offset() {
    let Some(stand) = Stand::start(910_100_008).await else {
        return;
    };
    stand.consented_user().await;

    let shown = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("sendMessage"))
            .body_includes("Напоминания")
            .body_includes("за 1 час")
            .body_includes("st:o:15");
        then.status(200).json_body(ok_body());
    });

    stand
        .feed(message_update(10, 910_100_008, "/settings"))
        .await;
    assert_eq!(shown.calls(), 1, "состояние настроек отправлено");

    let toast = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("answerCallbackQuery"))
            .body_includes("Напомню за 2 часа");
        then.status(200).json_body(ok_body());
    });
    let edited = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("editMessageText"))
            .body_includes("за 2 часа")
            .body_includes("• 2 часа");
        then.status(200).json_body(ok_body());
    });

    let data = CallbackAction::SettingsOffset { minutes: 120 }.encode();
    stand
        .feed(callback_update(11, 910_100_008, &data, 500))
        .await;

    assert_eq!(toast.calls(), 1, "смена смещения подтверждена");
    assert_eq!(edited.calls(), 1, "сообщение настроек обновлено на месте");
    let (_, offset, _) = stand.profile().await.expect("профиль");
    assert_eq!(offset, 120, "смещение сохранено в БД");
}

/// Апдейт до согласия: данные не читаются, бот просит согласие.
#[tokio::test]
async fn commands_before_consent_ask_for_consent() {
    let Some(stand) = Stand::start(910_100_009).await else {
        return;
    };
    users_repo::ensure_user(&stand.pool, 910_100_009)
        .await
        .expect("профиль без согласия");

    let ask = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("sendMessage"))
            .body_includes("согласие на обработку данных");
        then.status(200).json_body(ok_body());
    });
    let pressed = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("answerCallbackQuery"))
            .body_includes("Сначала нужно согласие");
        then.status(200).json_body(ok_body());
    });
    let data_leak = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("sendMessage"))
            .body_includes("Ближайшие задачи");
        then.status(200).json_body(ok_body());
    });

    stand.feed(message_update(12, 910_100_009, "/tasks")).await;
    stand
        .feed(callback_update(
            13,
            910_100_009,
            &CallbackAction::TaskList.encode(),
            500,
        ))
        .await;

    assert_eq!(ask.calls(), 2, "и команда, и кнопка просят согласие");
    assert_eq!(pressed.calls(), 1, "на нажатие кнопки тоже отвечаем");
    assert_eq!(data_leak.calls(), 0, "без согласия данные не показываются");
}

/// `/calendar`: без подключения — подсказка, с подключением — провайдер и папка.
#[tokio::test]
async fn calendar_reports_connection_state() {
    let Some(stand) = Stand::start(910_100_010).await else {
        return;
    };
    let user_id = stand.consented_user().await;

    let disconnected = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("sendMessage"))
            .body_includes("не подключён")
            .body_includes(MINI_APP);
        then.status(200).json_body(ok_body());
    });

    stand
        .feed(message_update(14, 910_100_010, "/calendar"))
        .await;
    assert_eq!(disconnected.calls(), 1, "статус «не подключён» отправлен");

    sqlx::query(
        "INSERT INTO calendar_connections (user_id, provider, config, folder, active) \
         VALUES ($1, 'google', '{}'::jsonb, 'testuser@example.com', TRUE)",
    )
    .bind(user_id)
    .execute(&stand.pool)
    .await
    .expect("подключение календаря");

    let connected = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("sendMessage"))
            .body_includes("подключён")
            .body_includes("Google Календарь")
            .body_includes("testuser@example.com");
        then.status(200).json_body(ok_body());
    });

    stand
        .feed(message_update(15, 910_100_010, "/calendar"))
        .await;
    assert_eq!(connected.calls(), 1, "статус подключения отправлен");

    sqlx::query("DELETE FROM calendar_connections WHERE user_id = $1")
        .bind(user_id)
        .execute(&stand.pool)
        .await
        .expect("чистка подключения");
}

/// Мусор на входе: неизвестная команда, битый `callback_data`, сообщение без
/// текста, апдейт без полей — ответ есть, падений нет.
#[tokio::test]
async fn garbage_input_is_answered_without_panics() {
    let Some(stand) = Stand::start(910_100_011).await else {
        return;
    };
    stand.consented_user().await;

    let unknown_command = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("sendMessage"))
            .body_includes("не знаю")
            .body_includes("/help");
        then.status(200).json_body(ok_body());
    });
    let no_text = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("sendMessage"))
            .body_includes("не разбираю")
            .body_includes("/voice");
        then.status(200).json_body(ok_body());
    });
    let bad_button = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("answerCallbackQuery"))
            .body_includes("устарела");
        then.status(200).json_body(ok_body());
    });

    stand
        .feed(message_update(16, 910_100_011, "/неттакой"))
        .await;
    stand.feed(sticker_update(17, 910_100_011)).await;
    stand
        .feed(callback_update(18, 910_100_011, "мусор:без:формата", 500))
        .await;
    stand
        .feed(callback_update(19, 910_100_011, "tk:s:не-uuid:todo", 500))
        .await;
    // Апдейт, который teloxide не разбирает: ни ответа, ни падения.
    stand.feed(parse_update(json!({ "update_id": 20 }))).await;

    assert_eq!(
        unknown_command.calls(),
        1,
        "неизвестная команда — подсказка"
    );
    assert_eq!(no_text.calls(), 1, "сообщение без текста — подсказка");
    assert_eq!(
        bad_button.calls(),
        2,
        "на битый callback_data отвечаем, но ничего не делаем"
    );
}

/// `/help` и `/voice` отвечают и доступны до согласия (они ничего не читают).
#[tokio::test]
async fn help_and_voice_work_without_consent() {
    let Some(stand) = Stand::start(910_100_012).await else {
        return;
    };

    let help = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("sendMessage"))
            .body_includes("/tasks")
            .body_includes("/calendar")
            .body_includes("/voice");
        then.status(200).json_body(ok_body());
    });
    let voice = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("sendMessage"))
            .body_includes("Голосовые")
            .body_includes(MINI_APP);
        then.status(200).json_body(ok_body());
    });

    stand.feed(message_update(21, 910_100_012, "/help")).await;
    stand.feed(message_update(22, 910_100_012, "/voice")).await;

    assert_eq!(help.calls(), 1, "/help отправлен без согласия");
    assert_eq!(voice.calls(), 1, "/voice отправлен без согласия");
}

/// `/start pwa_<request_id>` (0.6.0-1, ТЗ §3.5): валидный deep-link доходит до
/// `cmd_start_pwa` — бот присылает код и кнопки «Войти»/«Отмена», а не
/// «Некорректная ссылка» (регресс двойного `strip_prefix("pwa_")`).
#[tokio::test]
async fn start_pwa_deep_link_shows_code() {
    let Some(stand) = Stand::start(910_100_090).await else {
        return;
    };
    let request_id = Uuid::new_v4();
    let code = format!("{:06}", 100_000 + (request_id.as_u128() % 900_000));
    sqlx::query(
        "INSERT INTO pwa_login_requests (id, code, status, expires_at, device_name) \
         VALUES ($1, $2, 'pending', now() + interval '10 minutes', 'iPhone · Safari')",
    )
    .bind(request_id)
    .bind(&code)
    .execute(&stand.pool)
    .await
    .expect("вставка pwa_login_requests");

    let show = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("sendMessage"))
            .body_includes(&code)
            .body_includes("pwa:ok:")
            .body_includes("pwa:no:");
        then.status(200).json_body(ok_body());
    });
    let bad = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("sendMessage"))
            .body_includes("Некорректная ссылка");
        then.status(200).json_body(ok_body());
    });

    stand
        .feed(message_update(
            1,
            910_100_090,
            &format!("/start pwa_{request_id}"),
        ))
        .await;

    assert_eq!(show.calls(), 1, "сообщение с кодом отправлено");
    assert_eq!(
        bad.calls(),
        0,
        "валидный deep-link не должен считаться некорректным"
    );

    let _ = sqlx::query("DELETE FROM pwa_login_requests WHERE id = $1")
        .bind(request_id)
        .execute(&stand.pool)
        .await;
}
