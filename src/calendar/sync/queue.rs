//! Постановка прогона синхронизации в очередь и дебаунс триггеров.
//!
//! P5-T5/P5-T5c: «3 триггера за 5 минут → 1 job». Триггер — подтверждение
//! задачи (голос или Mini App). Прогон синхронизации читает коллекцию целиком
//! (CalDAV дельты по времени не отдаёт), поэтому чаще, чем раз в окно, его
//! гонять нечего. Отдельно — ежедневный realign (страховка на сутки).

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::error::AppError;
use crate::jobs::queue;

/// Тип задачи очереди: синхронизация календаря подключения.
///
/// То же значение пишет подтверждение голосовой задачи (`voice.confirm`),
/// поэтому константа здесь одна на оба места.
pub const SYNC_JOB_KIND: &str = "calendar.sync";

/// Окно дебаунса триггеров синхронизации, секунды (P5-T5c).
///
/// Декомпозиция P5-T5: «3 триггера за 5 минут → 1 job». Триггер — подтверждение
/// задачи (голос или Mini App); прогон синхронизации читает коллекцию целиком
/// (CalDAV дельты по времени не отдаёт), поэтому чаще, чем раз в окно, его
/// гонять нечего.
pub const SYNC_DEBOUNCE_WINDOW_SECS: i64 = 300;

/// Период проверки «сутки без синхронизации», секунды (тик воркера, P5-T5c).
pub const REALIGN_TICK_SECS: u64 = 600;

/// Номер окна дебаунса для момента `now` (`now / окно`).
fn sync_window(now: DateTime<Utc>) -> i64 {
    now.timestamp().div_euclid(SYNC_DEBOUNCE_WINDOW_SECS)
}

/// Момент окончания окна дебаунса, в которое попадает `now`.
fn window_end(now: DateTime<Utc>) -> DateTime<Utc> {
    let end = (sync_window(now) + 1) * SYNC_DEBOUNCE_WINDOW_SECS;
    now + Duration::seconds(end - now.timestamp())
}

/// Что вышло из постановки синхронизации с дебаунсом (P5-T5c).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncEnqueue {
    /// Строка очереди создана (`jobs.id`).
    Queued(i64),
    /// Строка этого окна уже стоит: второй и третий триггер работу не удваивают.
    AlreadyQueued,
    /// Активного подключения нет — синхронизировать нечего.
    NoConnection,
}

impl SyncEnqueue {
    /// Есть ли активное подключение.
    ///
    /// Нужно вызывающему для текста подтверждения: «синхронизация поставлена» и
    /// «уже поставлена в этом окне» — для пользователя одно и то же, а
    /// [`SyncEnqueue::NoConnection`] — другое.
    pub fn has_connection(self) -> bool {
        !matches!(self, Self::NoConnection)
    }
}

/// Поставить синхронизацию с дебаунсом триггеров (P5-T5c).
///
/// Ключ идемпотентности считается от **подключения и окна**, а не от задачи:
/// три подтверждения за пять минут дают одну строку очереди вместо трёх.
/// Запуск планируется на конец окна — тогда прогон один на окно и видит все
/// локальные правки, накопленные за это время (`push` берёт всё с
/// `updated_at > last_sync_at`). Цена — задержка до конца окна; её закрывает
/// [`realign_connections`] как страховка на сутки.
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса.
pub async fn enqueue_sync(
    pool: &PgPool,
    user_id: Uuid,
    task_id: Option<Uuid>,
) -> Result<SyncEnqueue, AppError> {
    let connection_id: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM calendar_connections \
         WHERE user_id = $1 AND active ORDER BY created_at DESC LIMIT 1",
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?;

    let Some(connection_id) = connection_id else {
        return Ok(SyncEnqueue::NoConnection);
    };

    enqueue_sync_for(pool, user_id, connection_id, task_id).await
}

/// Поставить синхронизацию и не потерять отказ очереди молча.
///
/// Постановка — побочный эффект правки задачи, поэтому отказ очереди не должен
/// менять ответ клиенту. Но и бесследно исчезать он не должен: без строки в
/// логе отказ неотличим от «синхронизация поставлена». Образец того же
/// решения — логирование исхода подтверждения (`voice/confirm.rs`).
pub async fn enqueue_sync_logged(pool: &PgPool, user_id: Uuid, task_id: Option<Uuid>) {
    if let Err(err) = enqueue_sync(pool, user_id, task_id).await {
        tracing::warn!(
            task_id = ?task_id,
            error = %err,
            "calendar.sync: постановка синхронизации не удалась — правка не доедет до календаря"
        );
    }
}

/// Ключ идемпотентности окна: `calendar.sync:{подключение}:{номер окна}`.
///
/// Один и тот же ключ используют постановка задачи и ответ
/// `POST /calendars/{id}/sync`: клиент видит ровно то, что лежит в очереди.
pub fn sync_window_key(connection_id: Uuid, now: DateTime<Utc>) -> String {
    format!("{SYNC_JOB_KIND}:{connection_id}:{}", sync_window(now))
}

/// Поставить синхронизацию конкретного подключения.
///
/// Нужна там, где подключение уже выбрано и проверено (ручной запуск из Mini
/// App, `POST /calendars/{id}/sync`), — в отличие от [`enqueue_sync`], которая
/// сама ищет последнее активное подключение пользователя.
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса.
pub async fn enqueue_sync_for(
    pool: &PgPool,
    user_id: Uuid,
    connection_id: Uuid,
    task_id: Option<Uuid>,
) -> Result<SyncEnqueue, AppError> {
    let now = Utc::now();
    let mut payload = json!({
        "connection_id": connection_id.to_string(),
        "user_id": user_id.to_string(),
    });
    // `job_id` — ключ идемпотентности окна; `task_id` оставлен справкой (по нему
    // голосовое подтверждение видит, что синхронизация поставлена).
    if let Some(map) = payload.as_object_mut() {
        map.insert(
            "job_id".to_owned(),
            Value::String(sync_window_key(connection_id, now)),
        );
        if let Some(task_id) = task_id {
            map.insert("task_id".to_owned(), Value::String(task_id.to_string()));
        }
    }

    Ok(
        match queue::enqueue(pool, SYNC_JOB_KIND, &payload, window_end(now)).await? {
            Some(id) => SyncEnqueue::Queued(id),
            None => SyncEnqueue::AlreadyQueued,
        },
    )
}

/// Поставить синхронизацию подключениям, которые сутки не сверялись (P5-T5c).
///
/// Плановое выравнивание: подключение, по которому давно не было триггеров,
/// всё равно сверяется с календарём, поэтому правки и удаления на стороне
/// календаря не копятся. Ключ идемпотентности — подключение, сутки и слово
/// `realign`: повторный тик в те же вторую строку не создаёт.
///
/// Возвращает число поставленных задач.
///
/// # Ошибки
/// [`AppError::Database`] — сбой запроса.
pub async fn realign_connections(pool: &PgPool) -> Result<usize, AppError> {
    let rows: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT id, user_id FROM calendar_connections \
         WHERE active AND (last_sync_at IS NULL OR last_sync_at < now() - interval '24 hours')",
    )
    .fetch_all(pool)
    .await?;

    let day = Utc::now().timestamp().div_euclid(86_400);
    let mut queued = 0;
    for (connection_id, user_id) in rows {
        let payload = json!({
            "job_id": format!("{SYNC_JOB_KIND}:{connection_id}:realign:{day}"),
            "connection_id": connection_id.to_string(),
            "user_id": user_id.to_string(),
        });
        if queue::enqueue(pool, SYNC_JOB_KIND, &payload, Utc::now())
            .await?
            .is_some()
        {
            queued += 1;
            tracing::info!(
                %connection_id,
                %user_id,
                "calendar.sync: подключение сутки не сверялось — выравнивание поставлено"
            );
        }
    }
    Ok(queued)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Окно дебаунса: внутри окна номер один, на границе — следующий (P5-T5c).
    #[test]
    fn debounce_window_number_changes_only_at_the_boundary() {
        let start = DateTime::from_timestamp(1_700_000_000, 0).expect("момент");
        // 1_700_000_000 = 300 * 5 666 666 + 200, то есть 200-я секунда окна:
        // до его конца остаётся 100 секунд.
        let boundary = start + Duration::seconds(100);
        assert_eq!(window_end(start), boundary, "запуск — на конец окна");
        assert_eq!(
            window_end(start).timestamp() % SYNC_DEBOUNCE_WINDOW_SECS,
            0,
            "конец окна лежит на его границе"
        );
        assert_eq!(
            sync_window(start),
            sync_window(start + Duration::seconds(99)),
            "последняя секунда окна даёт тот же ключ"
        );
        assert_ne!(
            sync_window(start),
            sync_window(boundary),
            "с началом нового окна ключ меняется — триггер снова ставит задачу"
        );
        assert_eq!(
            window_end(boundary),
            boundary + Duration::seconds(SYNC_DEBOUNCE_WINDOW_SECS),
            "на границе окно уже следующее"
        );
    }
}
