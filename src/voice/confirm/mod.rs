//! P4-T5 · сквозной путь «голос → подтверждённая задача».
//!
//! Слои модуля:
//! * **pending** — `pending_confirms` с TTL [`PENDING_TTL_MINUTES`]:
//!   [`save_pending`], [`load_pending`], [`delete_pending`], [`purge_expired`];
//! * **пайплайн** — [`VoiceProcessHandler`]: аудио из хранилища → STT (P4-T3) →
//!   извлечение полей (P4-T4) → строка pending → превью с кнопками;
//! * **подтверждение** — [`confirm_pending`] / [`cancel_pending`] /
//!   [`apply_edit`]: их зовут и кнопки бота (P4-T5, шаг 3), и эндпоинты Mini App
//!   (шаг 4), поэтому правила живут в одном месте.
//!
//! Решения, важные для чтения:
//!
//! 1. **Права проверяются по БД, не по `callback_data`.** Кнопка несёт только
//!    `pending_id`; владелец сверяется со строкой `pending_confirms`
//!    (`tg_user_id` для бота, `user_id` для Mini App). Чужая кнопка не меняет
//!    ничего и выглядит как несуществующая.
//! 2. **Идемпотентность подтверждения — отметкой в строке pending, а не
//!    удалением.** После успешного создания задачи строка помечается
//!    (`consumed = true`, `task_id`), а не удаляется: повторное нажатие обязано
//!    ответить «задача уже создана» и назвать **ту же** задачу, чего при
//!    удалении строки сделать нечем. Строка уходит по истечении TTL
//!    ([`purge_expired`]) — новых таблиц карта не заводит.
//! 3. **Правка полей («✏️ Изменить») хранится в самой строке pending**
//!    (`editing = true`): состояние диалога переживает перезапуск процесса,
//!    потому что лежит в БД. Больше [`MAX_EDIT_ATTEMPTS`] повторных извлечений
//!    не делается — дальше пользователю предлагается ручной ввод.
//! 4. **`voice.process` берёт владельца из `voice_uploads`.** Payload задачи
//!    (P4-T2) несёт `upload_id`/`object_key`, но не `user_id`: источник истины —
//!    таблица приёмника. Отсутствие полей/строки — `JobError::permanent`, а не
//!    паника; сбой STT — `transient` (очередь сама сделает backoff).
//!
//! Транскрипт, текст фразы и ключи в лог не пишутся (СЗ §12): в лог уходят
//! длины, идентификаторы и коды ошибок.
use crate::bot::send::dedup_key;
use crate::config::Config;
use crate::error::AppError;
use crate::users::repo as users_repo;
use crate::voice::extract::{DateParser, ExtractProviderKind, LlmExtractor, from_transcript};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::Row as _;
use sqlx::postgres::{PgPool, PgRow};
use uuid::Uuid;
/// Срок жизни подтверждения (ТЗ §6: 30 минут).
pub const PENDING_TTL_MINUTES: i64 = 30;

/// Сколько раз пользователь может править формулировку автоматически.
pub const MAX_EDIT_ATTEMPTS: i32 = 2;

/// Сдвиг таймзоны по умолчанию (MSK, +180) — как в P4-T4: время из фразы
/// местное. Берётся, когда у пользователя настройка не задана (P4-T4b).
///
/// Определение живёт рядом с парсером (`dates.rs`) — там же, где значение
/// читается; здесь переизлучается, чтобы имя осталось доступным у пайплайна
/// подтверждений.
pub use crate::voice::extract::dates::DEFAULT_TZ_OFFSET_MINUTES;

/// `chat_type` строки pending: подтверждение из личного чата с ботом.
pub const CHAT_TYPE_PRIVATE: &str = "private";

/// `chat_type` строки pending: подтверждение из Mini App.
pub const CHAT_TYPE_MINIAPP: &str = "miniapp";

/// Тип задачи синхронизации календаря (P5 разберёт её).
pub const CALENDAR_SYNC_KIND: &str = "calendar.sync";

/// Вид уведомления для ключа дедупликации превью.
pub const PREVIEW_DEDUP_KIND: &str = "voice-confirm";

/// Ключ payload-а `pending_confirms` с признаком «задача уже создана».
const KEY_CONSUMED: &str = "consumed";

/// Ключ payload-а с идентификатором созданной задачи.
const KEY_TASK_ID: &str = "task_id";

/// Ключ payload-а с признаком «ждём новую формулировку».
const KEY_EDITING: &str = "editing";

/// Ключ payload-а со счётчиком повторных извлечений.
const KEY_EDIT_ATTEMPTS: &str = "edit_attempts";

/// Строка `pending_confirms`.
#[derive(Debug, Clone)]
pub struct PendingConfirm {
    /// Первичный ключ.
    pub id: Uuid,
    /// Владелец (UUID из `users`).
    pub user_id: Uuid,
    /// Telegram user id — им проверяется право нажатия кнопки.
    pub tg_user_id: i64,
    /// `private` (бот) или `miniapp`.
    pub chat_type: String,
    /// Поля задачи: `{transcript, title, due_at, remind_at, priority, tags, confidence, …}`.
    pub payload: Value,
    /// Момент истечения подтверждения.
    pub expires_at: DateTime<Utc>,
}

impl PendingConfirm {
    /// Строка выборки → структура (колонки — как в `SELECT`/`RETURNING`).
    fn from_row(row: &PgRow) -> Result<Self, AppError> {
        Ok(Self {
            id: row.try_get("id")?,
            user_id: row.try_get("user_id")?,
            tg_user_id: row.try_get("tg_user_id")?,
            chat_type: row.try_get("chat_type")?,
            payload: row.try_get("payload")?,
            expires_at: row.try_get("expires_at")?,
        })
    }

    /// Задача уже создана по этому подтверждению.
    pub fn is_consumed(&self) -> bool {
        self.payload
            .get(KEY_CONSUMED)
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    /// Идентификатор созданной задачи (если она уже создана).
    pub fn task_id(&self) -> Option<Uuid> {
        self.payload
            .get(KEY_TASK_ID)
            .and_then(Value::as_str)
            .and_then(|raw| Uuid::parse_str(raw).ok())
    }

    /// Ждём новую формулировку от пользователя.
    pub fn is_editing(&self) -> bool {
        self.payload
            .get(KEY_EDITING)
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    /// Сколько повторных извлечений уже потрачено.
    pub fn edit_attempts(&self) -> i32 {
        self.payload
            .get(KEY_EDIT_ATTEMPTS)
            .and_then(Value::as_i64)
            .and_then(|value| i32::try_from(value).ok())
            .unwrap_or(0)
    }

    /// Подтверждение истекло относительно `now`.
    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        self.expires_at <= now
    }
}

/// Что произошло при подтверждении.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfirmOutcome {
    /// Задача создана этим нажатием.
    Created {
        /// Идентификатор задачи.
        task_id: Uuid,
        /// Поставлена ли синхронизация календаря.
        calendar_sync: bool,
    },
    /// Задача уже была создана раньше — второй `INSERT` не делался.
    AlreadyConfirmed {
        /// Та же задача, что и при первом подтверждении.
        task_id: Uuid,
    },
    /// Подтверждение истекло: строка удалена, задача не создана.
    Expired,
    /// Строки нет или она чужая — для вызывающего это одно и то же.
    NotFound,
}

/// Строка `voice_uploads`, нужная пайплайну.
#[derive(Debug, Clone)]
struct UploadRow {
    id: Uuid,
    user_id: Uuid,
    tg_user_id: i64,
    object_key: String,
    mime_type: String,
    source: String,
}

/// Ключ дедупликации превью: подтверждение и адресат.
fn preview_dedup_key(pending_id: Uuid, tg_user_id: i64) -> String {
    // `dedup_key` принимает i64: берём младшие 8 байт UUID — стабильно для
    // одного и того же pending и уникально в пределах пользователя.
    let bytes = pending_id.as_bytes();
    let mut low = [0_u8; 8];
    low.copy_from_slice(&bytes[8..]);
    let id = i64::from_be_bytes(low);
    dedup_key(PREVIEW_DEDUP_KIND, id, tg_user_id)
}

/// Извлечь поля задачи из фразы: LLM при `EXTRACT_PROVIDER=llm`, иначе деградация.
///
/// `tz_offset_minutes` — сдвиг таймзоны пользователя (P4-T4b): по нему парсер
/// считает местное время фразы. Значение готовит [`user_tz_offset_minutes`].
async fn extract_fields(
    config: &Config,
    phrase: &str,
    tz_offset_minutes: i32,
) -> crate::voice::extract::Extraction {
    let parser = DateParser::new(Utc::now(), tz_offset_minutes);
    match config.extract_provider {
        ExtractProviderKind::Llm => {
            LlmExtractor::from_config(config)
                .extract(phrase, &parser)
                .await
        }
        ExtractProviderKind::Disabled => from_transcript(phrase),
    }
}

/// Сдвиг таймзоны пользователя для парсера сроков (P4-T4b).
///
/// Значение — из настроек (`users.tz_offset_minutes`); настройка не задана
/// (строки нет) или не читается — [`DEFAULT_TZ_OFFSET_MINUTES`] (MSK). Сбой
/// чтения не отменяет разбор фразы: срок важнее точности сдвига, а сам сбой
/// виден в журнале.
async fn user_tz_offset_minutes(pool: &PgPool, user_id: Uuid) -> i32 {
    match users_repo::get_tz_offset_minutes(pool, user_id).await {
        Ok(Some(offset)) => offset,
        Ok(None) => DEFAULT_TZ_OFFSET_MINUTES,
        Err(err) => {
            tracing::warn!(error = %err, "сдвиг таймзоны пользователя не прочитан — дефолт");
            DEFAULT_TZ_OFFSET_MINUTES
        }
    }
}

/// Payload подтверждения: транскрипт и поля задачи.
pub fn pending_payload(
    transcript: &str,
    extraction: &crate::voice::extract::Extraction,
    tz_offset_minutes: i32,
) -> Value {
    json!({
        "tz_offset_minutes": tz_offset_minutes,
        "transcript": transcript.trim(),
        "title": extraction.task.title,
        "description": extraction.task.description,
        "due_at": extraction.task.due_at.map(|due| due.to_rfc3339()),
        "due_has_time": extraction.task.due_has_time,
        "remind_offset_min": extraction.task.remind_offset_min,
        "priority": extraction.task.priority,
        "tags": extraction.task.tags,
        "confidence": extraction.task.confidence,
        "source": extraction.source,
        "needs_review": extraction.needs_review,
        KEY_EDITING: false,
        KEY_EDIT_ATTEMPTS: 0,
        KEY_CONSUMED: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bot::handlers::callbacks::CallbackAction;
    use crate::tasks::domain::TaskStatus;
    use crate::voice::stt::SttError;
    // `task_from_payload` живёт в `apply` и наружу модуля не отдаётся —
    // тесты берут её напрямую, как это было до разложения (приватной).
    use super::apply::{fill_axes_from_legacy_priority, task_from_payload};
    use crate::priorities::repo::UserPriority;
    use crate::tasks::domain::NewTask;

    fn extraction(title: &str) -> crate::voice::extract::Extraction {
        from_transcript(title)
    }

    #[test]
    fn payload_keeps_fields_and_starts_unconfirmed() {
        let payload = pending_payload(
            "позвонить маме завтра",
            &extraction("позвонить маме завтра"),
            0,
        );
        assert_eq!(payload["transcript"], "позвонить маме завтра");
        assert_eq!(payload["title"], "позвонить маме завтра");
        assert_eq!(payload[KEY_CONSUMED], false);
        assert_eq!(payload[KEY_EDITING], false);
        assert_eq!(payload[KEY_EDIT_ATTEMPTS], 0);
    }

    #[test]
    fn task_from_payload_rejects_missing_title() {
        let err = task_from_payload(&json!({ "due_at": null }));
        assert!(
            matches!(err, Err(AppError::Validation { .. })),
            "без заголовка задача не собирается: {err:?}"
        );
        let blank = task_from_payload(&json!({ "title": "   " }));
        assert!(matches!(blank, Err(AppError::Validation { .. })));
    }

    #[test]
    fn task_from_payload_reads_due_and_priority() {
        let task = task_from_payload(&json!({
            "title": "позвонить маме",
            "due_at": "2026-10-12T15:00:00+00:00",
            "priority": 2,
            "tags": ["дом", "звонок"],
        }))
        .expect("payload корректен");
        assert_eq!(task.title, "позвонить маме");
        assert_eq!(task.priority, 2);
        assert_eq!(task.tags, vec!["дом".to_owned(), "звонок".to_owned()]);
        assert_eq!(task.status, TaskStatus::Backlog);
        assert!(task.remind_at.is_none(), "напоминание считает репозиторий");
        assert_eq!(
            task.due_at.map(|due| due.to_rfc3339()),
            Some("2026-10-12T15:00:00+00:00".to_owned())
        );
    }

    #[test]
    fn task_from_payload_defaults_priority_when_broken() {
        let task = task_from_payload(&json!({ "title": "задача", "priority": "высокий" }))
            .expect("битый приоритет не роняет сборку задачи");
        assert_eq!(task.priority, crate::tasks::domain::DEFAULT_PRIORITY);
    }

    #[test]
    fn preview_text_shows_local_time_not_raw_utc_iso() {
        let mut extraction = extraction("позвонить маме");
        extraction.task.due_at = Some(
            chrono::DateTime::parse_from_rfc3339("2026-12-12T10:00:00+00:00")
                .unwrap()
                .with_timezone(&chrono::Utc),
        );
        extraction.task.due_has_time = true;
        let payload = pending_payload("позвонить маме", &extraction, 180);
        let text = preview_text(&payload);
        assert!(text.contains("13:00"), "{text}");
        assert!(!text.contains("+00:00"), "{text}");
        assert!(!text.contains("10:00"), "{text}");
    }

    #[test]
    fn preview_text_without_time_has_no_midnight_time() {
        let mut extraction = extraction("позвонить маме");
        extraction.task.due_at = Some(
            chrono::DateTime::parse_from_rfc3339("2026-12-12T00:00:00+00:00")
                .unwrap()
                .with_timezone(&chrono::Utc),
        );
        extraction.task.due_has_time = false;
        let payload = pending_payload("позвонить маме", &extraction, 180);
        let text = preview_text(&payload);
        assert!(text.contains("12.12.2026"), "{text}");
        assert!(!text.contains("00:00"), "{text}");
    }

    #[test]
    fn preview_text_without_tz_key_is_honest_utc() {
        let payload = json!({
            "transcript": "позвонить маме",
            "title": "позвонить маме",
            "due_at": "2026-12-12T10:00:00+00:00",
            "due_has_time": true,
        });
        let text = preview_text(&payload);
        assert!(text.contains("10:00 UTC"), "{text}");
    }

    #[test]
    fn preview_text_shows_transcript_and_title() {
        let payload = pending_payload(
            "позвонить маме завтра",
            &extraction("позвонить маме завтра"),
            0,
        );
        let text = preview_text(&payload);
        assert!(text.contains("позвонить маме завтра"), "{text}");
        assert!(text.contains("Срок: не указан"), "{text}");
    }

    /// P11-T4: описание показывается целиком — даже если оно совпадает с
    /// заголовком, превью остаётся информативным (те же слова, одна строка).
    #[test]
    fn preview_text_shows_full_description_with_phone_number() {
        let payload = pending_payload(
            "завтра срочно позвонить в суд по номеру 888",
            &extraction("завтра срочно позвонить в суд по номеру 888"),
            0,
        );
        let text = preview_text(&payload);
        assert!(
            text.contains("завтра срочно позвонить в суд по номеру 888"),
            "{text}"
        );
        assert!(text.contains("888"), "{text}");
    }

    #[test]
    fn keyboard_carries_three_confirm_buttons() {
        let id = Uuid::parse_str("6f1a1c9e-3b1e-4a5a-9c7d-2b0f4e6a8c11").expect("uuid");
        let keyboard = confirm_keyboard(id);
        let encoded = serde_json::to_value(&keyboard).expect("клавиатура сериализуется");
        let callbacks = encoded
            .to_string()
            .split("callback_data\":\"")
            .skip(1)
            .map(|part| part.split('"').next().unwrap_or_default().to_owned())
            .collect::<Vec<_>>();
        assert_eq!(
            callbacks,
            vec![
                CallbackAction::ConfirmCreate { pending_id: id }.encode(),
                CallbackAction::ConfirmEdit { pending_id: id }.encode(),
                CallbackAction::ConfirmCancel { pending_id: id }.encode(),
            ]
        );
        for data in callbacks {
            assert!(
                data.len() <= crate::bot::handlers::MAX_CALLBACK_DATA,
                "«{data}» длиннее предела Telegram"
            );
        }
    }

    #[test]
    fn confirm_data_is_parsed_back_to_the_same_action() {
        let id = Uuid::new_v4();
        for action in [
            CallbackAction::ConfirmCreate { pending_id: id },
            CallbackAction::ConfirmEdit { pending_id: id },
            CallbackAction::ConfirmCancel { pending_id: id },
        ] {
            assert_eq!(
                crate::bot::handlers::callbacks::parse(&action.encode()),
                Some(action)
            );
        }
    }

    /// 0.3.0-8: payload сохраняет LLM-пересказ в `description` (для карточки),
    /// а `task_from_payload` читает **сырой** транскрипт — LLM-пересказ в задачу не попадает.
    #[test]
    fn payload_keeps_description_and_task_uses_transcript_verbatim() {
        let transcript =
            "Поехали. Давай попробую записать задачу завтра позвонить Кристине в 6 утра";
        let payload = pending_payload(
            transcript,
            &crate::voice::extract::Extraction {
                task: crate::voice::extract::ExtractedTask {
                    title: "позвонить Кристине".to_owned(),
                    description: Some("записать задачу позвонить Кристине".to_owned()),
                    due_at: None,
                    due_has_time: false,
                    remind_offset_min: None,
                    priority: 3,
                    tags: vec![],
                    confidence: 0.95,
                },
                source: "llm",
                needs_review: false,
            },
            0,
        );
        // LLM-пересказ — отдельное поле payload, не в задачу
        assert_eq!(
            payload["description"], "записать задачу позвонить Кристине",
            "LLM-пересказ остаётся отдельным полем payload"
        );
        let task = task_from_payload(&payload).expect("payload корректен");
        assert_eq!(
            task.description.as_deref(),
            Some(transcript),
            "description в задаче = дословный транскрипт, посимвольно"
        );
    }

    /// 0.3.0-8: телефон и числа сохраняются в description — номер целиком.
    #[test]
    fn task_description_keeps_phone_number_verbatim() {
        let payload = pending_payload(
            "завтра срочно позвонить в суд по номеру 888",
            &crate::voice::extract::Extraction {
                task: crate::voice::extract::ExtractedTask {
                    title: "позвонить в суд".to_owned(),
                    description: Some("позвонить в суд".to_owned()),
                    due_at: None,
                    due_has_time: false,
                    remind_offset_min: None,
                    priority: 3,
                    tags: vec![],
                    confidence: 0.95,
                },
                source: "llm",
                needs_review: false,
            },
            0,
        );
        let task = task_from_payload(&payload).expect("payload корректен");
        assert_eq!(
            task.description.as_deref(),
            Some("завтра срочно позвонить в суд по номеру 888"),
            "номер телефона целиком"
        );
    }

    /// 0.3.0-8: старый payload с `description` при отсутствии `transcript` —
    /// fallback на `description` (обратная совместимость).
    #[test]
    fn old_payload_without_transcript_falls_back_to_description() {
        let task = task_from_payload(&json!({
            "title": "позвонить в суд",
            "description": "завтра срочно позвонить в суд по номеру 888",
            "priority": 3,
        }))
        .expect("старый payload собирается");
        assert_eq!(
            task.description.as_deref(),
            Some("завтра срочно позвонить в суд по номеру 888")
        );
    }

    /// P11-T4: старый payload без ключа `description` оправляется на полный
    /// транскрипт (номер телефона не должен теряться).
    #[test]
    fn old_payload_without_description_falls_back_to_transcript() {
        let task = task_from_payload(&json!({
            "title": "позвонить в суд",
            "transcript": "завтра срочно позвонить в суд по номеру 888",
            "priority": 3,
        }))
        .expect("старый payload собирается");
        assert_eq!(
            task.description.as_deref(),
            Some("завтра срочно позвонить в суд по номеру 888")
        );
        // transcript пустой тоже не оправляется, description остаётся None
        let task = task_from_payload(&json!({
            "title": "позвонить в суд",
            "transcript": "   ",
        }))
        .expect("payload собирается");
        assert_eq!(task.description, None);
    }

    #[test]
    fn transient_and_permanent_stt_errors_map_to_job_errors() {
        // Проверяем саму классификацию: пустой транскрипт — постоянный отказ,
        // таймаут провайдера — временный (без сети и без БД).
        assert!(!SttError::Permanent("пусто".to_owned()).is_transient());
        assert!(SttError::Transient("таймаут".to_owned()).is_transient());
    }
    fn user_priorities() -> Vec<UserPriority> {
        vec![
            UserPriority {
                id: uuid::Uuid::from_u128(1),
                position: 0,
                name: "срочно".to_owned(),
                negative_name: "не срочно".to_owned(),
                is_active: true,
            },
            UserPriority {
                id: uuid::Uuid::from_u128(2),
                position: 1,
                name: "важно".to_owned(),
                negative_name: "не важно".to_owned(),
                is_active: true,
            },
        ]
    }

    fn new_task_with_legacy_priority(priority: i32) -> NewTask {
        let mut task = NewTask::new("позвонить в суд");
        task.priority = priority;
        task.priorities = Vec::new();
        task
    }

    fn axis_value(id: u128, is_set: bool) -> crate::tasks::domain::TaskPriorityValue {
        crate::tasks::domain::TaskPriorityValue {
            category_id: uuid::Uuid::from_u128(id),
            is_set,
        }
    }

    #[test]
    fn fill_axes_from_legacy_priority_maps_all_legacy_values() {
        let priorities = user_priorities();
        // 0 — срочно + важно (оба отмечены).
        let mut task = new_task_with_legacy_priority(0);
        fill_axes_from_legacy_priority(&mut task, &priorities);
        assert_eq!(
            task.priorities,
            vec![axis_value(1, true), axis_value(2, true)],
        );
        // 1 — не срочно + важно.
        let mut task = new_task_with_legacy_priority(1);
        fill_axes_from_legacy_priority(&mut task, &priorities);
        assert_eq!(
            task.priorities,
            vec![axis_value(1, false), axis_value(2, true)],
        );
        // 2 — срочно + не важно.
        let mut task = new_task_with_legacy_priority(2);
        fill_axes_from_legacy_priority(&mut task, &priorities);
        assert_eq!(
            task.priorities,
            vec![axis_value(1, true), axis_value(2, false)],
        );
        // 3 — не срочно + не важно (оба не отмечены).
        let mut task = new_task_with_legacy_priority(3);
        fill_axes_from_legacy_priority(&mut task, &priorities);
        assert_eq!(
            task.priorities,
            vec![axis_value(1, false), axis_value(2, false)],
        );
    }

    #[test]
    fn fill_axes_from_legacy_priority_skips_unknown_priority() {
        let priorities = user_priorities();
        let mut task = new_task_with_legacy_priority(9);
        fill_axes_from_legacy_priority(&mut task, &priorities);
        assert!(
            task.priorities.is_empty(),
            "неизвестный legacy-приоритет — оси пусты"
        );
    }

    #[test]
    fn fill_axes_from_legacy_priority_skips_missing_categories() {
        let mut task = new_task_with_legacy_priority(0);
        fill_axes_from_legacy_priority(&mut task, &[]);
        assert!(task.priorities.is_empty(), "нет категорий — оси пусты");
    }
}

mod apply;
mod job;
mod repo;
mod ui;

pub use apply::{EditOutcome, apply_edit, cancel_pending, confirm_pending};
pub use job::{VoiceProcessHandler, run_voice_job};
pub use repo::{
    delete_pending, find_editing, find_pending_for_upload, has_active_calendar, load_pending,
    mark_editing, purge_expired, save_pending,
};
pub use ui::{confirm_keyboard, preview_text};
