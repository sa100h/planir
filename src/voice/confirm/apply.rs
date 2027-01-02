//! Логика подтверждения: разбор/валидация, отмена, запись задачи.
//!
//! Подтверждённые поля извлекаются из транскрипта (`extract_fields` — определён
//! в `mod.rs`), проверяются, задача записывается в хранилище/базу, ставится
//! `calendar.sync` (P5-T5c). `pending_payload` и `task_from_payload` —
//! для формирования `PendingConfirm` в `mod.rs`.

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sqlx::Row;
use sqlx::postgres::PgPool;
use uuid::Uuid;

use crate::config::Config;
use crate::error::AppError;
use crate::priorities::repo::{UserPriority, list_or_seed};
use crate::reminders;
use crate::tasks::domain::{NewTask, TaskPriorityValue, TaskStatus, axis_values_from_priority};
use crate::tasks::repo as tasks_repo;

use super::{
    ConfirmOutcome, KEY_CONSUMED, KEY_EDIT_ATTEMPTS, KEY_EDITING, KEY_TASK_ID, MAX_EDIT_ATTEMPTS,
};
/// Подтвердить голосовую задачу: создать задачу (и поставить `calendar.sync`).
///
/// Право проверяется по `user_id` строки pending — не по данным клиента.
/// Повторный вызов возвращает [`ConfirmOutcome::AlreadyConfirmed`] без второго
/// `INSERT`; истёкшее подтверждение удаляется.
///
/// # Ошибки
/// `AppError::Validation` — поля извлечения не проходят доменные правила;
/// `AppError::Database` — сбой запроса.
pub async fn confirm_pending(
    pool: &PgPool,
    user_id: Uuid,
    id: Uuid,
) -> Result<ConfirmOutcome, AppError> {
    let Some(pending) = super::load_pending(pool, id).await? else {
        return Ok(ConfirmOutcome::NotFound);
    };
    if pending.user_id != user_id {
        return Ok(ConfirmOutcome::NotFound);
    }
    if pending.is_consumed() {
        return match pending.task_id() {
            Some(task_id) => Ok(ConfirmOutcome::AlreadyConfirmed { task_id }),
            // Помеченное подтверждение без задачи — рассинхрон: повторять
            // INSERT нельзя, но и «уже создано» сказать нечего.
            None => {
                tracing::error!(pending_id = %id, "подтверждение помечено, но задачи нет");
                Ok(ConfirmOutcome::NotFound)
            }
        };
    }

    let profile =
        sqlx::query("SELECT reminder_offset_min, notify_enabled FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(pool)
            .await?;
    let Some(profile) = profile else {
        return Ok(ConfirmOutcome::NotFound);
    };
    let offset_min: i32 = profile.try_get("reminder_offset_min")?;
    let notify_enabled: bool = profile.try_get("notify_enabled")?;

    let mut new_task = task_from_payload(&pending.payload)?;
    // Приоритеты: задача из голоса приходит с legacy-приоритетом (оси
    // пусты). Ось заполняем явно — иначе карточка/матрица не увидят
    // приоритет задачи (оси считаются по task_priority_values).
    if new_task.priorities.is_empty() {
        let user_priorities = list_or_seed(pool, user_id).await?;
        fill_axes_from_legacy_priority(&mut new_task, &user_priorities);
    }
    let task = tasks_repo::insert(pool, user_id, &new_task, offset_min)
        .await
        .map_err(|err| match err {
            tasks_repo::TaskRepoError::Domain(domain) => match domain.fields() {
                Some(fields) => AppError::Validation {
                    fields: fields.clone(),
                },
                None => AppError::Conflict(domain.to_string()),
            },
            tasks_repo::TaskRepoError::Database(err) => AppError::Database(err),
        })?;

    // P6-T1: задача из голосового подтверждения тоже получает напоминание.
    reminders::reschedule_logged(pool, user_id, &task, offset_min, notify_enabled).await;

    let mark = json!({ KEY_CONSUMED: true, KEY_TASK_ID: task.id.to_string() });
    sqlx::query("UPDATE pending_confirms SET payload = payload || $2::jsonb WHERE id = $1")
        .bind(id)
        .bind(mark.to_string())
        .execute(pool)
        .await?;

    let mut calendar_sync = false;
    if new_task.due_at.is_some() {
        // Дебаунс (P5-T5c): ключ идемпотентности считается от подключения и
        // пятиминутного окна, поэтому три подтверждения за пять минут дают один
        // прогон, а не три. Для текста подтверждения важно только, есть ли
        // активное подключение.
        calendar_sync = crate::calendar::sync::enqueue_sync(pool, user_id, Some(task.id))
            .await?
            .has_connection();
    }

    tracing::info!(
        task_id = %task.id,
        calendar_sync,
        "голосовая задача подтверждена"
    );
    Ok(ConfirmOutcome::Created {
        task_id: task.id,
        calendar_sync,
    })
}

/// Заполнить оси значениями из legacy-приоритета (оси пусты).
///
/// Покрывает voice-поток: `task_from_payload` не умеет разбирать оси,
/// приоритет приходит числом. Оси синхронизируются с legacy-маппингом
/// (`axis_values_from_priority`), по одной строке на позицию 0 и 1.
pub(super) fn fill_axes_from_legacy_priority(
    new_task: &mut NewTask,
    user_priorities: &[UserPriority],
) {
    let Some((a, b)) = axis_values_from_priority(new_task.priority) else {
        return;
    };
    for (position, is_set) in [(0usize, a), (1usize, b)] {
        if let Some(category) = user_priorities
            .iter()
            .find(|c| c.position == position as i16)
        {
            new_task.priorities.push(TaskPriorityValue {
                category_id: category.id,
                is_set,
            });
        }
    }
}

/// Отменить подтверждение: строка удаляется, задача не создаётся.
///
/// # Ошибки
/// `AppError::Database` — сбой запроса.
pub async fn cancel_pending(pool: &PgPool, user_id: Uuid, id: Uuid) -> Result<bool, AppError> {
    let Some(pending) = super::load_pending(pool, id).await? else {
        return Ok(false);
    };
    if pending.user_id != user_id {
        return Ok(false);
    }
    super::delete_pending(pool, id).await?;
    Ok(true)
}

/// Что произошло при попытке правки.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditOutcome {
    /// Поля пересчитаны по новой формулировке; сколько попыток потрачено.
    Updated {
        /// Номер текущей попытки (1 — первая правка).
        attempt: i32,
        /// Заголовок после извлечения — для ответа пользователю.
        title: String,
    },
    /// Лимит повторных извлечений исчерпан: дальше только ручной ввод.
    AttemptsExhausted,
    /// Строки нет, она истекла или чужая.
    NotFound,
}

/// Пересчитать поля по новой формулировке.
///
/// Повторных извлечений не больше [`MAX_EDIT_ATTEMPTS`]; дальше возвращается
/// [`EditOutcome::AttemptsExhausted`] и пользователю предлагается ручной ввод.
///
/// # Ошибки
/// `AppError::Database` — сбой запроса.
pub async fn apply_edit(
    pool: &PgPool,
    config: &Config,
    user_id: Uuid,
    id: Uuid,
    phrase: &str,
) -> Result<EditOutcome, AppError> {
    let Some(pending) = super::load_pending(pool, id).await? else {
        return Ok(EditOutcome::NotFound);
    };
    if pending.user_id != user_id || pending.is_consumed() {
        return Ok(EditOutcome::NotFound);
    }
    let attempts = pending.edit_attempts();
    if attempts >= MAX_EDIT_ATTEMPTS {
        return Ok(EditOutcome::AttemptsExhausted);
    }

    // P4-T4b: срок пересчитывается по таймзоне владельца подтверждения.
    let tz_offset_minutes = super::user_tz_offset_minutes(pool, user_id).await;
    let extraction = super::extract_fields(config, phrase, tz_offset_minutes).await;
    let transcript = phrase.trim();
    let fields = json!({
        "transcript": transcript,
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
        KEY_EDIT_ATTEMPTS: attempts + 1,
    });

    sqlx::query("UPDATE pending_confirms SET payload = payload || $2::jsonb WHERE id = $1")
        .bind(id)
        .bind(fields.to_string())
        .execute(pool)
        .await?;

    Ok(EditOutcome::Updated {
        attempt: attempts + 1,
        title: extraction.task.title,
    })
}

/// Собрать [`NewTask`] из payload-а подтверждения.
///
/// Значения приходят из БД, которую наполнил наш же пайплайн, но доверия «на
/// слово» нет: отсутствующий/нестроковый заголовок — отказ, а не паника.
/// Статус новой задачи — `backlog`, напоминание считается репозиторием от
/// профиля пользователя (ТЗ §6).
pub(super) fn task_from_payload(payload: &Value) -> Result<NewTask, AppError> {
    let title = payload
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .ok_or_else(|| AppError::Validation {
            fields: std::collections::BTreeMap::from([(
                "title".to_owned(),
                "в подтверждении нет заголовка задачи".to_owned(),
            )]),
        })?;

    let due_at = payload
        .get("due_at")
        .and_then(Value::as_str)
        .and_then(|raw| DateTime::parse_from_rfc3339(raw).ok())
        .map(|due| due.with_timezone(&Utc));

    let priority = payload
        .get("priority")
        .and_then(Value::as_i64)
        .and_then(|value| i32::try_from(value).ok())
        .unwrap_or(crate::tasks::domain::DEFAULT_PRIORITY);

    let tags = payload
        .get("tags")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    // Описание задачи — дословный транскрипт, без участия модели (перенос
    // чисел и номеров телефонов гарантирован: модель их не перефразирует и не
    // теряет). LLM-пересказ (если он нужен) — отдельное поле payload, в задачу
    // не попадает. Старые payload-ы без `transcript` оправляются на `description`.
    let description = payload
        .get("transcript")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            payload
                .get("description")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
        });

    // Время в сроке — явно или по умолчанию. Старые payload без флага —
    // поведение v-1: время было (время подразумевалось).
    let due_has_time = payload
        .get("due_has_time")
        .and_then(Value::as_bool)
        .unwrap_or(due_at.is_some());

    Ok(NewTask {
        title: title.to_owned(),
        description,
        due_at,
        due_has_time,
        start_at: None,
        start_has_time: false,
        recurrence_rule: None,
        recurrence_mode: crate::tasks::domain::RecurrenceMode::OnDue,
        remind_at: None,
        priority,
        priorities: Vec::new(),
        tags,
        status: TaskStatus::Backlog,
    })
}
