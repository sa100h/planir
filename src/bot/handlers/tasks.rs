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

use chrono::{DateTime, Utc};
use teloxide::types::{InlineKeyboardButton, InlineKeyboardMarkup};
use uuid::Uuid;

use super::callbacks::CallbackAction;
use super::{Dispatcher, Links, TASKS_IN_LIST};
use crate::calendar::sync;
use crate::error::AppError;
use crate::reminders;
use crate::tasks::repo::{self, TaskFilter, TaskRepoError};
use crate::tasks::{Task, TaskStatus};
use crate::users::UserProfile;

/// Ограничение длины заголовка в списке: сообщение должно оставаться читаемым.
pub const TITLE_LIMIT: usize = 60;

/// Ограничение длины описания в подробностях.
pub const DESCRIPTION_LIMIT: usize = 500;

/// Отказ: задача не найдена **или** принадлежит другому пользователю — ответ
/// один и тот же, чтобы по тексту нельзя было узнать о чужой задаче.
pub(crate) const NOT_FOUND: &str = "Задача не найдена";

/// Значок статуса в списке.
pub fn status_icon(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Backlog => "☁️",
        TaskStatus::Todo => "📌",
        TaskStatus::Doing => "🚧",
        TaskStatus::Done => "✅",
        TaskStatus::Canceled => "🚫",
    }
}

/// Название статуса для человека.
pub fn status_ru(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Backlog => "в бэклоге",
        TaskStatus::Todo => "запланирована",
        TaskStatus::Doing => "в работе",
        TaskStatus::Done => "завершена",
        TaskStatus::Canceled => "отменена",
    }
}

/// Подпись кнопки «следующий статус»; `None` — двигать некуда.
pub fn status_button(status: TaskStatus) -> Option<&'static str> {
    match status {
        TaskStatus::Backlog => Some("▶️ Запланировать"),
        TaskStatus::Todo => Some("🚀 В работу"),
        TaskStatus::Doing => Some("✅ Готово"),
        TaskStatus::Done | TaskStatus::Canceled => None,
    }
}

/// Срок для человека. Время — UTC: часовой пояс профиля появится вместе с
/// напоминаниями (этап P6), до тех пор подпись честно говорит «UTC».
pub fn due_text(due: Option<DateTime<Utc>>) -> String {
    match due {
        Some(due) => due.format("%d.%m %H:%M UTC").to_string(),
        None => "без срока".to_owned(),
    }
}

/// Обрезать длинный текст по границе символа.
pub fn truncate(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(limit.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Одна строка списка: значок, срок, заголовок.
pub fn line(task: &Task) -> String {
    format!(
        "{} {} · {}",
        status_icon(task.status),
        due_text(task.due_at),
        truncate(task.title.trim(), TITLE_LIMIT)
    )
}

/// Текст `/tasks`.
pub fn render_list(tasks: &[Task], links: &Links) -> String {
    if tasks.is_empty() {
        return empty_list(links);
    }
    let mut text = String::from("📋 Ближайшие задачи:\n\n");
    for (index, task) in tasks.iter().enumerate() {
        text.push_str(&format!("{}. {}\n", index + 1, line(task)));
    }
    text.push_str("\nКнопки под сообщением: подробности, следующий статус, удаление.");
    text
}

/// Текст пустого списка.
pub fn empty_list(links: &Links) -> String {
    let mut text = String::from("Задач нет. Добавить можно в Mini App");
    match &links.mini_app {
        Some(mini_app) => text.push_str(&format!(": {mini_app}")),
        None => text.push('.'),
    }
    text
}

/// Клавиатура списка: на каждую задачу — подробности, следующий статус, удаление.
///
/// Пустой список даёт клавиатуру без рядов: Telegram воспринимает
/// `{"inline_keyboard":[]}` как «кнопок нет», и после удаления последней задачи
/// в сообщении не остаётся кнопок-призраков.
pub fn keyboard(tasks: &[Task]) -> InlineKeyboardMarkup {
    let rows: Vec<Vec<InlineKeyboardButton>> = tasks
        .iter()
        .map(|task| {
            let mut row = vec![InlineKeyboardButton::callback(
                "🔎 Детали",
                CallbackAction::TaskDetails { task_id: task.id }.encode(),
            )];
            if let Some(next) = task.status.next() {
                row.push(InlineKeyboardButton::callback(
                    status_button(task.status).unwrap_or("Дальше"),
                    CallbackAction::TaskStatus {
                        task_id: task.id,
                        status: next,
                    }
                    .encode(),
                ));
            }
            row.push(InlineKeyboardButton::callback(
                "🗑 Удалить",
                CallbackAction::TaskDelete { task_id: task.id }.encode(),
            ));
            row
        })
        .collect();
    InlineKeyboardMarkup::new(rows)
}

/// Подробности задачи.
pub fn render_details(task: &Task) -> String {
    let mut text = format!(
        "{}\n\nСтатус: {}\nСрок: {}\nНапоминание: {}\nПриоритет: {}",
        task.title.trim(),
        status_ru(task.status),
        due_text(task.due_at),
        due_text(task.remind_at),
        task.priority
    );
    if !task.tags.is_empty() {
        text.push_str(&format!("\nТеги: {}", task.tags.join(", ")));
    }
    match task.description.as_deref().map(str::trim) {
        Some(description) if !description.is_empty() => {
            text.push_str(&format!("\n\n{}", truncate(description, DESCRIPTION_LIMIT)));
        }
        _ => text.push_str("\n\nОписание пустое."),
    }
    text.push_str(&format!("\n\nid: {}", task.id));
    text
}

/// Клавиатура подробностей: возврат к списку.
pub fn details_keyboard() -> InlineKeyboardMarkup {
    InlineKeyboardMarkup::new([[InlineKeyboardButton::callback(
        "← К списку",
        CallbackAction::TaskList.encode(),
    )]])
}

impl Dispatcher {
    /// `/tasks`: пять ближайших задач.
    pub(crate) async fn cmd_tasks(
        &self,
        chat_id: i64,
        profile: &UserProfile,
    ) -> Result<(), AppError> {
        let tasks = self.nearest(profile).await?;
        let text = render_list(&tasks, &self.links);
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
        let text = render_details(&task);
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
        let text = render_list(&tasks, &self.links);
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
    use chrono::TimeZone as _;

    fn task(status: TaskStatus, due: Option<DateTime<Utc>>, title: &str) -> Task {
        Task {
            id: Uuid::parse_str("6f1a1c9e-3b1e-4a5a-9c7d-2b0f4e6a8c11").expect("uuid"),
            user_id: Uuid::nil(),
            title: title.to_owned(),
            description: None,
            due_at: due,
            remind_at: None,
            status,
            priority: 1,
            tags: Vec::new(),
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
        let text = line(&task(TaskStatus::Todo, Some(due), "Позвонить в банк"));
        assert!(text.starts_with("📌"), "значок статуса: {text}");
        assert!(text.contains("12.10 14:00 UTC"), "срок: {text}");
        assert!(text.contains("Позвонить в банк"));

        let text = line(&task(TaskStatus::Backlog, None, "Почитать"));
        assert!(text.contains("без срока"));
    }

    #[test]
    fn long_title_is_truncated_at_character_boundary() {
        let long = "я".repeat(TITLE_LIMIT + 50);
        let text = line(&task(TaskStatus::Doing, None, &long));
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
        assert_eq!(markup.inline_keyboard.len(), 2, "ряд на задачу");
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
        assert!(
            callback_data.iter().any(|data| data
                == &CallbackAction::TaskDetails {
                    task_id: tasks[1].id
                }
                .encode()),
            "подробности есть у каждой задачи: {callback_data:?}"
        );
        for data in callback_data {
            assert!(
                data.len() <= MAX_CALLBACK_DATA,
                "«{data}» не влезает в callback_data"
            );
        }
    }

    #[test]
    fn details_show_description_tags_and_id() {
        let mut sample = task(TaskStatus::Doing, None, "Собрать отчёт");
        sample.description = Some("Сначала цифры, потом текст".to_owned());
        sample.tags = vec!["работа".to_owned(), "важное".to_owned()];
        sample.priority = 3;
        let text = render_details(&sample);
        assert!(text.contains("в работе"));
        assert!(text.contains("работа, важное"));
        assert!(text.contains("Сначала цифры"));
        assert!(
            text.contains(&sample.id.to_string()),
            "id нужен для Mini App"
        );
        assert!(text.contains("Приоритет: 3"));

        let text = render_details(&task(TaskStatus::Todo, None, "Пустая"));
        assert!(text.contains("Описание пустое"));
    }
}
