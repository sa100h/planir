//! Уведомление владельцу (§8): кнопки «Взять»/«Отклонить»/«Уточнить» у
//! уведомления о заявке и редактирование сообщения после действия.

use super::Dispatcher;
use crate::admin::{self, ACTION_FEEDBACK_UPDATE, AuditEntry};
use crate::bot::callback_data::CallbackAction;
use crate::error::AppError;
use crate::feedback::FeedbackStatus;
use crate::feedback::dto::OwnerNotification;
use crate::feedback::notify;
use crate::feedback::repo as feedback_repo;
use crate::users::UserProfile;

/// Группа fb-кнопок уведомления владельцу (§8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FeedbackActionKind {
    Take,
    Reject,
    Ask,
}

impl Dispatcher {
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
}
