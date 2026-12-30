//! P4-T5 · сквозной прогон «голос → подтверждение → задача» (шаг 5 карты).
//!
//! Проверяется не «вызвался ли обработчик», а цепочка целиком: payload задачи
//! `voice.process` (тот самый, что пишет приёмник P4-T2) → аудио из хранилища →
//! STT (заглушка whisper-сервера) → извлечение полей (заглушка
//! `/chat/completions`) → строка `pending_confirms` → превью с кнопками в Bot
//! API → нажатие «✅ Создать» → задача в БД и, при активном подключении
//! календаря, задача `calendar.sync`.
//!
//! Отдельно закрываются отказы, ради которых карта и заведена:
//! * **повторное подтверждение** — второй задачи нет, ответ «уже создана»;
//! * **истёкшее подтверждение** (TTL 30 минут) — не подтверждается и удаляется;
//! * **чужая кнопка** — право по строке БД, а не по `callback_data`: отказ и
//!   ноль изменений в БД;
//! * **правка полей** — не больше двух повторных извлечений, дальше ручной ввод.
//!
//! Заглушки: Bot API, STT и LLM — `httpmock` на одном сервере (пути не
//! пересекаются); хранилище — [`InMemoryStore`]; БД — живой PostgreSQL.
//! Без `DATABASE_URL` испытания помечают причину и пропускаются: `cargo test`
//! без стенда обязан быть зелёным (инвариант репозитория). Redis для лимитов
//! отправки берётся заведомо недоступным: очередь документированно работает
//! fail-open, и проверяемое поведение — не лимиты, а содержимое отправки.

use std::error::Error;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use clap::Parser as _;
use httpmock::Method::POST;
use httpmock::{Mock, MockServer};
use plannir::auth::INIT_DATA_HEADER;
use plannir::auth::initdata::sign_fields;
use plannir::bot::handlers::callbacks::CallbackAction;
use plannir::bot::limits::SendLimits;
use plannir::bot::send::{SendConfig, SendQueue};
use plannir::bot::webhook::UpdateHandler;
use plannir::bot::{BotApi, Dispatcher};
use plannir::config::{Config, Secret};
use plannir::jobs::worker::JobHandler;
use plannir::shutdown::Shutdown;
use plannir::state::AppState;
use plannir::storage::{InMemoryStore, ObjectStore};
use plannir::users::repo as users_repo;
use plannir::voice::confirm::{self, VoiceProcessHandler};
use plannir::voice::intake::{self, AudioMeta};
use serde_json::{Value, json};
use sqlx::Row as _;
use sqlx::postgres::{PgPool, PgPoolOptions};
use teloxide::types::Update;
use tokio::net::TcpListener;
use uuid::Uuid;

/// Токен бота — фикстура-заглушка (настоящих секретов в испытаниях нет).
const TOKEN: &str = "123456:TEST-FIXTURE-TOKEN";

/// Байты «аудио»: содержимое для пайплайна не важно, важен путь до STT.
const AUDIO: &[u8] = b"OggS-fixture-voice";

/// Что «расслышал» STT по умолчанию.
const TRANSCRIPT: &str = "Напомни позвонить маме завтра в 6 вечера";

/// Срок в далёком будущем: испытание не должно зависеть от даты прогона.
const FUTURE_DUE: &str = "2030-01-01T10:00:00+00:00";

/// Адрес Redis, который заведомо не отвечает (лимиты — fail-open).
const DEAD_REDIS: &str = "redis://127.0.0.1:1";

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

/// Уникальный суффикс сценария (свои ключи у каждого прогона).
fn suffix() -> String {
    Uuid::new_v4().simple().to_string()
}

/// Фикстурные `tg_user_id` — положительные: teloxide отвергает отрицательные
/// идентификаторы пользователя в апдейтах, а нам нужен разбор настоящего пути
/// webhook → диспетчер. У каждого испытания свой id, как в `bot_commands.rs`.
const USER_A: i64 = 910_500_001;
const USER_B: i64 = 910_500_002;
const USER_C: i64 = 910_500_003;
const USER_D: i64 = 910_500_004;
const USER_E: i64 = 910_500_005;
const USER_F: i64 = 910_500_006;
const USER_G: i64 = 910_500_007;
const USER_H: i64 = 910_500_008;
/// Второй пользователь для проверки чужой кнопки.
const STRANGER: i64 = 910_500_099;

/// Путь метода Bot API с фикстурным токеном.
fn bot_path(method: &str) -> String {
    format!("/bot{TOKEN}/{method}")
}

/// Успешный ответ Bot API.
fn ok_body() -> Value {
    json!({ "ok": true, "result": true })
}

/// Ответ на нажатие без текста плашки: `show_alert:false` и нет поля `text`.
fn is_textless_answer(request: &httpmock::prelude::HttpMockRequest) -> bool {
    let body = request.body().to_vec();
    let body = String::from_utf8_lossy(&body);
    body.contains("\"show_alert\":false") && !body.contains("\"text\"")
}

/// Ответ STT-заглушки в контракте whisper-сервера.
fn stt_body(text: &str) -> Value {
    json!({ "text": text })
}

/// Ответ LLM-заглушки: `content` — строка с JSON-объектом полей задачи.
fn llm_body(title: &str) -> Value {
    let content = json!({
        "title": title,
        "due_at": FUTURE_DUE,
        "priority": 2,
        "tags": ["дом"],
        "confidence": 0.9,
    })
    .to_string();
    json!({ "choices": [{ "message": { "content": content } }] })
}

/// Разобрать апдейт так же, как это делает webhook (через строку: teloxide
/// разбирает `Update` из заимствованных ключей карты).
fn parse_update(value: Value) -> Update {
    serde_json::from_str(&value.to_string()).expect("апдейт разбирается teloxide")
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
                "text": "🎤 Разобрал голосовое:",
            },
            "chat_instance": "fixture-chat-instance",
            "data": data,
        }
    }))
}

/// Стенд: заглушки (Bot API + STT + LLM), хранилище в памяти, диспетчер и
/// обработчик `voice.process` поверх живой БД.
struct Stand {
    server: MockServer,
    pool: PgPool,
    config: Config,
    store: Arc<InMemoryStore>,
    dispatcher: Arc<Dispatcher>,
    sender: Arc<SendQueue>,
    tg_user_id: i64,
    user_id: Uuid,
}

impl Stand {
    /// Поднять стенд для одного фикстурного пользователя.
    async fn start(tg_user_id: i64) -> Option<Self> {
        let pool = live_pool().await.ok()??;
        let server = MockServer::start();
        let base = server.base_url();
        let stt_base = format!("{base}/v1");
        let extract_base = format!("{base}/v1");
        let config = Config::parse_from([
            "plannir",
            "--database-url",
            &database_url(),
            "--telegram-bot-token",
            TOKEN,
            "--stt-base-url",
            &stt_base,
            "--stt-timeout-secs",
            "10",
            "--extract-provider",
            "llm",
            "--extract-base-url",
            &extract_base,
            "--extract-api-key",
            "fixture-extract-key",
            "--extract-model",
            "fixture-model",
            "--extract-timeout-secs",
            "10",
            "--redis-url",
            DEAD_REDIS,
        ]);

        let store = Arc::new(InMemoryStore::new());
        let api = BotApi::with_base(Secret::new(TOKEN), base.clone());
        let dispatcher = Arc::new(
            Dispatcher::new(pool.clone(), api, &config)
                .with_storage(Some(store.clone() as Arc<dyn ObjectStore>)),
        );
        let sender = Arc::new(SendQueue::new(
            BotApi::with_base(Secret::new(TOKEN), base),
            SendLimits::new(redis_client()),
            Shutdown::new(),
            SendConfig::default(),
        ));

        let stand = Self {
            server,
            pool,
            config,
            store,
            dispatcher,
            sender,
            tg_user_id,
            user_id: Uuid::nil(),
        };
        stand.reset().await;
        Some(stand)
    }

    /// Убрать следы прошлых прогонов этого фикстурного пользователя.
    async fn reset(&self) {
        sqlx::query(
            "DELETE FROM jobs WHERE payload->>'user_id' IN \
             (SELECT id::text FROM users WHERE tg_user_id = $1)",
        )
        .bind(self.tg_user_id)
        .execute(&self.pool)
        .await
        .expect("чистка задач очереди");
        sqlx::query("DELETE FROM pending_confirms WHERE tg_user_id = $1")
            .bind(self.tg_user_id)
            .execute(&self.pool)
            .await
            .expect("чистка подтверждений");
        sqlx::query("DELETE FROM voice_uploads WHERE tg_user_id = $1")
            .bind(self.tg_user_id)
            .execute(&self.pool)
            .await
            .expect("чистка загрузок");
        sqlx::query(
            "DELETE FROM calendar_connections \
             WHERE user_id IN (SELECT id FROM users WHERE tg_user_id = $1)",
        )
        .bind(self.tg_user_id)
        .execute(&self.pool)
        .await
        .expect("чистка подключений календаря");
        sqlx::query(
            "DELETE FROM tasks WHERE user_id IN (SELECT id FROM users WHERE tg_user_id = $1)",
        )
        .bind(self.tg_user_id)
        .execute(&self.pool)
        .await
        .expect("чистка задач");
    }

    /// Завести пользователя и выдать согласие: без согласия подтверждать нельзя.
    async fn consented_user(&mut self) -> Uuid {
        let profile = users_repo::ensure_user(&self.pool, self.tg_user_id)
            .await
            .expect("пользователь заводится");
        users_repo::grant_consent(&self.pool, self.tg_user_id)
            .await
            .expect("согласие выдаётся");
        self.user_id = profile.id;
        profile.id
    }

    /// Прогнать апдейт через тот же конвейер, что и webhook.
    async fn feed(&self, update: Update) {
        self.dispatcher.handle(update).await;
    }

    /// Заглушка STT: `POST {base}/v1/audio/transcriptions`.
    fn stt_mock(&self, text: &str) -> Mock<'_> {
        self.server.mock(|when, then| {
            when.method(POST).path("/v1/audio/transcriptions");
            then.status(200).json_body(stt_body(text));
        })
    }

    /// Заглушка LLM для конкретной формулировки (моки различаются фразой —
    /// httpmock берёт первый подошедший, поэтому признаки не должны пересекаться).
    fn llm_mock(&self, phrase: &str, title: &str) -> Mock<'_> {
        self.server.mock(|when, then| {
            when.method(POST)
                .path("/v1/chat/completions")
                .body_includes(phrase);
            then.status(200).json_body(llm_body(title));
        })
    }

    /// Подтверждение нажатия **без текста** плашки: Bot API обязана ответить и
    /// на успешное действие, иначе заглушка вернёт 404 и действие оборвётся.
    /// Матчер строгий (`show_alert:false` и нет `text`): ответы с текстом
    /// проверяются своими моками, и перехватывать их этот мок не должен.
    fn quiet_answer_mock(&self) -> Mock<'_> {
        self.server.mock(|when, then| {
            when.method(POST)
                .path(bot_path("answerCallbackQuery"))
                .is_true(is_textless_answer);
            then.status(200).json_body(ok_body());
        })
    }

    /// Заглушка `sendMessage` с ожидаемым фрагментом текста.
    fn send_mock(&self, fragment: &str) -> Mock<'_> {
        self.server.mock(|when, then| {
            when.method(POST)
                .path(bot_path("sendMessage"))
                .body_includes(fragment);
            then.status(200).json_body(ok_body());
        })
    }

    /// Заглушка `answerCallbackQuery` с ожидаемым текстом плашки.
    fn answer_mock(&self, fragment: &str) -> Mock<'_> {
        self.server.mock(|when, then| {
            when.method(POST)
                .path(bot_path("answerCallbackQuery"))
                .body_includes(fragment);
            then.status(200).json_body(ok_body());
        })
    }

    /// Заглушка `editMessageText` с ожидаемым фрагментом текста.
    fn edit_mock(&self, fragment: &str) -> Mock<'_> {
        self.server.mock(|when, then| {
            when.method(POST)
                .path(bot_path("editMessageText"))
                .body_includes(fragment);
            then.status(200).json_body(ok_body());
        })
    }

    /// Завести загрузку голосового так, как это делает приёмник P4-T2:
    /// объект в приватном хранилище, строка `voice_uploads`, задача в очереди.
    async fn accept_voice_with_source(&self, source: intake::VoiceSource) -> (String, Uuid) {
        let unique = format!("test-voice-{}-{}", source.as_str(), suffix());
        let meta = AudioMeta {
            file_id: format!("file-{unique}"),
            file_unique_id: unique.clone(),
            size_bytes: AUDIO.len() as u64,
            duration_secs: 3,
            mime_type: Some("audio/ogg".to_owned()),
            file_name: None,
        };
        let accepted = intake::accept_bytes(
            &self.pool,
            self.store.as_ref(),
            self.user_id,
            self.tg_user_id,
            &meta,
            source,
            AUDIO.to_vec(),
        )
        .await
        .expect("аудио принято");
        (unique, accepted.id)
    }

    /// Загрузка «из Telegram» (source='bot', поведение по умолчанию).
    async fn accept_voice(&self) -> (String, Uuid) {
        self.accept_voice_with_source(intake::VoiceSource::Bot)
            .await
    }

    /// Загрузка «из Mini App / плана» (source='miniapp'): превью в Telegram не шлётся.
    async fn accept_voice_miniapp(&self) -> (String, Uuid) {
        self.accept_voice_with_source(intake::VoiceSource::MiniApp)
            .await
    }

    /// Payload задачи `voice.process` прямо из очереди — тот, что увидит воркер.
    async fn queued_payload(&self, job_id: &str) -> Value {
        sqlx::query_scalar("SELECT payload FROM jobs WHERE kind = 'voice.process' AND uidemp = $1")
            .bind(job_id)
            .fetch_one(&self.pool)
            .await
            .expect("задача разбора в очереди")
    }

    /// Разобрать голосовое тем же обработчиком, что и воркер `jobs`.
    async fn run_pipeline(&self, payload: Value) {
        let handler = VoiceProcessHandler::new(
            self.pool.clone(),
            self.config.clone(),
            Some(self.store.clone() as Arc<dyn ObjectStore>),
            Some(self.sender.clone()),
        );
        handler
            .handle(payload)
            .await
            .expect("голосовое разобрано без ошибок очереди");
    }

    /// Живое подтверждение пользователя: `(id, payload)`.
    async fn pending(&self, user_id: Uuid) -> Option<(Uuid, Value)> {
        sqlx::query(
            "SELECT id, payload FROM pending_confirms WHERE user_id = $1 \
             ORDER BY expires_at DESC LIMIT 1",
        )
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await
        .expect("чтение подтверждений")
        .map(|row| (row.get("id"), row.get("payload")))
    }

    /// Сколько подтверждений у пользователя (любых).
    async fn pending_count(&self, user_id: Uuid) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM pending_confirms WHERE user_id = $1")
            .bind(user_id)
            .fetch_one(&self.pool)
            .await
            .expect("счёт подтверждений")
    }

    /// Сколько задач у пользователя.
    async fn task_count(&self, user_id: Uuid) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM tasks WHERE user_id = $1")
            .bind(user_id)
            .fetch_one(&self.pool)
            .await
            .expect("счёт задач")
    }

    /// Задачи синхронизации календаря по конкретной задаче.
    async fn sync_count(&self, task_id: Uuid) -> i64 {
        sqlx::query_scalar(
            "SELECT count(*) FROM jobs WHERE kind = 'calendar.sync' \
             AND payload->>'task_id' = $1",
        )
        .bind(task_id.to_string())
        .fetch_one(&self.pool)
        .await
        .expect("счёт задач синхронизации")
    }

    /// Идентификатор единственной задачи пользователя.
    async fn only_task(&self, user_id: Uuid) -> Uuid {
        sqlx::query_scalar("SELECT id FROM tasks WHERE user_id = $1")
            .bind(user_id)
            .fetch_one(&self.pool)
            .await
            .expect("единственная задача пользователя")
    }

    /// Активное подключение календаря — условие постановки `calendar.sync`.
    async fn activate_calendar(&self, user_id: Uuid) {
        sqlx::query(
            "INSERT INTO calendar_connections (user_id, provider, config, folder, active) \
             VALUES ($1, 'caldav', '{}'::jsonb, '/fixture', TRUE)",
        )
        .bind(user_id)
        .execute(&self.pool)
        .await
        .expect("подключение календаря");
    }

    /// Выключить подключения календаря (проверка ветки «без календаря»).
    async fn deactivate_calendar(&self, user_id: Uuid) {
        sqlx::query("UPDATE calendar_connections SET active = FALSE WHERE user_id = $1")
            .bind(user_id)
            .execute(&self.pool)
            .await
            .expect("выключение подключений");
    }
}

/// Клиент Redis на заведомо мёртвый адрес: лимиты отправки — fail-open.
fn redis_client() -> redis::Client {
    redis::Client::open(DEAD_REDIS).expect("адрес Redis разбирается")
}

// --- 1. Сквозной путь и идемпотентность подтверждения -----------------------

/// КАРТА t_0b96246f / #915e6e9c — РЕГРЕССИОННЫЙ ТЕСТ №1 (позитив): загрузка
/// «из плана» (source='miniapp') НЕ шлёт превью в Telegram. Превью-мок
/// поставлен, но вызовов быть не должно: если баг вернётся (чат-тип снова
/// хардкодится в 'private' и отправитель снова шлёт) — тест падает.
#[tokio::test]
async fn mini_app_upload_never_sends_telegram_preview() -> Result<(), Box<dyn Error>> {
    let Some(mut stand) = Stand::start(USER_A).await else {
        return Ok(());
    };
    let user_id = stand.consented_user().await;

    let _stt = stand.stt_mock(TRANSCRIPT);
    let _llm = stand.llm_mock(TRANSCRIPT, "Позвонить маме");
    // Мок «sendMessage» зарегистрирован, но ни одного вызова быть не должно.
    let send = stand.server.mock(|when, then| {
        when.method(POST).path(bot_path("sendMessage"));
        then.status(200).json_body(ok_body());
    });

    let (job_id, _upload_id) = stand.accept_voice_miniapp().await;
    let payload = stand.queued_payload(&job_id).await;
    stand.run_pipeline(payload).await;

    // Задача разобрана: подтверждение создано, но в Telegram ничего не ушло.
    let _pending = stand.pending(user_id).await.expect("подтверждение создано");
    assert_eq!(send.calls(), 0, "из Mini App превью в Telegram не шлётся");
    Ok(())
}

/// КАРТА t_0b96246f / #915e6e9c — РЕГРЕССИОННЫЙ ТЕСТ №2 (негатив): загрузка
/// «из Telegram» (source='bot', поведение по умолчанию) по-прежнему шлёт
/// превью в чат с ботом — старое поведение не потеряно.
#[tokio::test]
async fn bot_upload_still_sends_telegram_preview() -> Result<(), Box<dyn Error>> {
    let Some(mut stand) = Stand::start(USER_A).await else {
        return Ok(());
    };
    let user_id = stand.consented_user().await;

    let _stt = stand.stt_mock(TRANSCRIPT);
    let _llm = stand.llm_mock(TRANSCRIPT, "Позвонить маме");
    let send = stand.server.mock(|when, then| {
        when.method(POST).path(bot_path("sendMessage"));
        then.status(200).json_body(ok_body());
    });

    let (job_id, _upload_id) = stand.accept_voice().await;
    let payload = stand.queued_payload(&job_id).await;
    stand.run_pipeline(payload).await;

    assert_eq!(
        send.calls(),
        1,
        "из Telegram превью шлётся как раньше (один вызов sendMessage)"
    );
    assert!(
        stand.pending(user_id).await.is_some(),
        "подтверждение создано"
    );
    Ok(())
}

#[tokio::test]
async fn voice_pipeline_creates_task_on_confirm_and_never_twice() -> Result<(), Box<dyn Error>> {
    let Some(mut stand) = Stand::start(USER_A).await else {
        return Ok(());
    };
    let user_id = stand.consented_user().await;

    let stt = stand.stt_mock(TRANSCRIPT);
    let llm = stand.llm_mock(TRANSCRIPT, "Позвонить маме");
    // Превью уходит с клавиатурой подтверждения — сверяем и текст, и кнопки.
    let preview = stand.server.mock(|when, then| {
        when.method(POST)
            .path(bot_path("sendMessage"))
            .body_includes("Позвонить маме")
            .body_includes("cf:c:");
        then.status(200).json_body(ok_body());
    });

    let (job_id, _upload_id) = stand.accept_voice().await;
    let payload = stand.queued_payload(&job_id).await;
    stand.run_pipeline(payload.clone()).await;

    assert_eq!(stt.calls(), 1, "аудио ушло в STT один раз");
    assert_eq!(llm.calls(), 1, "фраза ушла в извлечение один раз");
    assert_eq!(preview.calls(), 1, "превью с кнопками отправлено");

    let (pending_id, fields) = stand.pending(user_id).await.expect("подтверждение создано");
    assert_eq!(fields["title"], "Позвонить маме");
    assert_eq!(
        fields["upload_id"], payload["upload_id"],
        "связь с загрузкой"
    );
    assert_eq!(
        stand.task_count(user_id).await,
        0,
        "до подтверждения задачи нет"
    );

    // Повтор задачи очереди (тот же payload) не должен плодить подтверждения.
    stand.run_pipeline(payload).await;
    assert_eq!(
        stand.pending_count(user_id).await,
        1,
        "повторный разбор не создаёт второе подтверждение"
    );

    // Подтверждение при активном календаре: задача + `calendar.sync`.
    stand.activate_calendar(user_id).await;
    let created = stand.edit_mock("✅ Задача создана");
    let quiet = stand.quiet_answer_mock();
    let answer = stand.answer_mock("Подтверждение устарело");
    stand
        .feed(callback_update(
            1,
            stand.tg_user_id,
            &CallbackAction::ConfirmCreate { pending_id }.encode(),
            500,
        ))
        .await;

    assert_eq!(
        stand.task_count(user_id).await,
        1,
        "задача создана один раз"
    );
    let task_id = stand.only_task(user_id).await;
    assert_eq!(
        stand.sync_count(task_id).await,
        1,
        "при активном календаре поставлена синхронизация"
    );
    assert_eq!(
        created.calls(),
        1,
        "сообщение с кнопками обновлено на «создана»"
    );
    assert_eq!(quiet.calls(), 1, "нажатие подтверждено без текста плашки");
    assert_eq!(answer.calls(), 0, "отказа быть не должно");

    // Повторное нажатие: та же задача, второго INSERT нет, ответ «уже создана».
    let already = stand.answer_mock("уже создана");
    stand
        .feed(callback_update(
            2,
            stand.tg_user_id,
            &CallbackAction::ConfirmCreate { pending_id }.encode(),
            501,
        ))
        .await;
    assert_eq!(
        stand.task_count(user_id).await,
        1,
        "повторное нажатие не создаёт вторую задачу"
    );
    assert_eq!(
        stand.sync_count(task_id).await,
        1,
        "повторное нажатие не ставит вторую синхронизацию"
    );
    assert_eq!(
        already.calls(),
        1,
        "на повтор отвечаем «задача уже создана»"
    );

    // Ветка «календарь не подключён»: задача создаётся, синхронизации нет.
    stand.deactivate_calendar(user_id).await;
    let (second_job, _) = stand.accept_voice().await;
    stand
        .run_pipeline(stand.queued_payload(&second_job).await)
        .await;
    let (second_pending, _) = stand.pending(user_id).await.expect("второе подтверждение");
    stand
        .feed(callback_update(
            11,
            stand.tg_user_id,
            &CallbackAction::ConfirmCreate {
                pending_id: second_pending,
            }
            .encode(),
            502,
        ))
        .await;
    assert_eq!(
        stand.task_count(user_id).await,
        2,
        "вторая голосовая задача тоже подтверждается"
    );
    let second_task: Uuid =
        sqlx::query_scalar("SELECT id FROM tasks WHERE user_id = $1 AND id <> $2")
            .bind(user_id)
            .bind(task_id)
            .fetch_one(&stand.pool)
            .await
            .expect("вторая задача в БД");
    assert_eq!(
        stand.sync_count(second_task).await,
        0,
        "без активного подключения календаря синхронизация не ставится"
    );
    Ok(())
}

// --- 2. Истёкшее подтверждение ---------------------------------------------

#[tokio::test]
async fn expired_confirmation_is_refused_and_removed() -> Result<(), Box<dyn Error>> {
    let Some(mut stand) = Stand::start(USER_B).await else {
        return Ok(());
    };
    let user_id = stand.consented_user().await;

    stand.stt_mock(TRANSCRIPT);
    stand.llm_mock(TRANSCRIPT, "Позвонить маме");
    let (job_id, _) = stand.accept_voice().await;
    stand
        .run_pipeline(stand.queued_payload(&job_id).await)
        .await;
    let (pending_id, _) = stand.pending(user_id).await.expect("подтверждение создано");

    // Сдвигаем срок в прошлое: подтверждать нельзя.
    sqlx::query(
        "UPDATE pending_confirms SET expires_at = now() - interval '1 minute' WHERE id = $1",
    )
    .bind(pending_id)
    .execute(&stand.pool)
    .await
    .expect("срок сдвинут");

    let expired = stand.answer_mock("Подтверждение устарело");
    stand
        .feed(callback_update(
            3,
            stand.tg_user_id,
            &CallbackAction::ConfirmCreate { pending_id }.encode(),
            502,
        ))
        .await;

    assert_eq!(expired.calls(), 1, "истёкшее подтверждение — явный отказ");
    assert_eq!(stand.task_count(user_id).await, 0, "задача не создана");
    assert_eq!(
        stand.pending_count(user_id).await,
        0,
        "истёкшая строка удалена слоем подтверждений"
    );
    Ok(())
}

// --- 3. Чужая кнопка: право по БД, а не по callback_data --------------------

#[tokio::test]
async fn foreign_confirmation_is_refused_without_changes() -> Result<(), Box<dyn Error>> {
    let Some(mut stand) = Stand::start(USER_C).await else {
        return Ok(());
    };
    let owner_id = stand.consented_user().await;
    stand.stt_mock(TRANSCRIPT);
    stand.llm_mock(TRANSCRIPT, "Позвонить маме");
    let (job_id, _) = stand.accept_voice().await;
    stand
        .run_pipeline(stand.queued_payload(&job_id).await)
        .await;
    let (pending_id, _) = stand
        .pending(owner_id)
        .await
        .expect("подтверждение создано");

    // Второй пользователь: согласие есть, права на чужое подтверждение — нет.
    let stranger_uid = STRANGER;
    let stranger = users_repo::ensure_user(&stand.pool, stranger_uid)
        .await
        .expect("второй пользователь");
    users_repo::grant_consent(&stand.pool, stranger_uid)
        .await
        .expect("согласие второго пользователя");

    let refused = stand.answer_mock("Подтверждение не найдено");
    let update = callback_update(
        4,
        stranger_uid,
        &CallbackAction::ConfirmCreate { pending_id }.encode(),
        503,
    );
    stand.feed(update).await;

    assert_eq!(refused.calls(), 1, "чужое подтверждение — отказ");
    assert_eq!(
        stand.pending_count(owner_id).await,
        1,
        "чужая строка не тронута"
    );
    assert_eq!(
        stand.task_count(owner_id).await,
        0,
        "у владельца задача не появилась"
    );
    assert_eq!(
        stand.task_count(stranger.id).await,
        0,
        "у нажавшего задача не появилась"
    );
    Ok(())
}

// --- 4. Правка полей: не больше двух повторных извлечений -------------------

#[tokio::test]
async fn edit_is_limited_to_two_extractions() -> Result<(), Box<dyn Error>> {
    let Some(mut stand) = Stand::start(USER_D).await else {
        return Ok(());
    };
    let user_id = stand.consented_user().await;

    stand.stt_mock(TRANSCRIPT);
    let first_llm = stand.llm_mock(TRANSCRIPT, "Позвонить маме");
    let (job_id, _) = stand.accept_voice().await;
    stand
        .run_pipeline(stand.queued_payload(&job_id).await)
        .await;
    let (pending_id, _) = stand.pending(user_id).await.expect("подтверждение создано");

    let prompt = stand.send_mock("Пришлите новую формулировку");
    stand.quiet_answer_mock();
    let reworked_first = stand.send_mock("Правка 1 из 2");
    stand
        .feed(callback_update(
            5,
            stand.tg_user_id,
            &CallbackAction::ConfirmEdit { pending_id }.encode(),
            504,
        ))
        .await;
    assert_eq!(prompt.calls(), 1, "«Изменить» просит новую формулировку");

    // Правка 1: следующее текстовое сообщение — новая формулировка.
    let second_llm = stand.llm_mock("позвонить папе", "Позвонить папе");
    stand
        .feed(message_update(6, stand.tg_user_id, "позвонить папе завтра"))
        .await;
    let (_, fields) = stand
        .pending(user_id)
        .await
        .expect("подтверждение на месте");
    assert_eq!(fields["title"], "Позвонить папе", "поля пересобраны");
    assert_eq!(fields["edit_attempts"], 1, "потрачена одна попытка");
    assert_eq!(second_llm.calls(), 1);

    // Правка 2 — последняя разрешённая.
    let reworked_second = stand.send_mock("Правка 2 из 2");
    stand
        .feed(callback_update(
            7,
            stand.tg_user_id,
            &CallbackAction::ConfirmEdit { pending_id }.encode(),
            505,
        ))
        .await;
    let third_llm = stand.llm_mock("позвонить бабушке", "Позвонить бабушке");
    stand
        .feed(message_update(
            8,
            stand.tg_user_id,
            "позвонить бабушке в среду",
        ))
        .await;
    let (_, fields) = stand
        .pending(user_id)
        .await
        .expect("подтверждение на месте");
    assert_eq!(fields["title"], "Позвонить бабушке");
    assert_eq!(fields["edit_attempts"], 2, "вторая попытка потрачена");
    assert_eq!(third_llm.calls(), 1);

    // Третья правка запрещена: дальше — ручной ввод.
    let limit = stand.answer_mock("Больше править не могу");
    stand
        .feed(callback_update(
            9,
            stand.tg_user_id,
            &CallbackAction::ConfirmEdit { pending_id }.encode(),
            506,
        ))
        .await;
    assert_eq!(
        reworked_first.calls(),
        1,
        "превью после первой правки отправлено"
    );
    assert_eq!(
        reworked_second.calls(),
        1,
        "превью после второй правки отправлено"
    );
    assert_eq!(limit.calls(), 1, "лимит повторных извлечений объявлен");
    assert_eq!(first_llm.calls(), 1, "лишних обращений к модели не было");
    assert_eq!(
        stand.task_count(user_id).await,
        0,
        "правки задачу не создают"
    );
    Ok(())
}

// --- 5. Отмена: задача не создаётся ----------------------------------------

#[tokio::test]
async fn cancel_deletes_confirmation_without_task() -> Result<(), Box<dyn Error>> {
    let Some(mut stand) = Stand::start(USER_E).await else {
        return Ok(());
    };
    let user_id = stand.consented_user().await;
    stand.stt_mock(TRANSCRIPT);
    stand.llm_mock(TRANSCRIPT, "Позвонить маме");
    let (job_id, _) = stand.accept_voice().await;
    stand
        .run_pipeline(stand.queued_payload(&job_id).await)
        .await;
    let (pending_id, _) = stand.pending(user_id).await.expect("подтверждение создано");

    let toast = stand.answer_mock("Отменено");
    let cancelled = stand.edit_mock("Отменено");
    stand
        .feed(callback_update(
            10,
            stand.tg_user_id,
            &CallbackAction::ConfirmCancel { pending_id }.encode(),
            507,
        ))
        .await;

    assert_eq!(toast.calls(), 1, "отмена подтверждается плашкой");
    assert_eq!(
        cancelled.calls(),
        1,
        "сообщение с кнопками заменено на «отменено»"
    );
    assert_eq!(stand.pending_count(user_id).await, 0, "строка удалена");
    assert_eq!(stand.task_count(user_id).await, 0, "задача не создана");
    Ok(())
}

// --- 6. Эндпоинты Mini App: состояние, подтверждение, правка ----------------

/// Стенд HTTP-испытания: роутер приложения на эфемерном порту.
struct HttpStand {
    addr: SocketAddr,
}

impl HttpStand {
    /// Поднять роутер поверх живой БД и заглушки хранилища.
    async fn start(
        pool: PgPool,
        config: Config,
        store: Arc<InMemoryStore>,
    ) -> Result<Self, Box<dyn Error>> {
        let state = AppState::new(config, pool, redis_client())
            .with_storage(Some(store as Arc<dyn ObjectStore>));
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        tokio::spawn(async move {
            if let Err(err) = axum::serve(listener, plannir::http::router(state)).await {
                eprintln!("сервер остановлен: {err}");
            }
        });
        Ok(Self { addr })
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

    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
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

#[tokio::test]
async fn mini_app_reports_state_and_confirms_idempotently() -> Result<(), Box<dyn Error>> {
    let Some(mut stand) = Stand::start(USER_F).await else {
        return Ok(());
    };
    let user_id = stand.consented_user().await;
    stand.activate_calendar(user_id).await;
    stand.stt_mock(TRANSCRIPT);
    stand.llm_mock(TRANSCRIPT, "Позвонить маме");

    let (job_id, upload_id) = stand.accept_voice().await;
    stand
        .run_pipeline(stand.queued_payload(&job_id).await)
        .await;
    let (pending_id, _) = stand.pending(user_id).await.expect("подтверждение создано");

    let http = HttpStand::start(
        stand.pool.clone(),
        stand.config.clone(),
        stand.store.clone(),
    )
    .await?;
    let init_data = http.init_data(stand.tg_user_id)?;
    let client = reqwest::Client::new();

    // Состояние разбора: задачи в очереди — done, подтверждение живое.
    let state: Value = client
        .get(http.url(&format!("/api/v1/voice/jobs/{job_id}")))
        .header(INIT_DATA_HEADER, &init_data)
        .send()
        .await?
        .json()
        .await?;
    assert_eq!(
        state["status"], "pending",
        "разбор ещё не подтверждён: {state}"
    );
    assert_eq!(
        state["pendingId"].as_str(),
        Some(pending_id.to_string().as_str()),
        "Mini App видит живое подтверждение: {state}"
    );
    assert_eq!(state["fields"]["title"], "Позвонить маме");

    // Опрос тем же значением, что вернул `POST /api/v1/voice`: Mini App знает
    // только идентификатор строки `voice_uploads`, а не `file_unique_id`
    // (регресс, найденный живой проверкой карты P7-T3: 404 на свой же id).
    let by_id: Value = client
        .get(http.url(&format!("/api/v1/voice/jobs/{upload_id}")))
        .header(INIT_DATA_HEADER, &init_data)
        .send()
        .await?
        .json()
        .await?;
    assert_eq!(
        by_id["status"], "pending",
        "опрос по id загрузки из POST /voice: {by_id}"
    );
    assert_eq!(
        by_id["pendingId"].as_str(),
        Some(pending_id.to_string().as_str()),
        "то же подтверждение по id загрузки: {by_id}"
    );

    // Без авторизации — 401 до обращения к БД.
    let unauthorized = client
        .get(http.url(&format!("/api/v1/voice/jobs/{job_id}")))
        .send()
        .await?;
    assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);

    // Подтверждение: задача создаётся, синхронизация календаря ставится.
    let created: Value = client
        .post(http.url(&format!("/api/v1/confirmations/{pending_id}/confirm")))
        .header(INIT_DATA_HEADER, &init_data)
        .send()
        .await?
        .json()
        .await?;
    assert_eq!(created["created"], true, "{created}");
    assert_eq!(created["calendarSync"], true, "{created}");
    let task_id = stand.only_task(user_id).await;
    assert_eq!(created["taskId"], task_id.to_string());
    assert_eq!(stand.sync_count(task_id).await, 1);

    // Повтор — та же задача, второго INSERT нет.
    let again: Value = client
        .post(http.url(&format!("/api/v1/confirmations/{pending_id}/confirm")))
        .header(INIT_DATA_HEADER, &init_data)
        .send()
        .await?
        .json()
        .await?;
    assert_eq!(again["created"], false, "{again}");
    assert_eq!(again["taskId"], task_id.to_string());
    assert_eq!(
        stand.task_count(user_id).await,
        1,
        "вторая задача не создана"
    );

    // Правка полей: новое подтверждение пересобирается по новой фразе.
    let (second_job, _) = stand.accept_voice().await;
    stand
        .run_pipeline(stand.queued_payload(&second_job).await)
        .await;
    let (second_pending, _, _) = sqlx::query(
        "SELECT id, payload, expires_at FROM pending_confirms WHERE user_id = $1 \
         ORDER BY expires_at DESC LIMIT 1",
    )
    .bind(user_id)
    .fetch_one(&stand.pool)
    .await
    .map(|row| {
        (
            row.get::<Uuid, _>("id"),
            row.get::<Value, _>("payload"),
            row.get::<chrono::DateTime<chrono::Utc>, _>("expires_at"),
        )
    })?;
    assert_ne!(second_pending, pending_id, "второе подтверждение своё");
    let edited: Value = client
        .post(http.url(&format!("/api/v1/confirmations/{second_pending}/fields")))
        .header(INIT_DATA_HEADER, &init_data)
        .json(&json!({ "text": "позвонить папе завтра" }))
        .send()
        .await?
        .json()
        .await?;
    assert_eq!(edited["attempt"], 1, "{edited}");
    assert_eq!(
        edited["title"], "позвонить папе завтра",
        "без мока модели заголовок деградирует до самой фразы (P4-T4)"
    );

    // Чужое/несуществующее подтверждение — 404, перебором узнать нельзя.
    let missing = client
        .post(http.url(&format!("/api/v1/confirmations/{}/confirm", Uuid::new_v4())))
        .header(INIT_DATA_HEADER, &init_data)
        .send()
        .await?;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    Ok(())
}

// --- P11-T4 · описание и номер телефона через голос → задача ─────────

/// Фраза с номером телефона: подтверждение создаёт задачу с описанием,
/// содержащим полный транскрипт (номер сохранён без искажений).
#[tokio::test]
async fn voice_confirm_saves_description_with_phone_number() -> Result<(), Box<dyn Error>> {
    let Some(mut stand) = Stand::start(USER_G).await else {
        return Ok(());
    };
    let user_id = stand.consented_user().await;
    const PHONE_PHRASE: &str = "завтра срочно позвонить в суд по номеру 888";

    let _stt = stand.stt_mock(PHONE_PHRASE);
    let _llm = stand.llm_mock(PHONE_PHRASE, "позвонить в суд");
    let _preview = stand.send_mock("Разобрал голосовое");

    let (job_id, _upload_id) = stand.accept_voice().await;
    let payload = stand.queued_payload(&job_id).await;
    stand.run_pipeline(payload).await;

    // Превью дошло до бота; description лежит в payload как полный транскрипт.
    let (pending_id, pending) = stand
        .pending(user_id)
        .await
        .expect("подтверждение вошло в БД");
    assert_eq!(
        pending["description"], PHONE_PHRASE,
        "деградация LLM → description = полный транскрипт: {pending}"
    );

    let outcome = confirm::confirm_pending(&stand.pool, user_id, pending_id).await?;
    let confirm::ConfirmOutcome::Created { task_id, .. } = outcome else {
        panic!("ожидали Created, получили {outcome:?}");
    };
    let task_row = sqlx::query("SELECT title, description FROM tasks WHERE id = $1")
        .bind(task_id)
        .fetch_one(&stand.pool)
        .await?;
    let task_title: String = task_row.get("title");
    let description: Option<String> = task_row.get("description");
    let description = description.expect("описание сохранено");
    assert_eq!(description, PHONE_PHRASE, "описание — дословный транскрипт");
    assert!(
        description.contains("888"),
        "номер телефона в описании: {description}"
    );
    assert_eq!(task_title, "позвонить в суд");

    // Повторное подтверждение не порождает вторую задачу.
    let second = confirm::confirm_pending(&stand.pool, user_id, pending_id).await?;
    assert!(matches!(
        second,
        confirm::ConfirmOutcome::AlreadyConfirmed { .. }
    ));
    Ok(())
}

/// Старый payload подтверждения (без ключа `description`) — описание
/// оправляется на полный транскрипт, номер телефона не теряется.
#[tokio::test]
async fn old_pending_payload_without_description_falls_back_to_transcript()
-> Result<(), Box<dyn Error>> {
    let Some(mut stand) = Stand::start(USER_H).await else {
        return Ok(());
    };
    let user_id = stand.consented_user().await;

    // Старый формат — transcript/title/priority, без description.
    let payload = json!({
        "transcript": "завтра срочно позвонить в суд по номеру 888",
        "title": "позвонить в суд",
        "priority": 3,
        "tags": [],
    });
    let pending = confirm::save_pending(
        &stand.pool,
        user_id,
        stand.tg_user_id,
        confirm::CHAT_TYPE_PRIVATE,
        &payload,
        confirm::PENDING_TTL_MINUTES,
    )
    .await?;

    let outcome = confirm::confirm_pending(&stand.pool, user_id, pending.id).await?;
    let confirm::ConfirmOutcome::Created { task_id, .. } = outcome else {
        panic!("ожидали Created, получили {outcome:?}");
    };
    let description: Option<String> =
        sqlx::query_scalar("SELECT description FROM tasks WHERE id = $1")
            .bind(task_id)
            .fetch_one(&stand.pool)
            .await?;
    assert_eq!(
        description.as_deref(),
        Some("завтра срочно позвонить в суд по номеру 888"),
        "fallback на transcript: {description:?}"
    );

    // Чужая кнопка не подтверждает: строка чужая, задача не создаётся.
    let other_tg = stand.tg_user_id + 2;
    let other_user = users_repo::ensure_user(&stand.pool, other_tg).await?;
    let outcome = confirm::confirm_pending(&stand.pool, other_user.id, pending.id).await?;
    assert!(matches!(outcome, confirm::ConfirmOutcome::NotFound));
    Ok(())
}

// --- проверки без БД: подсказки модели контракта ---------------------------

#[test]
fn confirm_callback_data_fits_telegram_limit() {
    for action in [
        CallbackAction::ConfirmCreate {
            pending_id: Uuid::new_v4(),
        },
        CallbackAction::ConfirmEdit {
            pending_id: Uuid::new_v4(),
        },
        CallbackAction::ConfirmCancel {
            pending_id: Uuid::new_v4(),
        },
    ] {
        let data = action.encode();
        assert!(
            data.len() <= plannir::bot::handlers::MAX_CALLBACK_DATA,
            "«{data}» длиннее предела Telegram"
        );
        assert_eq!(
            plannir::bot::handlers::callbacks::parse(&data),
            Some(action),
            "данные кнопки разбираются обратно"
        );
    }
}

#[test]
fn pending_ttl_matches_requirement() {
    assert_eq!(
        confirm::PENDING_TTL_MINUTES,
        30,
        "ТЗ §6: подтверждение живёт 30 минут"
    );
}
