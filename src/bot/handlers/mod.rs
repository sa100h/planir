//! Обработчики команд и инлайн-действий бота (P3-T2).
//!
//! Апдейт, принятый webhook-ом (P3-T1), попадает в [`Dispatcher`]: здесь он
//! превращается в вызовы Bot API и изменения в БД. Обработчикам нужны только
//! `pool`, клиент Bot API и ссылки из конфигурации — состояние живёт в БД, а не
//! в памяти процесса, поэтому перезапуск бота ничего не теряет.
//!
//! Правила, общие для всех команд:
//!
//! * **Согласие гейтит данные.** `/start` его выдаёт, `/tasks`, `/settings` и
//!   `/calendar` без согласия не отвечают данными, а просят согласие (ТЗ §3).
//!   `/help` и `/voice` доступны всегда — они ничего не читают.
//! * **Callback-данные не доверенны.** Строка из кнопки разбирается жёстко
//!   ([`callbacks`]), а право на задачу проверяется по БД
//!   (`repo::get` с `user_id` из апдейта), не по содержимому кнопки (ТЗ §12).
//! * **Отказ — тоже ответ.** На каждое нажатие уходит `answerCallbackQuery`,
//!   иначе у пользователя навсегда остаются «часики» на кнопке.

pub mod calendar;
pub mod callbacks;
pub mod help;
pub mod settings;
pub mod start;
pub mod tasks;

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use sqlx::PgPool;
use teloxide::types::{
    CallbackQuery, MaybeInaccessibleMessage, MediaKind, Message, MessageKind, Update, UpdateKind,
};
use uuid::Uuid;

use crate::admin::{self, ACTION_FEEDBACK_UPDATE, AuditEntry};
use crate::bot::api::BotApi;
use crate::bot::webhook::UpdateHandler;
use crate::config::Config;
use crate::error::AppError;
use crate::feedback::FeedbackStatus;
use crate::feedback::dto::OwnerNotification;
use crate::feedback::notify;
use crate::feedback::repo as feedback_repo;
use crate::storage::{self, ObjectStore};
use crate::users::{UserProfile, repo as users_repo};
use crate::voice::confirm::{self, ConfirmOutcome, EditOutcome};
use crate::voice::intake::{self, AudioMeta, BotFileClient, BotFiles};

pub use callbacks::{CallbackAction, MAX_CALLBACK_DATA};

/// Сколько задач показывает `/tasks` (ТЗ §7: пять ближайших).
pub const TASKS_IN_LIST: i64 = 5;

/// Ответ на принятое голосовое/аудио сообщение (P4-T2).
pub const VOICE_ACCEPTED: &str = "Принял аудио, скоро разберу.";

/// Подтверждение создано (P4-T5): «создать» создало задачу.
pub const CONFIRM_CREATED: &str = "✅ Задача создана";
/// «Уже создана»: повторное нажатие «✅ Создать», второй задачи нет (P4-T5).
pub const CONFIRM_ALREADY: &str = "Задача уже создана — второй раз не создаю.";
/// Подтверждение истекло (TTL 30 минут) — строка удалена, задача не создана.
pub const CONFIRM_EXPIRED: &str = "Подтверждение устарело (30 минут) — пришлите голосовое заново.";
/// Чужая кнопка: право проверено по БД, пользователю говорим то же, что и при пропаже.
pub const CONFIRM_NOT_FOUND: &str = "Подтверждение не найдено.";
/// Итог отмены: задача не создаётся.
pub const CONFIRM_CANCELLED: &str = "🗑 Отменено: задача не создана.";
/// Приглашение прислать новую формулировку текстом (шаг 3, «✏️ Изменить»).
pub const CONFIRM_EDIT_PROMPT: &str = "Пришлите новую формулировку текстом — пересоберу задачу.";
/// Лимит повторных извлечений исчерпан: дальше ручной ввод (шаг 3).
pub const CONFIRM_EDIT_LIMIT: &str = "Больше править не могу — создайте задачу вручную в Mini App.";
/// Не удалось создать задачу по подтверждению: причина в логе, пользователю ответ.
pub const CONFIRM_FAILED: &str = "Не получилось создать задачу по этому подтверждению.";

/// Внешние ссылки, которые бот показывает в сообщениях (из конфигурации).
#[derive(Debug, Clone, Default)]
pub struct Links {
    /// Политика обработки данных — та же, что у HTTP-слоя (`/privacy-policy`).
    pub policy: Option<String>,
    /// Mini App: полный список задач и всё, чего нет в командах v1.
    pub mini_app: Option<String>,
}

impl Links {
    /// Ссылки из конфигурации. Mini App задаётся `MINI_APP_URL`; политика
    /// считается живущей на том же хосте (P1-T1 отдаёт её по
    /// `/privacy-policy`).
    pub fn from_config(config: &Config) -> Self {
        let base = config
            .mini_app_url
            .as_deref()
            .map(str::trim)
            .filter(|url| !url.is_empty())
            .map(|url| url.trim_end_matches('/').to_owned());

        Self {
            policy: base.as_ref().map(|base| format!("{base}/privacy-policy")),
            mini_app: base,
        }
    }
}

/// Команда бота (ТЗ §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Начало работы и согласие.
    Start,
    /// Список команд.
    Help,
    /// Напоминания и их смещение.
    Settings,
    /// Ближайшие задачи.
    Tasks,
    /// Состояние подключения календаря.
    Calendar,
    /// Подсказка про голосовые сообщения (разбор — P4).
    Voice,
}

/// Что пришло в тексте сообщения.
#[derive(Debug, PartialEq, Eq)]
pub enum Incoming<'a> {
    /// Известная команда.
    Command(Command),
    /// Неизвестная команда: отвечаем подсказкой, ничего не меняем.
    UnknownCommand(&'a str),
    /// Обычный текст: в v1 не обрабатывается (разбор сообщений — P4).
    Text,
}

impl Command {
    /// Имя команды без слеша — для `callback_data` кнопок меню.
    pub fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Help => "help",
            Self::Settings => "settings",
            Self::Tasks => "tasks",
            Self::Calendar => "calendar",
            Self::Voice => "voice",
        }
    }

    /// Команда по имени из `callback_data` (регистр не важен).
    pub fn by_name(name: &str) -> Option<Self> {
        match name {
            "start" => Some(Self::Start),
            "help" => Some(Self::Help),
            "settings" => Some(Self::Settings),
            "tasks" => Some(Self::Tasks),
            "calendar" => Some(Self::Calendar),
            "voice" => Some(Self::Voice),
            _ => None,
        }
    }
}

/// Разобрать текст сообщения. `/tasks@planner_bot` (групповой чат) разбирается
/// как `/tasks`; регистр не важен; аргументы после команды игнорируются.
pub fn classify(text: &str) -> Incoming<'_> {
    let Some(first) = text.split_whitespace().next() else {
        return Incoming::Text;
    };
    let Some(name) = first.strip_prefix('/') else {
        return Incoming::Text;
    };
    let name = name.split('@').next().unwrap_or_default();
    if name.is_empty() {
        return Incoming::Text;
    }
    match name.to_ascii_lowercase().as_str() {
        "start" => Incoming::Command(Command::Start),
        "help" => Incoming::Command(Command::Help),
        "settings" => Incoming::Command(Command::Settings),
        "tasks" => Incoming::Command(Command::Tasks),
        "calendar" => Incoming::Command(Command::Calendar),
        "voice" => Incoming::Command(Command::Voice),
        _ => Incoming::UnknownCommand(first),
    }
}

/// Группа fb-кнопок уведомления владельцу (§8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FeedbackActionKind {
    Take,
    Reject,
    Ask,
}

/// Диспетчер апдейтов: команды, ответы и инлайн-кнопки.
pub struct Dispatcher {
    pool: PgPool,
    api: Arc<BotApi>,
    links: Links,
    storage: Option<Arc<dyn ObjectStore>>,
    files: Option<Arc<dyn BotFiles>>,
    /// Конфигурация: по ней выбирается извлекатель полей при правке (P4-T5).
    config: Config,
    /// Redis для лимитера fallback-попыток кода PWA (0.6.0-1). `None` — без
    /// лимита (fail-open).
    redis: Option<redis::Client>,
}

impl Dispatcher {
    /// Диспетчер поверх пула БД и клиента Bot API.
    ///
    /// Объектное хранилище и клиент файлов Bot API берутся из конфигурации:
    /// без `S3_ENDPOINT_URL`/`S3_BUCKET` приём аудио выключен и голосовое
    /// сообщение получает прежнюю подсказку.
    pub fn new(pool: PgPool, api: BotApi, config: &Config) -> Self {
        let files: Option<Arc<dyn BotFiles>> = config
            .telegram_bot_token
            .clone()
            .map(|token| Arc::new(BotFileClient::new(token)) as Arc<dyn BotFiles>);
        Self {
            pool,
            api: Arc::new(api),
            links: Links::from_config(config),
            storage: storage::from_config(config),
            files,
            config: config.clone(),
            redis: None,
        }
    }

    /// Подменить объектное хранилище (нужно HTTP-слою и испытаниям).
    pub fn with_storage(mut self, storage: Option<Arc<dyn ObjectStore>>) -> Self {
        self.storage = storage;
        self
    }

    /// Назначить Redis для лимитера fallback-попыток кода PWA (0.6.0-1).
    pub fn with_redis(mut self, redis: redis::Client) -> Self {
        self.redis = Some(redis);
        self
    }

    /// Клиент Bot API (нужен HTTP-слою и испытаниям).
    pub fn api(&self) -> &BotApi {
        &self.api
    }

    /// Ссылки из конфигурации.
    pub fn links(&self) -> &Links {
        &self.links
    }

    /// Профиль пользователя; запись заводится при первом обращении.
    ///
    /// # Ошибки
    /// `AppError::Database` — сбой БД.
    pub(crate) async fn profile(&self, tg_user_id: i64) -> Result<UserProfile, AppError> {
        users_repo::ensure_user(&self.pool, tg_user_id).await
    }

    /// Профиль для команды, читающей данные: без согласия отвечает требованием
    /// согласия и возвращает `None` (ТЗ §3).
    pub(crate) async fn require_consent(
        &self,
        chat_id: i64,
        tg_user_id: i64,
    ) -> Result<Option<UserProfile>, AppError> {
        let profile = self.profile(tg_user_id).await?;
        if profile.consent_at.is_some() {
            return Ok(Some(profile));
        }
        self.ask_consent(chat_id).await?;
        Ok(None)
    }

    /// Где находится сообщение с нажатой кнопкой: `(чат, message_id)`.
    /// `None` — сообщение недоступно (старое), править нечего, отвечаем новым.
    pub(crate) fn position(query: &CallbackQuery) -> Option<(i64, i32)> {
        match query.message.as_ref()? {
            MaybeInaccessibleMessage::Regular(message) => Some((message.chat.id.0, message.id.0)),
            MaybeInaccessibleMessage::Inaccessible(_) => None,
        }
    }

    /// Разбор нажатия кнопки: сначала отказ/согласие, затем действия с данными.
    async fn on_callback(&self, query: &CallbackQuery) -> Result<(), AppError> {
        let callback_id = query.id.0.clone();
        let tg_user_id = query.from.id.0 as i64;
        let position = Dispatcher::position(query);
        let chat_id = position.map(|(chat_id, _)| chat_id).unwrap_or(tg_user_id);

        let Some(action) = query.data.as_deref().and_then(callbacks::parse) else {
            tracing::warn!(
                tg_user_id,
                "бот: callback не распознан — кнопка испорчена или из старой версии"
            );
            return self
                .api
                .answer_callback_query(&callback_id, Some(help::BAD_BUTTON), true)
                .await;
        };

        let profile = self.profile(tg_user_id).await?;
        self.dispatch_callback(&callback_id, chat_id, position, action, profile)
            .await
    }

    /// Действие по разобранным callback-данным.
    pub(crate) async fn dispatch_callback(
        &self,
        callback_id: &str,
        chat_id: i64,
        position: Option<(i64, i32)>,
        action: CallbackAction,
        profile: UserProfile,
    ) -> Result<(), AppError> {
        if let CallbackAction::ConsentAccept = action {
            return self.accept_consent(callback_id, chat_id, profile).await;
        }

        // Кнопки уведомления владельцу (§8) — ДО проверки согласия:
        // владелец управляет заявками, согласие ему не нужно; право проверяет allowlist.
        if matches!(
            action,
            CallbackAction::FeedbackTake { .. }
                | CallbackAction::FeedbackReject { .. }
                | CallbackAction::FeedbackAsk { .. }
        ) {
            return self
                .feedback_button(callback_id, chat_id, position, action, &profile)
                .await;
        }

        // PWA-вход (0.6.0-1): подтверждение/отмена входа и отзыв устройства —
        // ДО проверки согласия: это сам вход, а не данные.
        if matches!(
            action,
            CallbackAction::PwaApprove { .. }
                | CallbackAction::PwaReject { .. }
                | CallbackAction::PwaRevoke { .. }
        ) {
            return self
                .pwa_callback(callback_id, chat_id, position, action, profile.clone())
                .await;
        }

        if profile.consent_at.is_none() {
            self.api
                .answer_callback_query(callback_id, Some(help::NEED_CONSENT), true)
                .await?;
            return self.ask_consent(chat_id).await;
        }

        match action {
            // Обработано выше — до проверки согласия.
            CallbackAction::ConsentAccept => Ok(()),
            CallbackAction::Command(command) => {
                // Кнопка меню: подтверждаем нажатие и выполняем ту же команду,
                // что и текстом.
                self.api
                    .answer_callback_query(callback_id, None, false)
                    .await?;
                self.run_command(chat_id, profile.tg_user_id, command).await
            }
            CallbackAction::TaskList => {
                self.tasks_show(callback_id, chat_id, position, &profile)
                    .await
            }
            CallbackAction::TaskDetails { task_id } => {
                self.task_details(callback_id, chat_id, position, &profile, task_id)
                    .await
            }
            CallbackAction::TaskStatus { task_id, status } => {
                self.task_set_status(callback_id, chat_id, position, &profile, task_id, status)
                    .await
            }
            CallbackAction::TaskDelete { task_id } => {
                self.task_delete(callback_id, chat_id, position, &profile, task_id)
                    .await
            }
            CallbackAction::SettingsNotify { enabled } => {
                self.settings_set_notify(callback_id, chat_id, position, &profile, enabled)
                    .await
            }
            CallbackAction::SettingsOffset { minutes } => {
                self.settings_set_offset(callback_id, chat_id, position, &profile, minutes)
                    .await
            }
            // Подтверждение голосовой задачи (P4-T5): право — по строке
            // `pending_confirms`, а не по `callback_data`.
            CallbackAction::ConfirmCreate { pending_id } => {
                self.confirm_create(callback_id, chat_id, position, &profile, pending_id)
                    .await
            }
            CallbackAction::ConfirmEdit { pending_id } => {
                self.confirm_edit(callback_id, chat_id, &profile, pending_id)
                    .await
            }
            CallbackAction::ConfirmCancel { pending_id } => {
                self.confirm_cancel(callback_id, chat_id, position, &profile, pending_id)
                    .await
            }
            // Обработано выше — до проверки согласия (§8).
            CallbackAction::FeedbackTake { .. }
            | CallbackAction::FeedbackReject { .. }
            | CallbackAction::FeedbackAsk { .. } => Ok(()),
            // Обработано выше — до проверки согласия (0.6.0-1).
            CallbackAction::PwaApprove { .. }
            | CallbackAction::PwaReject { .. }
            | CallbackAction::PwaRevoke { .. } => Ok(()),
        }
    }

    /// Нажатие «Взять» / «Отклонить» / «Уточнить» в уведомлении владельцу (§8).
    ///
    /// Право: только администраторы по allowlist (как в `admin`-маршрутах).
    /// Неизвестный short — ответ «Заявка не найдена» (alert), никаких правок.
    /// Повторное нажатие — идемпотентно: `take` на triaged — «уже взято»;
    /// `reject` на rejected — «уже отклонено».
    pub(crate) async fn feedback_button(
        &self,
        callback_id: &str,
        chat_id: i64,
        position: Option<(i64, i32)>,
        action: CallbackAction,
        profile: &UserProfile,
    ) -> Result<(), AppError> {
        let (kind, short_id) = match action {
            CallbackAction::FeedbackTake { short_id } => (FeedbackActionKind::Take, short_id),
            CallbackAction::FeedbackReject { short_id } => (FeedbackActionKind::Reject, short_id),
            CallbackAction::FeedbackAsk { short_id } => (FeedbackActionKind::Ask, short_id),
            _ => {
                // Мёртвый путь: вызывается только из fb-ветки dispatch_callback.
                self.api
                    .answer_callback_query(callback_id, None, false)
                    .await?;
                return Ok(());
            }
        };

        // Право: список операторов из конфигурации — как в `admin`-модуле.
        let allowlist = crate::admin::Allowlist::from_config(&self.config);
        if !allowlist.contains(profile.tg_user_id) {
            tracing::warn!(
                tg_user_id = profile.tg_user_id,
                "бот: кнопки уведомления владельцу — отказ вне allowlist"
            );
            self.api
                .answer_callback_query(callback_id, Some("Нет доступа"), true)
                .await?;
            return Ok(());
        }

        let row = match feedback_repo::find_by_short(&self.pool, &short_id).await? {
            Some(row) => row,
            None => {
                self.api
                    .answer_callback_query(callback_id, Some("Заявка не найдена"), true)
                    .await?;
                return Ok(());
            }
        };
        let current = row.status_enum().ok_or(AppError::Internal)?;

        match kind {
            FeedbackActionKind::Take => {
                self.feedback_take(callback_id, chat_id, position, &row, current, profile)
                    .await
            }
            FeedbackActionKind::Reject => {
                self.feedback_reject(callback_id, chat_id, position, &row, current, profile)
                    .await
            }
            FeedbackActionKind::Ask => self.feedback_ask(callback_id, &row, current, profile).await,
        }
    }

    /// «Взять»: `new → triaged`, `admin_note = "взято из бота"` (§8).
    async fn feedback_take(
        &self,
        callback_id: &str,
        chat_id: i64,
        position: Option<(i64, i32)>,
        row: &crate::feedback::FeedbackRow,
        current: FeedbackStatus,
        profile: &UserProfile,
    ) -> Result<(), AppError> {
        if current == FeedbackStatus::Triaged {
            // Повторное нажатие — идемпотентно, без правок.
            self.api
                .answer_callback_query(callback_id, Some("Уже взято"), false)
                .await?;
            return Ok(());
        }
        if !current.can_transition_to(FeedbackStatus::Triaged) {
            self.api
                .answer_callback_query(
                    callback_id,
                    Some(&format!("Не взято: статус {}", current.as_str())),
                    true,
                )
                .await?;
            return Ok(());
        }

        let updated =
            feedback_repo::update_status(&self.pool, row.id, "triaged", Some("взято из бота"))
                .await?;
        admin::record_logged(
            &self.pool,
            &AuditEntry::admin(profile.tg_user_id, ACTION_FEEDBACK_UPDATE, None),
        )
        .await;

        // Ответ — edit сообщения: убрать кнопки, дописать статус (§8).
        let text = format!("✅ Взято: #{}", updated.short());
        self.edit_feedback_message(chat_id, position, row, &text)
            .await?;

        let toast = format!("Взято: #{}", updated.short());
        self.api
            .answer_callback_query(callback_id, Some(&toast), false)
            .await?;
        Ok(())
    }

    /// «Отклонить»: `new|triaged|planned → rejected` (§8: `new|triaged → rejected`;
    /// `planned → rejected` разрешён переходами по §1 и не конфликтует с ТЗ §8).
    async fn feedback_reject(
        &self,
        callback_id: &str,
        chat_id: i64,
        position: Option<(i64, i32)>,
        row: &crate::feedback::FeedbackRow,
        current: FeedbackStatus,
        profile: &UserProfile,
    ) -> Result<(), AppError> {
        if current == FeedbackStatus::Rejected {
            // Повторное нажатие — идемпотентно, без правок.
            self.api
                .answer_callback_query(callback_id, Some("Уже отклонено"), false)
                .await?;
            return Ok(());
        }
        if !current.can_transition_to(FeedbackStatus::Rejected) {
            self.api
                .answer_callback_query(
                    callback_id,
                    Some(&format!("Не отклонено: статус {}", current.as_str())),
                    true,
                )
                .await?;
            return Ok(());
        }

        let updated = feedback_repo::update_status(&self.pool, row.id, "rejected", None).await?;
        admin::record_logged(
            &self.pool,
            &AuditEntry::admin(profile.tg_user_id, ACTION_FEEDBACK_UPDATE, None),
        )
        .await;

        let text = format!("🗑 Отклонено: #{}", updated.short());
        self.edit_feedback_message(chat_id, position, row, &text)
            .await?;

        let toast = format!("Отклонено: #{}", updated.short());
        self.api
            .answer_callback_query(callback_id, Some(&toast), false)
            .await?;
        Ok(())
    }

    /// «Уточнить»: `admin_note = "нужно уточнение"` + ответ владельцу (§8).
    /// Без edit сообщения — уведомление остаётся в чате, владельцу нужен вопрос.
    async fn feedback_ask(
        &self,
        callback_id: &str,
        row: &crate::feedback::FeedbackRow,
        current: FeedbackStatus,
        profile: &UserProfile,
    ) -> Result<(), AppError> {
        let current_status = current.as_str().to_owned();
        feedback_repo::update_status(&self.pool, row.id, &current_status, Some("нужно уточнение"))
            .await?;
        admin::record_logged(
            &self.pool,
            &AuditEntry::admin(profile.tg_user_id, ACTION_FEEDBACK_UPDATE, None),
        )
        .await;

        let toast = format!(
            "Напишите уточнение ответом на сообщение — заявка #{}",
            row.short()
        );
        self.api
            .answer_callback_query(callback_id, Some(&toast), false)
            .await?;
        Ok(())
    }

    /// Edit сообщения: исходное сообщение + строка статуса, кнопки убраны.
    async fn edit_feedback_message(
        &self,
        chat_id: i64,
        position: Option<(i64, i32)>,
        row: &crate::feedback::FeedbackRow,
        status_line: &str,
    ) -> Result<(), AppError> {
        let notification = OwnerNotification::from_row(chat_id, row);
        let original = notify::message_text(&notification);
        let new_text = notify::with_status_line(&original, status_line);
        // Кнопки убрать — `reply_markup: {"inline_keyboard": []}` (§8).
        let empty_keyboard = teloxide::types::InlineKeyboardMarkup::new(Vec::<
            Vec<teloxide::types::InlineKeyboardButton>,
        >::new());
        if let Some((edit_chat_id, message_id)) = position {
            self.api
                .edit_message_text_html(edit_chat_id, message_id, &new_text, Some(&empty_keyboard))
                .await?;
        } else {
            // Сообщение недоступно — пришлем текст статуса новым сообщением.
            self.api
                .send_message_html_id(chat_id, &new_text, None)
                .await?;
        }
        Ok(())
    }

    /// Нажатие «✅ Создать»: создать задачу из подтверждения.
    ///
    /// Повторное нажатие не создаёт вторую задачу (ответ «уже создана»),
    /// истёкшее подтверждение не подтверждается, чужое — не трогается.
    pub(crate) async fn confirm_create(
        &self,
        callback_id: &str,
        chat_id: i64,
        position: Option<(i64, i32)>,
        profile: &UserProfile,
        pending_id: Uuid,
    ) -> Result<(), AppError> {
        let Some(pending) = confirm::load_pending(&self.pool, pending_id).await? else {
            tracing::info!(%pending_id, "бот: подтверждение истекло или уже удалено");
            return self
                .api
                .answer_callback_query(callback_id, Some(CONFIRM_EXPIRED), true)
                .await;
        };
        if pending.tg_user_id != profile.tg_user_id {
            tracing::warn!(
                tg_user_id = profile.tg_user_id,
                %pending_id,
                "бот: нажата кнопка чужого подтверждения"
            );
            return self
                .api
                .answer_callback_query(callback_id, Some(CONFIRM_NOT_FOUND), true)
                .await;
        }

        let title = pending
            .payload
            .get("title")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned();

        let outcome = confirm::confirm_pending(&self.pool, profile.id, pending_id).await?;
        match outcome {
            ConfirmOutcome::Created {
                task_id,
                calendar_sync,
            } => {
                tracing::info!(
                    %task_id,
                    calendar_sync,
                    tg_user_id = profile.tg_user_id,
                    "бот: голосовая задача подтверждена"
                );
                self.api
                    .answer_callback_query(callback_id, None, false)
                    .await?;
                let text = format!("{CONFIRM_CREATED}: «{title}»");
                match position {
                    Some((chat_id, message_id)) => {
                        self.api
                            .edit_message_text(chat_id, message_id, &text, None)
                            .await
                    }
                    None => self.api.send_message(chat_id, &text, None).await,
                }
            }
            ConfirmOutcome::AlreadyConfirmed { task_id } => {
                tracing::info!(
                    %task_id,
                    tg_user_id = profile.tg_user_id,
                    "бот: повторное подтверждение — задача уже есть"
                );
                self.api
                    .answer_callback_query(callback_id, Some(CONFIRM_ALREADY), false)
                    .await
            }
            ConfirmOutcome::Expired => {
                self.api
                    .answer_callback_query(callback_id, Some(CONFIRM_EXPIRED), true)
                    .await
            }
            ConfirmOutcome::NotFound => {
                self.api
                    .answer_callback_query(callback_id, Some(CONFIRM_NOT_FOUND), true)
                    .await
            }
        }
    }

    /// Нажатие «✏️ Изменить»: следующий текст пользователя — новая формулировка.
    pub(crate) async fn confirm_edit(
        &self,
        callback_id: &str,
        chat_id: i64,
        profile: &UserProfile,
        pending_id: Uuid,
    ) -> Result<(), AppError> {
        let Some(pending) = confirm::load_pending(&self.pool, pending_id).await? else {
            return self
                .api
                .answer_callback_query(callback_id, Some(CONFIRM_EXPIRED), true)
                .await;
        };
        if pending.tg_user_id != profile.tg_user_id {
            tracing::warn!(
                tg_user_id = profile.tg_user_id,
                %pending_id,
                "бот: нажата кнопка чужого подтверждения"
            );
            return self
                .api
                .answer_callback_query(callback_id, Some(CONFIRM_NOT_FOUND), true)
                .await;
        }
        if pending.edit_attempts() >= confirm::MAX_EDIT_ATTEMPTS {
            return self
                .api
                .answer_callback_query(callback_id, Some(CONFIRM_EDIT_LIMIT), true)
                .await;
        }

        confirm::mark_editing(&self.pool, pending_id, pending.edit_attempts()).await?;
        self.api
            .answer_callback_query(callback_id, None, false)
            .await?;
        self.api
            .send_message(chat_id, CONFIRM_EDIT_PROMPT, None)
            .await
    }

    /// Нажатие «🗑 Отменить»: подтверждение удаляется, задача не создаётся.
    pub(crate) async fn confirm_cancel(
        &self,
        callback_id: &str,
        chat_id: i64,
        position: Option<(i64, i32)>,
        profile: &UserProfile,
        pending_id: Uuid,
    ) -> Result<(), AppError> {
        let Some(pending) = confirm::load_pending(&self.pool, pending_id).await? else {
            return self
                .api
                .answer_callback_query(callback_id, Some(CONFIRM_EXPIRED), true)
                .await;
        };
        if pending.tg_user_id != profile.tg_user_id {
            tracing::warn!(
                tg_user_id = profile.tg_user_id,
                %pending_id,
                "бот: нажата кнопка чужого подтверждения"
            );
            return self
                .api
                .answer_callback_query(callback_id, Some(CONFIRM_NOT_FOUND), true)
                .await;
        }

        confirm::cancel_pending(&self.pool, profile.id, pending_id).await?;
        tracing::info!(
            %pending_id,
            tg_user_id = profile.tg_user_id,
            "бот: подтверждение отменено"
        );
        self.api
            .answer_callback_query(callback_id, Some(CONFIRM_CANCELLED), false)
            .await?;
        match position {
            Some((chat_id, message_id)) => {
                self.api
                    .edit_message_text(chat_id, message_id, CONFIRM_CANCELLED, None)
                    .await
            }
            // Сообщение недоступно (старое) — отвечаем новым, тишины не бывает.
            None => {
                self.api
                    .send_message(chat_id, CONFIRM_CANCELLED, None)
                    .await
            }
        }
    }

    /// Текст пользователя, ждущего правку: пересобрать поля подтверждения.
    async fn apply_pending_edit(
        &self,
        chat_id: i64,
        profile: &UserProfile,
        pending_id: Uuid,
        phrase: &str,
    ) -> Result<(), AppError> {
        match confirm::apply_edit(&self.pool, &self.config, profile.id, pending_id, phrase).await? {
            EditOutcome::Updated { attempt, title } => {
                tracing::info!(%pending_id, attempt, "бот: поля подтверждения пересобраны");
                let Some(updated) = confirm::load_pending(&self.pool, pending_id).await? else {
                    return self.api.send_message(chat_id, CONFIRM_EXPIRED, None).await;
                };
                let text = format!(
                    "{}\n\nПравка {attempt} из {}: «{title}»",
                    confirm::preview_text(&updated.payload),
                    confirm::MAX_EDIT_ATTEMPTS
                );
                self.api
                    .send_message(chat_id, &text, Some(&confirm::confirm_keyboard(pending_id)))
                    .await
            }
            EditOutcome::AttemptsExhausted => {
                tracing::info!(%pending_id, "бот: лимит повторных извлечений исчерпан");
                self.api
                    .send_message(chat_id, CONFIRM_EDIT_LIMIT, None)
                    .await
            }
            EditOutcome::NotFound => self.api.send_message(chat_id, CONFIRM_EXPIRED, None).await,
        }
    }

    /// Обработать текстовое сообщение (команду или обычный текст).
    async fn on_message(&self, message: &Message) -> Result<(), AppError> {
        let chat_id = message.chat.id.0;
        // В каналах и у анонимных администраторов отправителя нет: отвечать некому.
        let Some(from) = message.from.as_ref() else {
            tracing::debug!("бот: сообщение без отправителя — пропуск");
            return Ok(());
        };
        let tg_user_id = from.id.0 as i64;

        let text = match &message.kind {
            MessageKind::Common(common) => match &common.media_kind {
                MediaKind::Text(text) => text.text.as_str(),
                MediaKind::Voice(media) => {
                    return self
                        .intake_voice(chat_id, tg_user_id, AudioMeta::from_voice(&media.voice))
                        .await;
                }
                MediaKind::Audio(media) => {
                    return self
                        .intake_voice(chat_id, tg_user_id, AudioMeta::from_audio(&media.audio))
                        .await;
                }
                _ => "",
            },
            _ => "",
        };
        if text.is_empty() {
            return self
                .api
                .send_message(chat_id, help::NOT_A_COMMAND, None)
                .await;
        }

        // PWA-вход (0.6.0-1): deep-link /start pwa_<request_id> — бот присылает код.
        // До consent-гейта: это вход, а не данные.
        if let Some(payload) = text
            .strip_prefix("/start")
            .map(str::trim)
            .and_then(|arg| arg.strip_prefix("pwa_"))
        {
            let payload = payload.split_whitespace().next().unwrap_or("");
            return self.cmd_start_pwa(chat_id, tg_user_id, payload).await;
        }

        // PWA-вход: сообщение ровно из 6 цифр — fallback для слабых клавиатур
        // (ТЗ §3.5). До consent-гейта: подтверждение входа не читает данные.
        if let Some(code) = callbacks::text_code(text) {
            return self.pwa_code_fallback(chat_id, tg_user_id, code).await;
        }

        match classify(text) {
            Incoming::Command(command) => self.run_command(chat_id, tg_user_id, command).await,
            Incoming::UnknownCommand(name) => {
                tracing::debug!(command = name, tg_user_id, "бот: неизвестная команда");
                self.api
                    .send_message(chat_id, &help::unknown_command(name), None)
                    .await
            }
            Incoming::Text => {
                // Пользователь нажал «✏️ Изменить»: следующий текст — новая
                // формулировка задачи (P4-T5). Проверяем это до подсказки,
                // иначе правка превратилась бы в ответ «не команда».
                if let Some(pending) = confirm::find_editing(&self.pool, tg_user_id).await? {
                    let Some(profile) = self.require_consent(chat_id, tg_user_id).await? else {
                        return Ok(());
                    };
                    return self
                        .apply_pending_edit(chat_id, &profile, pending.id, text)
                        .await;
                }
                self.api
                    .send_message(chat_id, help::NOT_A_COMMAND, None)
                    .await
            }
        }
    }

    /// Голосовое/аудио сообщение: принять в приватное хранилище (P4-T2).
    ///
    /// Без сконфигурированного хранилища отвечает прежней подсказкой: тишины
    /// не бывает ни в одном режиме. Отказ по лимитам (размер/длительность/тип)
    /// приходит из приёмника и уходит пользователю понятным текстом.
    async fn intake_voice(
        &self,
        chat_id: i64,
        tg_user_id: i64,
        meta: AudioMeta,
    ) -> Result<(), AppError> {
        let (Some(store), Some(files)) = (self.storage.as_ref(), self.files.as_ref()) else {
            return self.cmd_voice(chat_id).await;
        };

        let profile = self.profile(tg_user_id).await?;
        match intake::accept_bot(
            &self.pool,
            store.as_ref(),
            files.as_ref(),
            profile.id,
            tg_user_id,
            &meta,
        )
        .await
        {
            Ok(accepted) => {
                let text = if accepted.duplicate {
                    "Это аудио уже принято."
                } else {
                    VOICE_ACCEPTED
                };
                self.api.send_message(chat_id, text, None).await
            }
            Err(err) => {
                tracing::warn!(error = %err, tg_user_id, "бот: голосовое сообщение не принято");
                self.api
                    .send_message(chat_id, err.user_message(), None)
                    .await
            }
        }
    }

    /// Выполнить команду.
    async fn run_command(
        &self,
        chat_id: i64,
        tg_user_id: i64,
        command: Command,
    ) -> Result<(), AppError> {
        match command {
            Command::Start => self.cmd_start(chat_id, tg_user_id).await,
            Command::Help => self.cmd_help(chat_id).await,
            Command::Voice => self.cmd_voice(chat_id).await,
            Command::Tasks => match self.require_consent(chat_id, tg_user_id).await? {
                Some(profile) => self.cmd_tasks(chat_id, &profile).await,
                None => Ok(()),
            },
            Command::Settings => match self.require_consent(chat_id, tg_user_id).await? {
                Some(profile) => self.cmd_settings(chat_id, &profile).await,
                None => Ok(()),
            },
            Command::Calendar => match self.require_consent(chat_id, tg_user_id).await? {
                Some(profile) => self.cmd_calendar(chat_id, &profile).await,
                None => Ok(()),
            },
        }
    }

    /// Кнопки PWA-входа (0.6.0-1, ТЗ §3.5): подтверждение/отмена входа
    /// и отзыв устройства. Проверка до consent-гейта — это сам вход,
    /// а не данные.
    pub(crate) async fn pwa_callback(
        &self,
        callback_id: &str,
        chat_id: i64,
        position: Option<(i64, i32)>,
        action: CallbackAction,
        profile: UserProfile,
    ) -> Result<(), AppError> {
        let tg_user_id = profile.tg_user_id;
        let pool = &self.pool;
        match action {
            CallbackAction::PwaApprove { request_id } => {
                let row =
                    sqlx::query("SELECT status, expires_at FROM pwa_login_requests WHERE id = $1")
                        .bind(request_id)
                        .fetch_optional(pool)
                        .await?;
                let Some(row) = row else {
                    return self
                        .api
                        .answer_callback_query(callback_id, Some("Запрос устарел"), true)
                        .await;
                };
                let status: String = sqlx::Row::get(&row, "status");
                let expires_at: chrono::DateTime<chrono::Utc> = sqlx::Row::get(&row, "expires_at");
                if status != "pending" {
                    return self
                        .api
                        .answer_callback_query(callback_id, Some("Уже обработано"), false)
                        .await;
                }
                if expires_at <= chrono::Utc::now() {
                    return self
                        .api
                        .answer_callback_query(callback_id, Some("Запрос устарел"), true)
                        .await;
                }
                let updated = sqlx::query(
                    "UPDATE pwa_login_requests SET status = 'approved', tg_user_id = $1, approved_at = now() \
                     WHERE id = $2 AND status = 'pending'",
                )
                .bind(tg_user_id)
                .bind(request_id)
                .execute(pool)
                .await?;
                if updated.rows_affected() == 0 {
                    return self
                        .api
                        .answer_callback_query(callback_id, Some("Уже обработано"), false)
                        .await;
                }
                self.edit_pwa_message(
                    position,
                    chat_id,
                    "✅ Вход подтверждён. Возвращайтесь в приложение.",
                )
                .await?;
                self.api
                    .answer_callback_query(callback_id, Some("Вход подтверждён"), false)
                    .await
            }
            CallbackAction::PwaReject { request_id } => {
                let row = sqlx::query("SELECT status FROM pwa_login_requests WHERE id = $1")
                    .bind(request_id)
                    .fetch_optional(pool)
                    .await?;
                let Some(row) = row else {
                    return self
                        .api
                        .answer_callback_query(callback_id, Some("Запрос устарел"), true)
                        .await;
                };
                let status: String = sqlx::Row::get(&row, "status");
                if status != "pending" {
                    return self
                        .api
                        .answer_callback_query(callback_id, Some("Уже обработано"), false)
                        .await;
                }
                let updated = sqlx::query(
                    "UPDATE pwa_login_requests SET status = 'rejected' \
                     WHERE id = $1 AND status = 'pending'",
                )
                .bind(request_id)
                .execute(pool)
                .await?;
                if updated.rows_affected() == 0 {
                    return self
                        .api
                        .answer_callback_query(callback_id, Some("Уже обработано"), false)
                        .await;
                }
                self.edit_pwa_message(
                    position,
                    chat_id,
                    "❌ Вход отменён. Запрос в приложении можно повторить.",
                )
                .await?;
                self.api
                    .answer_callback_query(callback_id, Some("Вход отменён"), false)
                    .await
            }
            CallbackAction::PwaRevoke { device_id } => {
                let row = sqlx::query(
                    "SELECT revoked_at FROM pwa_devices WHERE id = $1 AND user_id = $2",
                )
                .bind(device_id)
                .bind(profile.id)
                .fetch_optional(pool)
                .await?;
                let Some(row) = row else {
                    return self
                        .api
                        .answer_callback_query(callback_id, Some("Устройство не найдено"), true)
                        .await;
                };
                let revoked_at: Option<chrono::DateTime<chrono::Utc>> =
                    sqlx::Row::get(&row, "revoked_at");
                if revoked_at.is_some() {
                    return self
                        .api
                        .answer_callback_query(callback_id, Some("Уже отозвано"), true)
                        .await;
                }
                sqlx::query(
                    "UPDATE pwa_devices SET revoked_at = now() \
                     WHERE id = $1 AND revoked_at IS NULL",
                )
                .bind(device_id)
                .execute(pool)
                .await?;
                self.edit_pwa_message(
                    position,
                    chat_id,
                    "Устройство отозвано. Если это были не вы — смените пароль Telegram \
                     и проверьте активные сессии.",
                )
                .await?;
                self.api
                    .answer_callback_query(callback_id, Some("Устройство отозвано"), false)
                    .await
            }
            _ => Ok(()),
        }
    }

    /// Редактирует сообщение с кнопками PWA-входа либо отправляет новое,
    /// если сообщение недоступно (старое/инaccessible).
    async fn edit_pwa_message(
        &self,
        position: Option<(i64, i32)>,
        chat_id: i64,
        text: &str,
    ) -> Result<(), AppError> {
        if let Some((_, message_id)) = position {
            self.api
                .edit_message_text(chat_id, message_id, text, None)
                .await
        } else {
            self.api.send_message(chat_id, text, None).await
        }
    }

    /// Fallback §3.5: сообщение ровно из 6 цифр — подтверждение входа по коду.
    ///
    /// Нашёл активный pending-запрос с таким кодом (≤10 мин) — тот же финал,
    /// что и по кнопке. Не нашёл — неудача в счётчике (5/час/пользователь).
    pub(crate) async fn pwa_code_fallback(
        &self,
        chat_id: i64,
        tg_user_id: i64,
        code: &str,
    ) -> Result<(), AppError> {
        let pool = &self.pool;
        let row = sqlx::query(
            "SELECT id FROM pwa_login_requests \
             WHERE code = $1 AND status = 'pending' \
               AND expires_at > now() \
               AND created_at > now() - interval '10 minutes' \
             ORDER BY created_at DESC LIMIT 1",
        )
        .bind(code)
        .fetch_optional(pool)
        .await?;

        if let Some(row) = row {
            let request_id: uuid::Uuid = sqlx::Row::get(&row, "id");
            let updated = sqlx::query(
                "UPDATE pwa_login_requests SET status = 'approved', tg_user_id = $1, approved_at = now() \
                 WHERE id = $2 AND status = 'pending' AND expires_at > now()",
            )
            .bind(tg_user_id)
            .bind(request_id)
            .execute(pool)
            .await?;
            if updated.rows_affected() == 0 {
                // Запрос успел встать в approved между SELECT и UPDATE — это
                // успех, не неудача.
                return self
                    .api
                    .send_message(chat_id, "✅ Вход подтверждён", None)
                    .await;
            }
            return self
                .api
                .send_message(chat_id, "✅ Вход подтверждён", None)
                .await;
        }

        // Нет активного запроса — неудачная попытка в счётчике.
        let subject = format!("uid:{tg_user_id}");
        if let Some(client) = self.redis.as_ref() {
            match crate::ratelimit::check_with(
                client,
                crate::ratelimit::Scope::PwaCodeFallback,
                &subject,
            )
            .await
            {
                crate::ratelimit::Decision::Limited { .. } => {
                    return self
                        .api
                        .send_message(chat_id, "Слишком много попыток, попробуйте позже.", None)
                        .await;
                }
                crate::ratelimit::Decision::Allowed { .. }
                | crate::ratelimit::Decision::FailOpen => {}
            }
        }
        self.api
            .send_message(chat_id, "Код не найден или устарел.", None)
            .await
    }
}

impl UpdateHandler for Dispatcher {
    fn handle(&self, update: Update) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(async move {
            // P9-T2: счётчик принятых апдейтов (`TelegramUpdatesSilent`). Считаем
            // здесь, а не в webhook-маршруте: сюда приходят апдейты из обоих
            // источников (webhook и polling), и это единственная общая точка.
            crate::metrics::record_telegram_updates(1);

            let outcome = match &update.kind {
                UpdateKind::Message(message) => self.on_message(message).await,
                UpdateKind::CallbackQuery(query) => self.on_callback(query).await,
                UpdateKind::Error(err) => {
                    // Апдейт не разобрался teloxide: логируем и продолжаем жить.
                    tracing::warn!(error = %err, "бот: апдейт не разобран");
                    Ok(())
                }
                other => {
                    tracing::debug!(
                        kind = kind_name(other),
                        "бот: тип апдейта не обрабатывается в v1"
                    );
                    Ok(())
                }
            };

            if let Err(err) = outcome {
                // Падать нельзя: webhook уже ответил 200, отказ пользователю
                // уходит сообщением, а подробности — в лог.
                tracing::warn!(
                    error = %err,
                    update_id = update.id.0,
                    "бот: апдейт обработан с ошибкой"
                );
            }
        })
    }
}

/// Имя варианта апдейта — для логов (в `Debug` может быть PII переписки).
///
/// Перечисление помечено `#[non_exhaustive]`, поэтому незнакомые варианты
/// сводятся к `other`: логи не должны ломаться при обновлении teloxide.
fn kind_name(kind: &UpdateKind) -> &'static str {
    match kind {
        UpdateKind::Message(_) | UpdateKind::BusinessMessage(_) => "message",
        UpdateKind::EditedMessage(_) | UpdateKind::EditedBusinessMessage(_) => "edited_message",
        UpdateKind::ChannelPost(_) | UpdateKind::EditedChannelPost(_) => "channel_post",
        UpdateKind::CallbackQuery(_) => "callback_query",
        UpdateKind::InlineQuery(_) => "inline_query",
        UpdateKind::ChatMember(_) | UpdateKind::MyChatMember(_) => "chat_member",
        UpdateKind::Error(_) => "error",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser as _;

    use super::*;

    #[test]
    fn classify_understands_commands_and_bot_suffix() {
        assert_eq!(classify("/start"), Incoming::Command(Command::Start));
        assert_eq!(classify("/HELP"), Incoming::Command(Command::Help));
        assert_eq!(
            classify("/tasks@planner_bot"),
            Incoming::Command(Command::Tasks)
        );
        assert_eq!(
            classify("/tasks 5 подробно"),
            Incoming::Command(Command::Tasks),
            "аргументы команды не мешают разбору"
        );
        assert_eq!(
            classify("  /calendar  "),
            Incoming::Command(Command::Calendar)
        );
    }

    #[test]
    fn classify_separates_unknown_commands_from_plain_text() {
        assert_eq!(classify("/неттакой"), Incoming::UnknownCommand("/неттакой"));
        assert_eq!(classify("привет"), Incoming::Text);
        assert_eq!(classify(""), Incoming::Text);
        assert_eq!(classify("/"), Incoming::Text);
        assert_eq!(classify("2/3 задачи готовы"), Incoming::Text);
    }

    #[test]
    fn links_are_built_from_mini_app_url() {
        let config = Config::parse_from([
            "plannir",
            "--database-url",
            "postgres://localhost/planner",
            "--mini-app-url",
            "https://planner.example.com/",
        ]);
        let links = Links::from_config(&config);
        assert_eq!(
            links.mini_app.as_deref(),
            Some("https://planner.example.com"),
            "хвостовой слеш убирается"
        );
        assert_eq!(
            links.policy.as_deref(),
            Some("https://planner.example.com/privacy-policy")
        );

        let config =
            Config::parse_from(["plannir", "--database-url", "postgres://localhost/planner"]);
        let links = Links::from_config(&config);
        assert!(
            links.mini_app.is_none() && links.policy.is_none(),
            "без MINI_APP_URL ссылок нет — сообщения не содержат битых адресов"
        );
    }
}
