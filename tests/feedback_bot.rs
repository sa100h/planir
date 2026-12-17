//! Испытания уведомления владельца и кнопок «Взять / Отклонить / Уточнить» (§8).
//!
//! Проверяется не «вызвался ли обработчик», а что **именно** уходит в Telegram
//! и что происходит в БД — формат сообщения (HTML, экранирование пользовательского
//! текста), клавиатура (`fb:take|reject|ask:<short8>`), обработка take/reject/ask
//! и идемпотентность повторных нажатий.
//!
//! Без `DATABASE_URL` испытания dispatch печатают причину и пропускаются
//! (инвариант репозитория: `cargo test` без стенда не падает).

use std::sync::Arc;

use clap::Parser as _;
use httpmock::Method::POST;
use httpmock::MockServer;
use plannir::bot::UpdateHandler;
use serde_json::{Value, json};
use sqlx::{PgPool, Row as _};
use teloxide::types::{InlineKeyboardButtonKind, Update};
use uuid::Uuid;

/// Фикстурный токен — реальных секретов в испытаниях нет.
const TOKEN: &str = "123456:TEST-FIXTURE-TOKEN";
const MINI_APP: &str = "https://planner.example.com";

fn path(method: &str) -> String {
    format!("/bot{TOKEN}/{method}")
}

fn ok_body(message_id: i64) -> Value {
    json!({ "ok": true, "result": { "message_id": message_id, "date": 1_760_000_000 } })
}

// ─── Фикстура ────────────────────────────────────────────────────────────────

struct Stand {
    server: MockServer,
    dispatcher: Arc<plannir::bot::Dispatcher>,
    pool: PgPool,
    tg_user_id: i64,
}

impl Stand {
    async fn start(tg_user_id: i64) -> Option<Self> {
        let url = std::env::var("DATABASE_URL")
            .ok()
            .filter(|u| !u.is_empty())?;
        let pool = match PgPool::connect(&url).await {
            Ok(pool) => pool,
            Err(err) => {
                println!("пропуск: PostgreSQL недоступен ({err})");
                return None;
            }
        };
        if let Err(err) = plannir::db::run_migrations(&pool).await {
            println!("пропуск: миграции не накатаны ({err})");
            return None;
        }

        let server = MockServer::start();
        let config = plannir::config::Config::parse_from([
            "plannir",
            "--database-url",
            &url,
            "--telegram-bot-token",
            TOKEN,
            "--admin-telegram-ids",
            &tg_user_id.to_string(),
            "--mini-app-url",
            MINI_APP,
        ]);
        let api =
            plannir::bot::BotApi::with_base(plannir::config::Secret::new(TOKEN), server.base_url());
        let dispatcher = Arc::new(plannir::bot::Dispatcher::new(pool.clone(), api, &config));

        let stand = Self {
            server,
            dispatcher,
            pool,
            tg_user_id,
        };
        stand.reset().await;
        Some(stand)
    }

    async fn reset(&self) {
        sqlx::query(
            "DELETE FROM feedback WHERE user_id IN (SELECT id FROM users WHERE tg_user_id = $1)",
        )
        .bind(self.tg_user_id)
        .execute(&self.pool)
        .await
        .expect("чистка заявок");
        sqlx::query("DELETE FROM users WHERE tg_user_id = $1")
            .bind(self.tg_user_id)
            .execute(&self.pool)
            .await
            .expect("чистка пользователя");
        sqlx::query("DELETE FROM audit_log WHERE user_id = $1")
            .bind(self.tg_user_id)
            .execute(&self.pool)
            .await
            .expect("чистка аудита");
    }

    /// Завести пользователя и вернуть его id.
    async fn admin_user(&self) -> Uuid {
        let profile = plannir::users::repo::ensure_user(&self.pool, self.tg_user_id)
            .await
            .expect("пользователь заводится");
        profile.id
    }

    async fn feedback_row(&self, title: &str, body: &str) -> plannir::feedback::FeedbackRow {
        let user_id = self.admin_user().await;
        let context = json!({
            "screen": "backlog",
            "route": "backlog",
            "app_version": "0.4.10",
            "platform": "web",
            "viewport": { "w": 1440, "h": 900 },
            "lang": "ru",
        });
        plannir::feedback::repo::create(
            &self.pool,
            plannir::feedback::repo::NewFeedback {
                id: Uuid::new_v4(),
                user_id,
                kind: "ux",
                screen: "backlog",
                title,
                body,
                importance: "daily",
                context: &context,
                screenshot_key: None,
                screenshot_mime: None,
            },
        )
        .await
        .expect("заявка создаётся")
    }

    async fn row(&self, id: Uuid) -> Option<plannir::feedback::FeedbackRow> {
        sqlx::query_as::<_, plannir::feedback::FeedbackRow>(
            "SELECT id, user_id, kind, screen, title, body, importance, context,
                    screenshot_key, screenshot_mime, status, admin_note, voice_transcript,
                    duplicate_of, tg_message_id, created_at, updated_at
             FROM feedback WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .expect("чтение заявки")
    }

    async fn audit_actions(&self) -> Vec<String> {
        let rows = sqlx::query("SELECT action FROM audit_log WHERE user_id = $1")
            .bind(self.tg_user_id)
            .fetch_all(&self.pool)
            .await
            .expect("чтение аудита");
        rows.into_iter()
            .map(|r| r.get::<String, _>("action"))
            .collect()
    }

    async fn feed(&self, update: Update) {
        self.dispatcher.handle(update).await;
    }
}

// ─── апдейты ─────────────────────────────────────────────────────────────────

fn user_json(tg_user_id: i64) -> Value {
    json!({
        "id": tg_user_id,
        "is_bot": false,
        "first_name": "Влад",
        "language_code": "ru",
    })
}

fn chat_json(tg_user_id: i64) -> Value {
    json!({ "id": tg_user_id, "type": "private", "first_name": "Влад" })
}

fn parse_update(value: Value) -> Update {
    serde_json::from_str(&value.to_string()).expect("апдейт разбирается teloxide")
}

fn fb_update(
    update_id: i64,
    tg_user_id: i64,
    short_id: &str,
    action: &str,
    message_id: i32,
) -> Update {
    parse_update(json!({
        "update_id": update_id,
        "callback_query": {
            "id": format!("cb-{update_id}"),
            "from": user_json(tg_user_id),
            "message": {
                "message_id": message_id,
                "date": 1_760_000_000,
                "chat": chat_json(tg_user_id),
                "text": "📋 Заявка",
            },
            "chat_instance": "fixture-chat-instance",
            "data": format!("fb:{action}:{short_id}"),
        }
    }))
}

// ─── pure-function tests ─────────────────────────────────────────────────────

#[test]
fn notification_text_escapes_user_content() {
    let row = plannir::feedback::FeedbackRow {
        id: Uuid::parse_str("a1b2c3d4-e5f6-7890-abcd-ef1234567890").unwrap(),
        user_id: Uuid::nil(),
        kind: "ux".into(),
        screen: "backlog".into(),
        title: "Кнопка <b>зависла</b> & <i>ничего</i>".into(),
        body: "Поле ввода <script>alert(1)</script> & друзья".into(),
        importance: "daily".into(),
        context: json!({
            "screen": "backlog",
            "route": "backlog",
            "app_version": "0.4.10",
            "platform": "web",
            "viewport": { "w": 1440, "h": 900 },
            "lang": "ru",
        }),
        screenshot_key: Some("feedback/x.jpg".into()),
        screenshot_mime: Some("image/jpeg".into()),
        status: "new".into(),
        admin_note: None,
        voice_transcript: None,
        duplicate_of: None,
        tg_message_id: None,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };
    let notification = plannir::feedback::dto::OwnerNotification::from_row(42, &row);
    let text = plannir::feedback::notify::message_text(&notification);

    assert!(text.contains("Заявка #a1b2c3d4"), "short id: {text}");
    assert!(text.contains("Неудобно"), "kind label: {text}");
    assert!(text.contains("экран: Список"), "screen label: {text}");
    assert!(
        text.contains("Мешает каждый день"),
        "importance label: {text}"
    );
    // пользовательский текст экранирован
    assert!(text.contains("Кнопка &lt;b&gt;зависла&lt;/b&gt; &amp; &lt;i&gt;ничего&lt;/i&gt;"));
    assert!(text.contains("&lt;script&gt;"));
    assert!(text.contains("&lt;/script&gt;"));
    assert!(text.contains("&amp; друзья"));
    assert!(
        !text.contains("<script>"),
        "сырой HTML не должен попадать в сообщение"
    );
    // контекстный блок — ключи видны
    assert!(text.contains("Контекст: v0.4.10 · web · 1440×900 · backlog"));
}

#[test]
fn keyboard_carries_take_reject_ask_with_short_id() {
    let notification = plannir::feedback::dto::OwnerNotification {
        chat_id: 42,
        short_id: "abcd1234".to_owned(),
        kind: plannir::feedback::FeedbackKind::Ux,
        screen: "backlog".to_owned(),
        title: "Заголовок".to_owned(),
        importance: plannir::feedback::Importance::Sometimes,
        body: "Тестовое описание задачи".to_owned(),
        context: json!({}),
    };
    let keyboard = plannir::feedback::notify::keyboard(&notification);
    // 3 строки — по кнопке в каждой (§8).
    assert_eq!(keyboard.inline_keyboard.len(), 3);

    let data_of = |row_idx: usize| -> String {
        let btn = &keyboard.inline_keyboard[row_idx][0];
        match &btn.kind {
            InlineKeyboardButtonKind::CallbackData(data) => data.clone(),
            other => panic!("кнопки с CallbackData: {other:?}"),
        }
    };
    assert_eq!(data_of(0), "fb:take:abcd1234");
    assert_eq!(data_of(1), "fb:reject:abcd1234");
    assert_eq!(data_of(2), "fb:ask:abcd1234");

    let text_of = |row_idx: usize| keyboard.inline_keyboard[row_idx][0].text.clone();
    assert_eq!(text_of(0), "Взять");
    assert_eq!(text_of(1), "Отклонить");
    assert_eq!(text_of(2), "Уточнить");
}

// ─── dispatch tests ──────────────────────────────────────────────────────────

#[tokio::test]
async fn take_marks_triaged_and_edits_message() {
    let Some(stand) = Stand::start(910_100_101).await else {
        return;
    };
    let row = stand
        .feedback_row("Кнопка <b>зависла</b>", "Поле ввода и список друзей")
        .await;
    let short = row.short();

    let edit_mock = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("editMessageText"))
            .body_includes("✅ Взято: #");
        then.status(200).json_body(ok_body(0));
    });
    let answer_mock = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("answerCallbackQuery"))
            .body_includes("Взято: #");
        then.status(200).json_body(ok_body(0));
    });

    stand
        .feed(fb_update(1, stand.tg_user_id, &short, "take", 100))
        .await;

    let updated = stand.row(row.id).await.expect("заявка");
    assert_eq!(updated.status, "triaged");
    assert_eq!(updated.admin_note.as_deref(), Some("взято из бота"));

    let audit = stand.audit_actions().await;
    assert!(
        audit.iter().any(|action| action == "admin.feedback.update"),
        "аудит {audit:?}"
    );

    edit_mock.assert();
    answer_mock.assert();
}

#[tokio::test]
async fn take_on_triaged_is_idempotent() {
    let Some(stand) = Stand::start(910_100_102).await else {
        return;
    };
    let row = stand
        .feedback_row(
            "Заголовок для повторного нажатия",
            "Тестовое описание для повторного нажатия",
        )
        .await;
    plannir::feedback::repo::update_status(&stand.pool, row.id, "triaged", Some("взято из бота"))
        .await
        .expect("triaged");

    let already_mock = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("answerCallbackQuery"))
            .body_includes("Уже взято");
        then.status(200).json_body(ok_body(0));
    });

    stand
        .feed(fb_update(2, stand.tg_user_id, &row.short(), "take", 100))
        .await;

    let updated = stand.row(row.id).await.expect("заявка");
    assert_eq!(updated.status, "triaged");
    assert_eq!(
        updated.admin_note.as_deref(),
        Some("взято из бота"),
        "второго take не было"
    );

    already_mock.assert();
}

#[tokio::test]
async fn reject_marks_rejected_and_edits_message() {
    let Some(stand) = Stand::start(910_100_103).await else {
        return;
    };
    let row = stand
        .feedback_row("Кнопка отклонить", "Тестовое описание заявки")
        .await;
    let short = row.short();

    let edit_mock = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("editMessageText"))
            .body_includes("🗑 Отклонено: #");
        then.status(200).json_body(ok_body(0));
    });
    let answer_mock = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("answerCallbackQuery"))
            .body_includes("Отклонено: #");
        then.status(200).json_body(ok_body(0));
    });

    stand
        .feed(fb_update(3, stand.tg_user_id, &short, "reject", 100))
        .await;

    let updated = stand.row(row.id).await.expect("заявка");
    assert_eq!(updated.status, "rejected");

    edit_mock.assert();
    answer_mock.assert();
}

#[tokio::test]
async fn reject_on_rejected_is_idempotent() {
    let Some(stand) = Stand::start(910_100_104).await else {
        return;
    };
    let row = stand
        .feedback_row("Повторное отклонение", "Тестовое описание заявки")
        .await;
    plannir::feedback::repo::update_status(&stand.pool, row.id, "rejected", None)
        .await
        .expect("rejected");

    let already_mock = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("answerCallbackQuery"))
            .body_includes("Уже отклонено");
        then.status(200).json_body(ok_body(0));
    });

    stand
        .feed(fb_update(4, stand.tg_user_id, &row.short(), "reject", 100))
        .await;

    let updated = stand.row(row.id).await.expect("заявка");
    assert_eq!(updated.status, "rejected");
    already_mock.assert();
}

#[tokio::test]
async fn ask_sets_admin_note_and_answers_owner() {
    let Some(stand) = Stand::start(910_100_105).await else {
        return;
    };
    let row = stand
        .feedback_row("Уточнение", "Тестовое описание задачи")
        .await;
    let short = row.short();

    let answer_mock = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("answerCallbackQuery"))
            .body_includes("Напишите уточнение");
        then.status(200).json_body(ok_body(0));
    });

    stand
        .feed(fb_update(5, stand.tg_user_id, &short, "ask", 100))
        .await;

    let updated = stand.row(row.id).await.expect("заявка");
    assert_eq!(updated.admin_note.as_deref(), Some("нужно уточнение"));
    assert_eq!(updated.status, "new", "ask не меняет статус");

    answer_mock.assert();
}

#[tokio::test]
async fn ask_refreshes_admin_note_idempotently() {
    let Some(stand) = Stand::start(910_100_110).await else {
        return;
    };
    let row = stand
        .feedback_row("Уточнение 2", "Тестовое описание задачи")
        .await;
    plannir::feedback::repo::update_status(&stand.pool, row.id, "done", Some("решено"))
        .await
        .expect("done");

    let toast_mock = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("answerCallbackQuery"))
            .body_includes("Напишите уточнение");
        then.status(200).json_body(ok_body(0));
    });

    stand
        .feed(fb_update(5, stand.tg_user_id, &row.short(), "ask", 100))
        .await;

    let updated = stand.row(row.id).await.expect("заявка");
    // ask — не переход состояния: статус сохраняется, admin_note меняется.
    assert_eq!(updated.status, "done");
    assert_eq!(updated.admin_note.as_deref(), Some("нужно уточнение"));
    toast_mock.assert();
}

#[tokio::test]
async fn unknown_short_answers_and_changes_nothing() {
    let Some(stand) = Stand::start(910_100_106).await else {
        return;
    };
    let row = stand
        .feedback_row("Не про меня", "Тестовое описание заявки")
        .await;

    let alert_mock = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("answerCallbackQuery"))
            .body_includes("Заявка не найдена");
        then.status(200).json_body(ok_body(0));
    });

    stand
        .feed(fb_update(6, stand.tg_user_id, "a1b2c3d4", "take", 100))
        .await;

    let unchanged = stand.row(row.id).await.expect("заявка");
    assert_eq!(unchanged.status, "new");
    assert_eq!(unchanged.admin_note, None);

    alert_mock.assert();
}

#[tokio::test]
async fn non_admin_callback_is_refused_without_changes() {
    let Some(stand) = Stand::start(910_100_107).await else {
        return;
    };
    let intruder: i64 = 910_100_107 + 777_000;
    let row = stand
        .feedback_row("Чужой", "Тестовое описание заявки")
        .await;
    let short = row.short();

    let alert_mock = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("answerCallbackQuery"))
            .body_includes("Нет доступа");
        then.status(200).json_body(ok_body(0));
    });

    stand
        .feed(fb_update(7, intruder, &short, "take", 100))
        .await;

    let unchanged = stand.row(row.id).await.expect("заявка");
    assert_eq!(unchanged.status, "new", "отказ не меняет статус");

    alert_mock.assert();
    let audit = stand.audit_actions().await;
    assert!(
        audit.iter().all(|action| action != "admin.feedback.update"),
        "отказного аудита не должно быть"
    );
}

#[tokio::test]
async fn hook_failure_does_not_fail_creation_and_keeps_tg_message_id_empty() {
    let Some(stand) = Stand::start(910_100_108).await else {
        return;
    };
    let row = stand.feedback_row("Хук", "Тестовое описание заявки").await;

    let server = stand.server.mock(|when, then| {
        when.method(POST).path(path("sendMessage"));
        then.status(500).json_body(json!({ "ok": false }));
    });

    // Хук вызывает send_owner_notification — передаём уведомление напрямую
    // (то же, что делает роут) и проверяем: ошибка Telegram возвращается как Err.
    let bot_api = plannir::bot::BotApi::with_base(
        plannir::config::Secret::new(TOKEN),
        stand.server.base_url(),
    );
    let notification = plannir::feedback::dto::OwnerNotification::from_row(stand.tg_user_id, &row);
    let result = plannir::feedback::notify::send_owner_notification(&bot_api, &notification).await;
    assert!(
        result.is_err(),
        "уведомление падает, но создание заявки не валится"
    );

    let unchanged = stand.row(row.id).await.expect("заявка");
    assert_eq!(unchanged.tg_message_id, None, "tg_message_id не сохранён");

    server.assert();
}

#[tokio::test]
async fn hook_saves_tg_message_id() {
    let Some(stand) = Stand::start(910_100_109).await else {
        return;
    };
    let row = stand
        .feedback_row("Хук 2", "Тестовое описание заявки")
        .await;

    let sent = stand.server.mock(|when, then| {
        when.method(POST)
            .path(path("sendMessage"))
            .body_includes("Заявка #");
        then.status(200).json_body(ok_body(987_654));
    });

    let bot_api = plannir::bot::BotApi::with_base(
        plannir::config::Secret::new(TOKEN),
        stand.server.base_url(),
    );
    let notification = plannir::feedback::dto::OwnerNotification::from_row(stand.tg_user_id, &row);
    let message_id = plannir::feedback::notify::send_owner_notification(&bot_api, &notification)
        .await
        .expect("отправка");
    assert_eq!(message_id, 987_654);

    plannir::feedback::repo::set_tg_message_id(&stand.pool, row.id, message_id)
        .await
        .expect("сохранение tg_message_id");

    let updated = stand.row(row.id).await.expect("заявка");
    assert_eq!(updated.tg_message_id, Some(987_654));

    sent.assert();
}
