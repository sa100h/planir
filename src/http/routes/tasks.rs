//! P2-T2 · маршруты задач для Mini App.
//!
//! - `GET    /api/v1/tasks` — страница задач: фильтры `status`, `dueFrom`,
//!   `dueTo`, `priority`, `tags` (через запятую), `q`, `limit` (1..=100),
//!   `cursor`; ответ `{tasks, cursor, hasMore}`.
//! - `POST   /api/v1/tasks` — создание; 201 + задача.
//! - `GET    /api/v1/tasks/{id}` — задача; чужая/несуществующая → 404.
//! - `PUT    /api/v1/tasks/{id}` — частичное обновление; `null` в
//!   `description`/`dueAt`/`startAt` снимает значение.
//! - `PATCH  /api/v1/tasks/{id}/status` — смена статуса по машине переходов.
//! - `DELETE /api/v1/tasks/{id}` — удаление; 204.
//!
//! Синхронизацию календаря (`calendar.sync`) ставят все изменяющие маршруты
//! (`POST`/`PUT`/`PATCH`/`DELETE`) и те же операции из бота (инлайн-кнопки):
//! триггер один — [`crate::calendar::sync::enqueue_sync_logged`], дебаунс и
//! поиск активного подключения внутри. Снятие срока (`"dueAt": null`) тоже
//! ставит синхронизацию: задача без срока остаётся в бэклоге, а её событие из
//! календаря убирает фаза pull.
//!
//! Все маршруты закрыты extractor'ом [`AuthUser`] (P1-T1): без валидного
//! `x-telegram-init-data` — 401, до обращения к БД. Пользователь обязан дать
//! согласие на обработку ПДн (§3 ТЗ): без согласия — 403 со ссылкой на
//! политику, как в `routes::me`.
//!
//! Изоляция пользователей — на уровне данных: каждый запрос репозитория
//! фильтруется по `user_id`, поэтому чужая задача неотличима от
//! несуществующей (404), а не отдаётся с 403 (иначе по коду ответа можно
//! перебирать чужие id).
//!
//! Ограничения и отложенные решения:
//! - лимит запросов (P1-T3) к группе не подключён: `subject_of` middleware
//!   берёт `uid` из расширений запроса, а их кладёт групповая auth-обёртка,
//!   которой пока нет — сейчас субъектом стал бы `anon:{ip}`, то есть квота
//!   считалась бы на прокси, а не на пользователя. Подключение — вместе с
//!   групповой валидацией `initData` (P3-T2/P4-T2);
//! - задачи со участьем в календаре: `POST`, `PUT`, `PATCH /status` и `DELETE`
//!   при наличии срока ставят задачу `calendar.sync` (P5-T5c) — тот же триггер,
//!   что у голосового подтверждения (voice/confirm.rs). Тригер дебаунсится
//!   (3 за 5 мин → 1 job) и без активного подключения ничего не ставит.

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::header::IF_UNMODIFIED_SINCE;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch};
use chrono::{DateTime, Utc};
use serde_json::json;
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::calendar::sync;
use crate::error::AppError;
use serde::Deserialize;

use crate::http::dto::task::{
    CreateTaskRequest, StatusChangeRequest, TaskCountsResponse, TaskListQuery, TaskListResponse,
    UpdateTaskRequest,
};
use crate::http::reject::JsonBody;
use crate::http::routes::consented_profile;
use crate::reminders;
use crate::state::AppState;
use crate::tasks::domain::{DomainError, Task};
use crate::tasks::repo::{self, TaskRepoError};

/// Группа маршрутов задач (P2-T2).
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/tasks", get(list_tasks).post(create_task))
        .route("/api/v1/tasks/counts", get(count_tasks))
        .route(
            "/api/v1/tasks/{id}",
            get(get_task)
                .patch(update_task)
                .put(update_task)
                .delete(delete_task),
        )
        .route("/api/v1/tasks/{id}/status", patch(change_status))
        .route(
            "/api/v1/tasks/{id}/subtasks",
            get(list_subtasks).post(create_subtask),
        )
        .route(
            "/api/v1/tasks/{id}/subtasks/{sub_id}",
            patch(update_subtask).delete(delete_subtask),
        )
}

/// Извлечь `base_updated_at` из заголовка `If-Unmodified-Since` (приоритет)
/// или из тела запроса (`base_updated_at`).
///
/// # Ошибки
/// `AppError::Validation` — заголовок есть, но значение не parse ISO-8601 (422).
fn base_updated_at(
    headers: &HeaderMap,
    body_value: Option<DateTime<Utc>>,
) -> Result<Option<DateTime<Utc>>, AppError> {
    let Some(raw) = headers.get(IF_UNMODIFIED_SINCE) else {
        return Ok(body_value);
    };
    let raw = raw.to_str().unwrap_or("");
    if raw.is_empty() {
        return Ok(body_value);
    }
    let parsed = DateTime::parse_from_rfc3339(raw).map_err(|_| AppError::Validation {
        fields: std::collections::BTreeMap::from([(
            "if-unmodified-since".to_owned(),
            format!("ожидается ISO-8601, получено {raw:?}"),
        )]),
    })?;
    Ok(Some(parsed.with_timezone(&Utc)))
}

/// 409 «задача изменена» с текущей задачей в теле (ТЗ §5.3).
fn conflict_response(task: &Task) -> Response {
    let body = json!({
        "error": {
            "code": "conflict",
            "message": "задача изменена",
            "task": task,
        }
    });
    (StatusCode::CONFLICT, Json(body)).into_response()
}

/// Проверка `base_updated_at`: если задача изменена после базы — 409.
/// `Ok(())` — разрешено продолжать.
fn ensure_fresh(task: &Task, base: Option<DateTime<Utc>>) -> Option<Response> {
    match base {
        Some(base) if task.updated_at > base => Some(conflict_response(task)),
        _ => None,
    }
}

/// Сериализовать задачу с `subtaskCounts: {done, total}` (§3.3). Счётчики
/// берутся из [`Task::subtask_counts`]; если они не заполнены — `{0, 0}`.
fn task_json(task: &Task) -> Json<serde_json::Value> {
    let mut value = serde_json::to_value(task).expect("задача сериализуется");
    let (done, total) = task.subtask_counts.unwrap_or((0, 0));
    value["subtaskCounts"] = json!({"done": done, "total": total});
    Json(value)
}

/// `GET /api/v1/tasks` — страница задач с фильтрами и курсором.
///
/// # Ошибки
/// `AppError::Forbidden` — нет согласия (403); `AppError::Validation` —
/// недопустимый параметр (422); `AppError::Database` — сбой БД (500).
async fn list_tasks(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<TaskListQuery>,
) -> Result<Json<TaskListResponse>, AppError> {
    let profile = consented_profile(&state, &user).await?;
    let filter = query.parse()?;
    let mut slice = repo::list(state.pool(), profile.id, &filter)
        .await
        .map_err(task_error)?;
    // Счётчики подзадач страницы — одним запросом (§3.3, без N+1).
    let ids: Vec<Uuid> = slice.tasks.iter().map(|t| t.id).collect();
    if let Ok(counts) = repo::subtask_counts(state.pool(), profile.id, &ids).await {
        for task in &mut slice.tasks {
            task.subtask_counts = counts.get(&task.id).copied();
        }
    }
    Ok(Json(TaskListResponse::new(slice)))
}

/// `GET /api/v1/tasks/counts` — агрегат счётчиков по всем задачам пользователя.
///
/// Без пагинации и фильтров: `all`/`done`/`p0..p3` — по всем задачам
/// пользователя одним SQL-агрегатом. Ответ без кэша — цифры зависят от
/// изменяемых данных.
///
/// # Ошибки
/// `AppError::Forbidden` — нет согласия (403); `AppError::Database` — сбой БД (500).
async fn count_tasks(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<TaskCountsResponse>, AppError> {
    let profile = consented_profile(&state, &user).await?;
    let counts = repo::counts_by_user(state.pool(), profile.id)
        .await
        .map_err(task_error)?;
    Ok(Json(TaskCountsResponse::new(counts)))
}

/// `POST /api/v1/tasks` — создать задачу.
///
/// # Ошибки
/// `AppError::Forbidden` — нет согласия (403); `AppError::Validation` — поля
/// не прошли проверку (422 с причинами); `AppError::Database` — сбой БД (500).
async fn create_task(
    State(state): State<AppState>,
    user: AuthUser,
    JsonBody(body): JsonBody<CreateTaskRequest>,
) -> Result<Response, AppError> {
    let profile = consented_profile(&state, &user).await?;
    
    // Валидация recurrenceMode (422 при невалидном значении).
    if let Some(reason) = body.validate_recurrence_mode() {
        let mut fields = std::collections::BTreeMap::new();
        fields.insert("recurrenceMode".to_owned(), reason);
        return Err(AppError::Validation { fields });
    }
    
    let id = body.id;
    let new_task = body.into_new_task();
    new_task.validate_at(Utc::now()).map_err(domain_error)?;

    // Идемпотентность (ТЗ §5.2): если клиент передал id — проверяем, нет ли
    // задачи с таким id у пользователя. Повтор → 200 без дубля и без
    // изменения created_at; чужий id → 409 (неотличимость от 404 намеренно
    // не соблюдается для id, заданный клиентом: 409 явно сообщает о коллизии).
    if let Some(id) = id
        && let Some(existing) = repo::get_any_user(state.pool(), id)
            .await
            .map_err(task_error)?
    {
        if existing.user_id == profile.id {
            return Ok((StatusCode::OK, task_json(&existing)).into_response());
        }
        return Err(AppError::Conflict("id задачи занят".to_owned()));
    }

    let task = repo::insert_with_id(
        state.pool(),
        profile.id,
        &new_task,
        profile.reminder_offset_min,
        id,
    )
    .await
    .map_err(task_error)?;
    // P6-T1: у задачи появилось напоминание (или не появилось — решает планирование).
    reminders::reschedule_logged(
        state.pool(),
        profile.id,
        &task,
        profile.reminder_offset_min,
        profile.notify_enabled,
    )
    .await;
    // P5-T5c: успешная правка задачи ставит синхронизацию календаря — тот же
    // триггер, что у голосового подтверждения (voice/confirm.rs). Снятие срока
    // (`"dueAt": null`) — тоже правка: задача без срока остаётся в бэклоге, а её
    // событие из календаря убирает фаза pull, поэтому условия «есть срок» здесь
    // больше нет. Дебаунс и отсутствие подключения отработаны внутри
    // `enqueue_sync`, отказ очереди виден в логе.
    sync::enqueue_sync_logged(state.pool(), profile.id, Some(task.id)).await;
    Ok((StatusCode::CREATED, task_json(&task)).into_response())
}

/// `GET /api/v1/tasks/{id}` — задача пользователя.
///
/// # Ошибки
/// `AppError::Forbidden` — нет согласия (403); `AppError::Validation` — id не
/// UUID (422); `AppError::NotFound` — задачи нет или она чужая (404).
async fn get_task(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    let profile = consented_profile(&state, &user).await?;
    let task_id = parse_task_id(&id)?;
    let mut task = repo::get(state.pool(), profile.id, task_id)
        .await
        .map_err(task_error)?
        .ok_or(AppError::NotFound)?;
    // Счётчики подзадач — одним запросом (§3.3).
    if let Ok(counts) = repo::subtask_counts(state.pool(), profile.id, &[task_id]).await {
        task.subtask_counts = counts.get(&task_id).copied();
    }
    Ok(task_json(&task).into_response())
}

/// `PUT /api/v1/tasks/{id}` — частичное обновление.
///
/// Пустое тело (`{}`) — валидный no-op: возвращается текущая задача, `updated_at`
/// не двигается (без этого «случайный PUT» менял бы метку изменения).
///
/// # Ошибки
/// `AppError::Forbidden` — нет согласия (403); `AppError::Validation` — id или
/// поля (422 с причинами); `AppError::NotFound` — задачи нет или она чужая
/// (404); `AppError::Conflict` — запрещённый переход статуса (409).
async fn update_task(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
    Path(id): Path<String>,
    JsonBody(body): JsonBody<UpdateTaskRequest>,
) -> Result<Response, AppError> {
    let profile = consented_profile(&state, &user).await?;
    
    // Валидация recurrenceMode (422 при невалидном значении).
    if let Some(reason) = body.validate_recurrence_mode() {
        let mut fields = std::collections::BTreeMap::new();
        fields.insert("recurrenceMode".to_owned(), reason);
        return Err(AppError::Validation { fields });
    }
    
    let task_id = parse_task_id(&id)?;
    let base = base_updated_at(&headers, body.base_updated_at)?;
    let (patch, clear) = body.into_change();
    patch.validate_at(Utc::now()).map_err(domain_error)?;

    let current = repo::get(state.pool(), profile.id, task_id)
        .await
        .map_err(task_error)?
        .ok_or(AppError::NotFound)?;

    if let Some(resp) = ensure_fresh(&current, base) {
        return Ok(resp);
    }

    if patch.is_empty() && clear.is_empty() {
        return Ok(task_json(&current).into_response());
    }

    let tz_offset_minutes = crate::users::repo::get_tz_offset_minutes(state.pool(), profile.id)
        .await
        .ok()
        .flatten()
        .unwrap_or(0);
    let task = repo::update_with_clear(
        state.pool(),
        profile.id,
        task_id,
        &patch,
        &clear,
        profile.reminder_offset_min,
        tz_offset_minutes,
    )
    .await
    .map_err(task_error)?
    .ok_or(AppError::NotFound)?;
    // P6-T1: перенос срока снимает старое напоминание и ставит новое.
    reminders::reschedule_logged(
        state.pool(),
        profile.id,
        &task,
        profile.reminder_offset_min,
        profile.notify_enabled,
    )
    .await;
    // P5-T5c: синхронизация календаря при любом изменении задачи (тот же
    // триггер, что у голосового подтверждения) — включая снятие срока: задача
    // без срока события не держит. Дебаунс и отсутствие подключения — внутри
    // `enqueue_sync`.
    sync::enqueue_sync_logged(state.pool(), profile.id, Some(task.id)).await;
    Ok(task_json(&task).into_response())
}

/// `GET /api/v1/tasks/{id}/subtasks` — список подзадач задачи (§3.3).
///
/// Сортировка `position, created_at`. Чужая/несуществующая задача — пустой
/// список (изолиция по `user_id`; 404 не отдаём, чтобы не раскрывать наличие
/// чужих задач).
async fn list_subtasks(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, AppError> {
    let profile = consented_profile(&state, &user).await?;
    let task_id = parse_task_id(&id)?;
    let subtasks = repo::list_subtasks(state.pool(), profile.id, task_id)
        .await
        .map_err(task_error)?;
    let items: Vec<serde_json::Value> = subtasks
        .iter()
        .map(|s| {
            json!({
                "id": s.id,
                "title": s.title,
                "isDone": s.is_done,
                "position": s.position,
                "updatedAt": s.updated_at,
            })
        })
        .collect();
    Ok(Json(json!({"subtasks": items})))
}

/// Тело `POST /api/v1/tasks/{id}/subtasks`.
#[derive(Deserialize)]
struct CreateSubtaskRequest {
    title: String,
    /// Опциональный id для идемпотентности офлайн-очереди (не используется —
    /// id генерирует БД; поле принимаётся, чтобы не ломать клиентов).
    #[serde(default)]
    #[allow(dead_code)]
    id: Option<Uuid>,
}

/// `POST /api/v1/tasks/{id}/subtasks` — создать подзадачу; 201 + подзадача.
///
/// Лимит ≤ 30 подзадач на задачу — 422. Чужая/несуществующая задача — 404.
async fn create_subtask(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    JsonBody(body): JsonBody<CreateSubtaskRequest>,
) -> Result<Response, AppError> {
    let profile = consented_profile(&state, &user).await?;
    let task_id = parse_task_id(&id)?;
    // Задача должна существовать и быть своей (иначе 404, не 422).
    let Some(_task) = repo::get(state.pool(), profile.id, task_id)
        .await
        .map_err(task_error)?
    else {
        return Err(AppError::NotFound);
    };
    let title = body.title.trim();
    if title.is_empty() {
        return Err(AppError::Validation {
            fields: std::collections::BTreeMap::from([(
                "title".to_owned(),
                "название подзадачи не может быть пустым".to_owned(),
            )]),
        });
    }
    if title.chars().count() > crate::tasks::domain::SUBTASK_TITLE_MAX_LEN {
        return Err(AppError::Validation {
            fields: std::collections::BTreeMap::from([(
                "title".to_owned(),
                format!(
                    "название подзадачи не длиннее {} символов",
                    crate::tasks::domain::SUBTASK_TITLE_MAX_LEN
                ),
            )]),
        });
    }
    let subtask = repo::create_subtask(state.pool(), profile.id, task_id, title)
        .await
        .map_err(task_error)?;
    sync::enqueue_sync_logged(state.pool(), profile.id, Some(task_id)).await;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": subtask.id,
            "title": subtask.title,
            "isDone": subtask.is_done,
            "position": subtask.position,
            "updatedAt": subtask.updated_at,
        })),
    )
        .into_response())
}

/// Тело `PATCH /api/v1/tasks/{id}/subtasks/{sub_id}`.
#[derive(Deserialize)]
struct UpdateSubtaskRequest {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    is_done: Option<bool>,
    #[serde(default)]
    position: Option<i32>,
}

/// `PATCH /api/v1/tasks/{id}/subtasks/{sub_id}` — обновить подзадачу; 200.
///
/// Чужая подзадача/задача — 404. Невалидный title — 422.
async fn update_subtask(
    State(state): State<AppState>,
    user: AuthUser,
    Path((id, sub_id)): Path<(String, String)>,
    JsonBody(body): JsonBody<UpdateSubtaskRequest>,
) -> Result<Response, AppError> {
    let profile = consented_profile(&state, &user).await?;
    let task_id = parse_task_id(&id)?;
    let sub_uuid = parse_task_id(&sub_id)?;
    // Валидация title, если передан.
    if let Some(title) = body.title.as_deref() {
        let trimmed = title.trim();
        if trimmed.is_empty() {
            return Err(AppError::Validation {
                fields: std::collections::BTreeMap::from([(
                    "title".to_owned(),
                    "название подзадачи не может быть пустым".to_owned(),
                )]),
            });
        }
        if trimmed.chars().count() > crate::tasks::domain::SUBTASK_TITLE_MAX_LEN {
            return Err(AppError::Validation {
                fields: std::collections::BTreeMap::from([(
                    "title".to_owned(),
                    format!(
                        "название подзадачи не длиннее {} символов",
                        crate::tasks::domain::SUBTASK_TITLE_MAX_LEN
                    ),
                )]),
            });
        }
    }
    let subtask = repo::update_subtask(
        state.pool(),
        profile.id,
        task_id,
        sub_uuid,
        body.title.as_deref().map(str::trim),
        body.is_done,
        body.position,
    )
    .await
    .map_err(task_error)?
    .ok_or(AppError::NotFound)?;
    sync::enqueue_sync_logged(state.pool(), profile.id, Some(task_id)).await;
    Ok(Json(json!({
        "id": subtask.id,
        "title": subtask.title,
        "isDone": subtask.is_done,
        "position": subtask.position,
        "updatedAt": subtask.updated_at,
    }))
    .into_response())
}

/// `DELETE /api/v1/tasks/{id}/subtasks/{sub_id}` — удалить подзадачу; 204.
///
/// Чужая подзадача/задача — 404.
async fn delete_subtask(
    State(state): State<AppState>,
    user: AuthUser,
    Path((id, sub_id)): Path<(String, String)>,
) -> Result<Response, AppError> {
    let profile = consented_profile(&state, &user).await?;
    let task_id = parse_task_id(&id)?;
    let sub_uuid = parse_task_id(&sub_id)?;
    let deleted = repo::delete_subtask(state.pool(), profile.id, task_id, sub_uuid)
        .await
        .map_err(task_error)?;
    if !deleted {
        return Err(AppError::NotFound);
    }
    sync::enqueue_sync_logged(state.pool(), profile.id, Some(task_id)).await;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// `PATCH /api/v1/tasks/{id}/status` — смена статуса.
///
/// # Ошибки
/// `AppError::Forbidden` — нет согласия (403); `AppError::Validation` — id или
/// неизвестный статус (422); `AppError::NotFound` — задачи нет или она чужая
/// (404); `AppError::Conflict` — переход запрещён машиной статусов (409).
async fn change_status(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
    Path(id): Path<String>,
    JsonBody(body): JsonBody<StatusChangeRequest>,
) -> Result<Response, AppError> {
    let profile = consented_profile(&state, &user).await?;
    let task_id = parse_task_id(&id)?;
    let base = base_updated_at(&headers, body.base_updated_at)?;
    let current = repo::get(state.pool(), profile.id, task_id)
        .await
        .map_err(task_error)?
        .ok_or(AppError::NotFound)?;
    if let Some(resp) = ensure_fresh(&current, base) {
        return Ok(resp);
    }
    let task = repo::set_status(state.pool(), profile.id, task_id, body.status)
        .await
        .map_err(task_error)?
        .ok_or(AppError::NotFound)?;
    // P6-T1: `done`/`canceled` снимают напоминание, возврат в работу — ставит вновь.
    reminders::reschedule_logged(
        state.pool(),
        profile.id,
        &task,
        profile.reminder_offset_min,
        profile.notify_enabled,
    )
    .await;
    // P5-T5c: статус влияет на событие (`CANCELLED`/`CONFIRMED`), поэтому смена
    // статуса ставит синхронизацию — тот же триггер, что у голосового
    // подтверждения. Дебаунс и отсутствие подключения — внутри `enqueue_sync`.
    sync::enqueue_sync_logged(state.pool(), profile.id, Some(task.id)).await;
    Ok(task_json(&task).into_response())
}

/// `DELETE /api/v1/tasks/{id}` — удалить задачу.
///
/// # Ошибки
/// `AppError::Forbidden` — нет согласия (403); `AppError::Validation` — id не
/// UUID (422); `AppError::NotFound` — задачи нет или она чужая (404).
/// Разобрать тело DELETE (пустое — нет базы). Невалидный JSON / неверный тип — 400
/// (`malformed_body`), что видно клиентскому слою как отказ чтения тела.
fn parse_delete_body(body: &Bytes) -> Result<Option<DateTime<Utc>>, AppError> {
    if body.is_empty() {
        return Ok(None);
    }
    let parsed: DeleteTaskRequest = serde_json::from_slice(body).map_err(|_| {
        AppError::Malformed("ожидалось тело JSON с полем base_updated_at".to_owned())
    })?;
    Ok(parsed.base_updated_at)
}

/// Тело DELETE (необязательное, ТЗ §5.2): только `base_updated_at`.
/// Пустое тело — нет базы.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeleteTaskRequest {
    #[serde(default, rename = "base_updated_at")]
    base_updated_at: Option<DateTime<Utc>>,
}

async fn delete_task(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Bytes,
) -> Result<Response, AppError> {
    let profile = consented_profile(&state, &user).await?;
    let task_id = parse_task_id(&id)?;
    let body_value = parse_delete_body(&body)?;
    let base = base_updated_at(&headers, body_value)?;
    // Считываем задачу до удаления, чтобы понять, была ли у неё привязка к
    // календарю (срок → событие). `repo::delete` возвращает только флаг, а
    // синхронизировать без события нечего.
    let task = repo::get(state.pool(), profile.id, task_id)
        .await
        .map_err(task_error)?
        .ok_or(AppError::NotFound)?;
    if let Some(resp) = ensure_fresh(&task, base) {
        return Ok(resp);
    }
    let deleted = repo::delete(state.pool(), profile.id, task_id)
        .await
        .map_err(task_error)?;
    if !deleted {
        return Err(AppError::NotFound);
    }
    // P6-T1: задача исчезла — напоминание о ней не должно пережить её.
    reminders::cancel_logged(state.pool(), task_id).await;
    // P5-T5c: задача со срока имела событие в календаре. Фаза pull синхронизации
    // убирает «сирот»: как только задача ушла каскадом, её удалённое событие
    // с маркером находим в листинге и удаляем. Триггер — тот же, что у
    // голосового подтверждения.
    sync::enqueue_sync_logged(state.pool(), profile.id, Some(task.id)).await;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// Профиль пользователя с проверкой согласия (bootstrap + 403 без согласия).
///
/// Повторяет `routes::me::require_consent`: без согласия задачи не читаются и
/// не меняются, ответ содержит ссылку на политику (`AppError::Forbidden`).
///
/// # Ошибки
/// `AppError::Forbidden` — согласия нет; `AppError::Database` — сбой БД.
/// Разобрать id задачи из пути.
///
/// # Ошибки
/// `AppError::Validation` — не UUID (422): это не «объект не найден», а
/// неверный параметр пути, и клиенту полезнее увидеть причину.
fn parse_task_id(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::Validation {
        fields: std::collections::BTreeMap::from([(
            "id".to_owned(),
            format!("ожидается UUID задачи, получено {raw:?}"),
        )]),
    })
}

/// Отобразить отказ домена в HTTP-ответ.
///
/// Ключи карты полей приводятся к camelCase контракта (`due_at` → `dueAt`):
/// клиент подставляет их прямо в форму, не зная имён полей домена.
fn domain_error(error: DomainError) -> AppError {
    match error {
        DomainError::Invalid { fields } => AppError::Validation {
            fields: fields
                .into_iter()
                .map(|(field, reason)| (json_field_name(&field), reason))
                .collect(),
        },
        DomainError::BadTransition { from, to } => {
            AppError::Conflict(format!("недопустимый переход статуса: {from} → {to}"))
        }
        DomainError::UnknownStatus(status) => {
            tracing::error!(status, "в БД статус задачи вне домена");
            AppError::Internal
        }
    }
}

/// Имя поля домена (`due_at`) в имя поля контракта (`dueAt`).
fn json_field_name(field: &str) -> String {
    let mut out = String::with_capacity(field.len());
    let mut uppercase_next = false;
    for symbol in field.chars() {
        if symbol == '_' {
            uppercase_next = true;
            continue;
        }
        if uppercase_next {
            out.extend(symbol.to_uppercase());
            uppercase_next = false;
        } else {
            out.push(symbol);
        }
    }
    out
}

/// Отобразить ошибку слоя задач в HTTP-ответ: `Domain` → 422/409/500,
/// `Database` → 500 без внутренних деталей.
fn task_error(error: TaskRepoError) -> AppError {
    match error {
        TaskRepoError::Database(err) => AppError::Database(err),
        TaskRepoError::Domain(err) => domain_error(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_id_must_be_uuid() {
        let id = Uuid::new_v4();
        assert_eq!(
            parse_task_id(&id.to_string()).expect("UUID разбирается"),
            id
        );

        let error = parse_task_id("42").expect_err("не UUID обязан отклоняться");
        assert_eq!(error.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(error.code(), "validation_failed");
    }

    #[test]
    fn invalid_fields_map_to_422_with_details() {
        let error = domain_error(DomainError::Invalid {
            fields: std::collections::BTreeMap::from([
                ("title".to_owned(), "короткий".to_owned()),
                ("due_at".to_owned(), "слишком далеко".to_owned()),
            ]),
        });
        let AppError::Validation { fields } = &error else {
            panic!("ожидался Validation, получено {error:?}");
        };
        assert_eq!(error.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(error.code(), "validation_failed");
        assert!(fields.contains_key("title"));
        assert!(
            fields.contains_key("dueAt"),
            "ключи полей — как в контракте JSON: {fields:?}"
        );
    }

    #[test]
    fn field_names_are_converted_to_camel_case() {
        assert_eq!(json_field_name("title"), "title");
        assert_eq!(json_field_name("due_at"), "dueAt");
        assert_eq!(json_field_name("remind_at"), "remindAt");
        assert_eq!(json_field_name("user_id"), "userId");
        assert_eq!(json_field_name(""), "");
    }

    #[test]
    fn bad_transition_maps_to_409() {
        let error = domain_error(DomainError::BadTransition {
            from: crate::tasks::domain::TaskStatus::Doing,
            to: crate::tasks::domain::TaskStatus::Backlog,
        });
        assert_eq!(error.status(), StatusCode::CONFLICT);
        assert_eq!(error.code(), "conflict");
        // Причина остаётся в логе (Display), а клиенту уходит только общее
        // сообщение — проверено в `error::tests::conflict_maps_to_409_without_details`.
        assert!(
            error.to_string().contains("doing"),
            "в логе причина нужна: {error}"
        );
    }

    #[test]
    fn unknown_status_in_database_is_internal() {
        let error = domain_error(DomainError::UnknownStatus("archived".to_owned()));
        assert_eq!(error.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(error.code(), "internal_error");
    }

    #[test]
    fn database_failure_maps_to_500() {
        let error = task_error(TaskRepoError::Database(sqlx::Error::RowNotFound));
        assert_eq!(error.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(error.code(), "database_error");
    }
}
