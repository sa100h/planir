//! `/tasks` и инлайн-действия над задачами (ТЗ §7, §12).
//!
//! Список — тот же, что в Mini App: `repo::list` с `limit = 5`, порядок
//! репозитория (статус по цепочке → срок → приоритет → создание → id).
//!
//! Каждое действие начинается с чтения задачи **по владельцу**:
//! `repo::get(pool, user_id, task_id)`. Идентификатор приходит из
//! `callback_data`, а это данные клиента — их можно подделать, поэтому чужой или
//! несуществующий id получает один и тот же ответ «задача не найдена», без
//! изменений в БД и без намёка на существование чужой задачи.

mod render;
pub use render::*;

use uuid::Uuid;

use super::{Dispatcher, TASKS_IN_LIST};
use crate::calendar::sync;
use crate::error::AppError;
use crate::reminders;
use crate::tasks::repo::{self, TaskFilter, TaskRepoError};
use crate::tasks::{Task, TaskStatus};
use crate::users::UserProfile;
use crate::voice::confirm::{self, ConfirmOutcome, EditOutcome};
use crate::voice::intake::{self, AudioMeta};

/// Отказ: задача не найдена **или** принадлежит другому пользователю — ответ
/// один и тот же, чтобы по тексту нельзя было узнать о чужой задаче.
pub(crate) const NOT_FOUND: &str = "Задача не найдена";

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

impl Dispatcher {
    /// `/tasks`: пять ближайших задач.
    pub(crate) async fn cmd_tasks(
        &self,
        chat_id: i64,
        profile: &UserProfile,
    ) -> Result<(), AppError> {
        let tasks = self.nearest(profile).await?;
        let text = render_list(&tasks, &self.links, profile.tz_offset_minutes);
        self.api
            .send_message(chat_id, &text, Some(&keyboard(&tasks)))
            .await
    }

    /// Показать список заново (кнопка «к списку»).
    pub(crate) async fn tasks_show(
        &self,
        callback_id: &str,
        chat_id: i64,
        position: Option<(i64, i32)>,
        profile: &UserProfile,
    ) -> Result<(), AppError> {
        self.api
            .answer_callback_query(callback_id, None, false)
            .await?;
        self.repaint_list(chat_id, position, profile).await
    }

    /// Подробности задачи: чужой id — отказ.
    pub(crate) async fn task_details(
        &self,
        callback_id: &str,
        chat_id: i64,
        position: Option<(i64, i32)>,
        profile: &UserProfile,
        task_id: Uuid,
    ) -> Result<(), AppError> {
        let Some(task) = self.owned_task(profile, task_id).await? else {
            tracing::warn!(
                tg_user_id = profile.tg_user_id,
                %task_id,
                "бот: подробности чужой или несуществующей задачи"
            );
            return self
                .api
                .answer_callback_query(callback_id, Some(NOT_FOUND), true)
                .await;
        };

        self.api
            .answer_callback_query(callback_id, None, false)
            .await?;
        let text = render_details(&task, profile.tz_offset_minutes);
        match position {
            Some((chat_id, message_id)) => {
                self.api
                    .edit_message_text(chat_id, message_id, &text, Some(&details_keyboard()))
                    .await
            }
            None => {
                self.api
                    .send_message(chat_id, &text, Some(&details_keyboard()))
                    .await
            }
        }
    }

    /// Смена статуса кнопкой: проверяем владельца, потом машину переходов.
    pub(crate) async fn task_set_status(
        &self,
        callback_id: &str,
        chat_id: i64,
        position: Option<(i64, i32)>,
        profile: &UserProfile,
        task_id: Uuid,
        status: TaskStatus,
    ) -> Result<(), AppError> {
        let Some(task) = self.owned_task(profile, task_id).await? else {
            tracing::warn!(
                tg_user_id = profile.tg_user_id,
                %task_id,
                "бот: смена статуса по чужой или несуществующей задаче"
            );
            return self
                .api
                .answer_callback_query(callback_id, Some(NOT_FOUND), true)
                .await;
        };

        match repo::set_status(&self.pool, profile.id, task_id, status).await {
            Ok(Some(updated)) => {
                // P6-T1: напоминание живёт вместе со статусом задачи.
                reminders::reschedule_logged(
                    &self.pool,
                    profile.id,
                    &updated,
                    profile.reminder_offset_min,
                    profile.notify_enabled,
                )
                .await;
                // P5-T5c: статус пишется в `STATUS` события (`ics.rs`), поэтому
                // смена статуса ставит синхронизацию — тот же триггер, что у
                // голосового подтверждения. Дебаунс и отсутствие подключения
                // отработаны внутри `enqueue_sync`.
                sync::enqueue_sync_logged(&self.pool, profile.id, Some(task_id)).await;
                let toast = format!("Статус: {}", status_ru(status));
                self.api
                    .answer_callback_query(callback_id, Some(&toast), false)
                    .await?;
                self.repaint_list(chat_id, position, profile).await
            }
            // Задачу удалили между проверкой и изменением.
            Ok(None) => {
                self.api
                    .answer_callback_query(callback_id, Some(NOT_FOUND), true)
                    .await
            }
            // Запрещённый переход: БД не тронута, объясняем словами.
            Err(TaskRepoError::Domain(_)) => {
                let toast = format!(
                    "Нельзя: задача {} → {}",
                    status_ru(task.status),
                    status_ru(status)
                );
                self.api
                    .answer_callback_query(callback_id, Some(&toast), true)
                    .await
            }
            Err(TaskRepoError::Database(err)) => Err(AppError::Database(err)),
        }
    }

    /// Удаление кнопкой: чужой id — отказ, своя задача — удаляется.
    pub(crate) async fn task_delete(
        &self,
        callback_id: &str,
        chat_id: i64,
        position: Option<(i64, i32)>,
        profile: &UserProfile,
        task_id: Uuid,
    ) -> Result<(), AppError> {
        // Считываем задачу до удаления: чужая или несуществующая — отказ, а
        // `repo::delete` возвращает только флаг. Привязка к календарю здесь не
        // важна: синхронизацию ставим всегда, а «сироту» в календаре убирает
        // фаза pull.
        let task = self.owned_task(profile, task_id).await?;
        if task.is_none() {
            tracing::warn!(
                tg_user_id = profile.tg_user_id,
                %task_id,
                "бот: удаление чужой или несуществующей задачи"
            );
            return self
                .api
                .answer_callback_query(callback_id, Some(NOT_FOUND), true)
                .await;
        }

        let deleted = repo::delete(&self.pool, profile.id, task_id)
            .await
            .map_err(repo_error)?;
        if !deleted {
            return self
                .api
                .answer_callback_query(callback_id, Some(NOT_FOUND), true)
                .await;
        }

        self.api
            .answer_callback_query(callback_id, Some("Задача удалена"), false)
            .await?;
        // P5-T5c: задача могла иметь событие в календаре. Фаза pull синхронизации
        // убирает «сирот»: как только задача ушла каскадом, её удалённое событие
        // с маркером находим в листинге и удаляем. Триггер — тот же, что у
        // голосового подтверждения; проверять срок незачем: прогон сам решает,
        // что удалять.
        sync::enqueue_sync_logged(&self.pool, profile.id, Some(task_id)).await;
        self.repaint_list(chat_id, position, profile).await
    }

    /// Перерисовать список: правим сообщение с кнопкой, а если оно недоступно
    /// (старое) — отправляем новое.
    async fn repaint_list(
        &self,
        chat_id: i64,
        position: Option<(i64, i32)>,
        profile: &UserProfile,
    ) -> Result<(), AppError> {
        let tasks = self.nearest(profile).await?;
        let text = render_list(&tasks, &self.links, profile.tz_offset_minutes);
        match position {
            Some((chat_id, message_id)) => {
                self.api
                    .edit_message_text(chat_id, message_id, &text, Some(&keyboard(&tasks)))
                    .await
            }
            None => {
                self.api
                    .send_message(chat_id, &text, Some(&keyboard(&tasks)))
                    .await
            }
        }
    }

    /// Пять ближайших задач пользователя (порядок — как в списке Mini App).
    async fn nearest(&self, profile: &UserProfile) -> Result<Vec<Task>, AppError> {
        let filter = TaskFilter {
            limit: TASKS_IN_LIST,
            ..TaskFilter::default()
        };
        let slice = repo::list(&self.pool, profile.id, &filter)
            .await
            .map_err(repo_error)?;
        Ok(slice.tasks)
    }

    /// Задача **этого** пользователя по id из callback-данных. `None` — нет
    /// такой или она чужая (различия наружу не показываем).
    async fn owned_task(
        &self,
        profile: &UserProfile,
        task_id: Uuid,
    ) -> Result<Option<Task>, AppError> {
        repo::get(&self.pool, profile.id, task_id)
            .await
            .map_err(repo_error)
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
    pub(crate) async fn apply_pending_edit(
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
    /// Голосовое/аудио сообщение: принять в приватное хранилище (P4-T2).
    ///
    /// Без сконфигурированного хранилища отвечает прежней подсказкой: тишины
    /// не бывает ни в одном режиме. Отказ по лимитам (размер/длительность/тип)
    /// приходит из приёмника и уходит пользователю понятным текстом.
    pub(crate) async fn intake_voice(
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

    /// Текстовый захват (0.8.0-1, §3.1): разбор текстового сообщения как задачи.
    ///
    /// Отвечает за весь путь: consent → rate limit → extraction → confirmation UI.
    /// В отличие от голоса, не использует S3/STT — только DateParser + LlmExtractor.
    pub(crate) async fn intake_text(
        &self,
        chat_id: i64,
        tg_user_id: i64,
        text: &str,
        is_forwarded: bool,
    ) -> Result<(), AppError> {
        // 1. Проверка согласия (как у голоса).
        let Some(profile) = self.require_consent(chat_id, tg_user_id).await? else {
            return Ok(());
        };

        // 2. Rate limiting (20 сообщений / 5 минут).
        if let Some(redis_client) = self.redis.as_ref() {
            use crate::ratelimit::{Decision, Scope, check_with};
            let key = format!("uid:{}", tg_user_id);
            match check_with(redis_client, Scope::TextIntake, &key).await {
                Decision::Allowed { .. } => {} // Лимит не превышен.
                Decision::Limited { .. } | Decision::FailOpen => {
                    // Лимит превышен или fail-open — ответ без вызова LLM.
                    return self
                        .api
                        .send_message(chat_id, "⏱ Слишком часто. Попробуйте позже.", None)
                        .await;
                }
            }
        } else {
            // Redis недоступен — fail-open, пропускаем без лимита.
            tracing::debug!("бот: Redis недоступен, текстовый захват без лимита");
        }

        // 3. Короткий текст (< 3 символов) — подсказка, без LLM.
        let trimmed = text.trim();
        if trimmed.chars().count() < 3 {
            return self
                .api
                .send_message(
                    chat_id,
                    "Сообщение слишком короткое. Пришлите задачу подробнее.",
                    None,
                )
                .await;
        }

        // 4. Extraction: DateParser + LlmExtractor (или деградация).
        use crate::voice::extract::{DateParser, LlmExtractor, from_transcript};
        use chrono::Utc;

        let tz_offset = profile.tz_offset_minutes;
        let now = Utc::now();
        let parser = DateParser::new(now, tz_offset);

        let extraction = match self.config.extract_provider {
            crate::voice::extract::ExtractProviderKind::Llm => {
                // LLM-провайдер настроен — используем LlmExtractor.
                let extractor = LlmExtractor::from_config(&self.config);
                extractor.extract(trimmed, &parser).await
            }
            _ => {
                // Деградация: from_transcript + DateParser.
                from_transcript(trimmed)
            }
        };

        // 5. pending_payload + confirmation UI.
        use crate::voice::confirm::{self, confirm_keyboard, preview_text};
        use serde_json::json;

        let mut payload = confirm::pending_payload(trimmed, &extraction, tz_offset);

        // Добавляем метаданные источника.
        payload["source"] = json!("text");
        payload["is_forwarded"] = json!(is_forwarded);

        // Сохраняем pending.
        let pending = match confirm::save_pending(
            &self.pool,
            profile.id,
            profile.tg_user_id,
            "private",
            &payload,
            30, // TTL 30 минут.
        )
        .await
        {
            Ok(p) => p,
            Err(err) => {
                tracing::warn!(error = %err, "бот: не удалось сохранить pending для текста");
                return Err(AppError::Internal);
            }
        };

        // 6. Превью-текст с учётом источника.
        let mut preview = preview_text(&payload);

        // Заменяем шапку в зависимости от источника.
        if is_forwarded {
            preview = preview.replace(
                "🎤 Разобрал голосовое:",
                "📝 Разобрал сообщение:\n📩 Пересланное сообщение:",
            );
        } else {
            preview = preview.replace("🎤 Разобрал голосовое:", "📝 Разобрал сообщение:");
        }

        // 7. Отправляем превью с клавиатурой подтверждения.
        let keyboard = confirm_keyboard(pending.id);
        self.api
            .send_message(chat_id, &preview, Some(&keyboard))
            .await
    }
}

/// Ошибка репозитория в боте: сбой БД — как есть.
///
/// По контракту [`repo::list`] и [`repo::get`] доменных отказов у бота быть не
/// может (курсор бот не передаёт, владелец проверен). Если такой отказ всё-таки
/// пришёл — это рассинхрон кода и схемы: пишем в лог как внутреннюю ошибку,
/// пользователю показывать нечего.
fn repo_error(err: TaskRepoError) -> AppError {
    match err {
        TaskRepoError::Database(err) => AppError::Database(err),
        TaskRepoError::Domain(err) => {
            tracing::error!(error = %err, "бот: доменный отказ в операции без домена");
            AppError::Internal
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::MAX_CALLBACK_DATA;
    use super::*;
    use crate::bot::handlers::Links;
    use crate::bot::handlers::callbacks::CallbackAction;
    use chrono::{DateTime, TimeZone as _, Utc};

    fn task(status: TaskStatus, due: Option<DateTime<Utc>>, title: &str) -> Task {
        Task {
            id: Uuid::parse_str("6f1a1c9e-3b1e-4a5a-9c7d-2b0f4e6a8c11").expect("uuid"),
            user_id: Uuid::nil(),
            title: title.to_owned(),
            description: None,
            due_at: due,
            due_has_time: due.is_some(),
            start_at: None,
            start_has_time: false,
            recurrence_rule: None,
            recurrence_mode: crate::tasks::domain::RecurrenceMode::default(),
            series_id: None,
            recurrence_spawned_id: None,
            subtask_counts: None,
            remind_at: None,
            status,
            priority: 1,
            tags: Vec::new(),
            priorities: Vec::new(),
            created_at: Utc.with_ymd_and_hms(2026, 10, 1, 9, 0, 0).unwrap(),
            updated_at: Utc.with_ymd_and_hms(2026, 10, 1, 9, 0, 0).unwrap(),
        }
    }

    #[test]
    fn every_status_has_icon_and_readable_name() {
        for status in TaskStatus::ALL {
            assert!(!status_icon(status).is_empty());
            assert!(!status_ru(status).is_empty());
            // Кнопка есть ровно там, где есть следующий статус.
            assert_eq!(status_button(status).is_some(), status.next().is_some());
        }
    }

    #[test]
    fn list_line_contains_status_due_and_title() {
        let due = Utc.with_ymd_and_hms(2026, 10, 12, 14, 0, 0).unwrap();
        let text = line(&task(TaskStatus::Todo, Some(due), "Позвонить в банк"), 0);
        assert!(text.starts_with("📌"), "значок статуса: {text}");
        assert!(text.contains("12.10 14:00 UTC"), "срок: {text}");
        assert!(text.contains("Позвонить в банк"));

        // В таймзоне профиля срок переводится (10:00 UTC → 13:00 при +180).
        let text = line(&task(TaskStatus::Todo, Some(due), "Позвонить в банк"), 180);
        assert!(text.contains("12.10 17:00"), "срок: {text}");
        assert!(!text.contains("UTC"), "срок: {text}");

        let text = line(&task(TaskStatus::Backlog, None, "Почитать"), 0);
        assert!(text.contains("без срока"));
    }

    #[test]
    fn date_only_task_renders_date_without_time() {
        let due = Utc.with_ymd_and_hms(2026, 10, 12, 0, 0, 0).unwrap();
        let mut t = task(TaskStatus::Todo, Some(due), "Позвонить в банк");
        t.due_has_time = false;
        let text = line(&t, 180);
        assert!(text.contains("12.10"), "срок: {text}");
        assert!(!text.contains("03:00"), "время без времени: {text}");
        assert!(!text.contains("00:00"), "время без времени: {text}");
    }

    #[test]
    fn long_title_is_truncated_at_character_boundary() {
        let long = "я".repeat(TITLE_LIMIT + 50);
        let text = line(&task(TaskStatus::Doing, None, &long), 0);
        assert!(text.contains('…'));
        assert_eq!(
            text.matches('я').count(),
            TITLE_LIMIT - 1,
            "обрезаем по символам, не по байтам"
        );
    }

    #[test]
    fn empty_list_suggests_mini_app_and_has_no_buttons() {
        let links = Links {
            policy: None,
            mini_app: Some("https://planner.example.com".to_owned()),
        };
        let text = empty_list(&links);
        assert!(text.contains("https://planner.example.com"));
        assert!(
            keyboard(&[]).inline_keyboard.is_empty(),
            "кнопок-призраков нет"
        );
    }

    #[test]
    fn keyboard_offers_next_status_only_where_it_exists() {
        let mut first = task(TaskStatus::Todo, None, "Первая");
        first.id = Uuid::parse_str("11111111-2222-3333-4444-555555555555").expect("uuid");
        let mut second = task(TaskStatus::Done, None, "Вторая");
        second.id = Uuid::parse_str("99999999-8888-7777-6666-555555555555").expect("uuid");
        let tasks = vec![first, second];

        let markup = keyboard(&tasks);
        assert_eq!(
            markup.inline_keyboard.len(),
            1,
            "у закрытой задачи клавиатуры нет — рядов только у открытых: {markup:?}"
        );
        let callback_data: Vec<String> = markup
            .inline_keyboard
            .iter()
            .flatten()
            .filter_map(|button| match &button.kind {
                teloxide::types::InlineKeyboardButtonKind::CallbackData(data) => Some(data.clone()),
                _ => None,
            })
            .collect();

        let status_buttons: Vec<&String> = callback_data
            .iter()
            .filter(|data| data.starts_with("tk:s:"))
            .collect();
        assert_eq!(
            status_buttons,
            vec![
                &CallbackAction::TaskStatus {
                    task_id: tasks[0].id,
                    status: TaskStatus::Doing
                }
                .encode()
            ],
            "кнопка статуса ровно одна — у todo, у done шага вперёд нет"
        );
        for task_id in [tasks[0].id, tasks[1].id] {
            if task_id == tasks[0].id {
                continue; // открытая — имеет подробности/статус/удаление
            }
            assert!(
                !callback_data
                    .iter()
                    .any(|data| data.contains(&task_id.to_string())),
                "закрытая задача ({task_id}) не должна получить ни одной кнопки: {callback_data:?}"
            );
        }
        for data in callback_data {
            assert!(
                data.len() <= MAX_CALLBACK_DATA,
                "«{data}» не влезает в callback_data"
            );
        }
    }

    #[test]
    fn closed_task_keyboard_offers_no_buttons() {
        for status in [TaskStatus::Done, TaskStatus::Canceled] {
            let t = task(status, None, "Закрытая");
            let markup = keyboard(&[t]);
            assert!(
                markup.inline_keyboard.is_empty(),
                "Закрытая задача ({status:?}) не должна давать кнопок вообще: {markup:?}"
            );
        }
    }

    #[test]
    fn details_show_description_tags_and_id() {
        let mut sample = task(TaskStatus::Doing, None, "Собрать отчёт");
        sample.description = Some("Сначала цифры, потом текст".to_owned());
        sample.tags = vec!["работа".to_owned(), "важное".to_owned()];
        sample.priority = 3;
        let text = render_details(&sample, 0);
        assert!(text.contains("в работе"));
        assert!(text.contains("работа, важное"));
        assert!(text.contains("Сначала цифры"));
        assert!(
            text.contains(&sample.id.to_string()),
            "id нужен для Mini App"
        );
        assert!(text.contains("Приоритет: 3"));

        let text = render_details(&task(TaskStatus::Todo, None, "Пустая"), 0);
        assert!(text.contains("Описание пустое"));
    }
}
