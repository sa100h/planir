//! PWA-вход (0.6.0-1, ТЗ §3.5): deep-link `/start pwa_<id>` (код и кнопки
//! «Войти»/«Отмена»), колбэки подтверждения/отмены/отзыва устройства и fallback
//! по 6-значному коду из текста (слабые клавиатуры). Проверка до consent-гейта —
//! это сам вход, а не данные.

use teloxide::types::{InlineKeyboardButton, InlineKeyboardMarkup};

use super::Dispatcher;
use crate::bot::callback_data::CallbackAction;
use crate::error::AppError;
use crate::users::UserProfile;

/// Строка заявки на вход.
struct LoginRequestRow {
    code: String,
    status: String,
    device_name: String,
    created_ip: Option<String>,
    expires_at: chrono::DateTime<chrono::Utc>,
}

impl Dispatcher {
    /// Deep link `/start pwa_<request_id>` (ТЗ §3.5): показать код заявки на вход.
    ///
    /// Сообщение содержит 6-значный код, имя устройства, IP запроса и две
    /// кнопки — «Войти» (pwa:ok) и «Отмена» (pwa:no). Запрос, которого уже нет
    /// или который истёк, — сообщение об устаревании без кнопок.
    pub(crate) async fn cmd_start_pwa(
        &self,
        chat_id: i64,
        _tg_user_id: i64,
        arg: &str,
    ) -> Result<(), AppError> {
        let request_id = arg
            .strip_prefix("pwa_")
            .and_then(|id| uuid::Uuid::parse_str(id).ok());
        let Some(request_id) = request_id else {
            return self
                .api
                .send_message(
                    chat_id,
                    "Некорректная ссылка для входа. Откройте приложение и попробуйте снова.",
                    None,
                )
                .await;
        };

        let row = self.load_login_request(request_id).await?;
        let usable = row.filter(|r| r.status == "pending" && r.expires_at > chrono::Utc::now());
        let Some(row) = usable else {
            return self
                .api
                .send_message(
                    chat_id,
                    "Запрос на вход устарел. Откройте приложение и попробуйте снова.",
                    None,
                )
                .await;
        };

        let mut text = String::from("Вход в приложение «Планир»\n\nКод подтверждения: ");
        text.push_str(&row.code);
        text.push('\n');
        if !row.device_name.is_empty() {
            text.push_str(&format!("Устройство: {}\n", row.device_name));
        }
        text.push_str(
            "Нажмите «Войти», если это вы. Код должен совпадать с тем, что показан в приложении.\n",
        );
        if let Some(ip) = row.created_ip.as_deref() {
            text.push_str(&format!("Запрос создан с IP: {ip}\n"));
        }
        text.push_str(
            "Если вы не открывали приложение и не запускали вход — нажмите «Отмена» и никому не сообщайте код.",
        );

        let approve = InlineKeyboardButton::callback(
            "✅ Войти",
            CallbackAction::PwaApprove { request_id }.encode(),
        );
        let reject = InlineKeyboardButton::callback(
            "❌ Отмена",
            CallbackAction::PwaReject { request_id }.encode(),
        );
        let keyboard = InlineKeyboardMarkup::new([[approve], [reject]]);
        self.api.send_message(chat_id, &text, Some(&keyboard)).await
    }

    /// Загрузить заявку на вход (любого статуса — решение о жизненном цикле
    /// принимает вызывающий код).
    async fn load_login_request(
        &self,
        request_id: uuid::Uuid,
    ) -> Result<Option<LoginRequestRow>, AppError> {
        use sqlx::Row as _;
        let row = sqlx::query(
            "SELECT id, code, status, device_name, created_ip, expires_at \
             FROM pwa_login_requests WHERE id = $1",
        )
        .bind(request_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| LoginRequestRow {
            code: r.get::<String, _>("code"),
            status: r.get::<String, _>("status"),
            device_name: r.get::<String, _>("device_name"),
            created_ip: r.get::<Option<String>, _>("created_ip"),
            expires_at: r.get("expires_at"),
        }))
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
