//! P8-T2 · админ-маршруты: сводка по системе и журнал действий.
//!
//! Оба маршрута закрыты allowlist'ом из конфигурации и оба пишут в `audit_log`:
//! удачный доступ — действием (`admin.stats`, `admin.audit`), неудачный —
//! [`crate::admin::ACTION_DENIED`] до ответа 403. Идентификаторы в ответе
//! замаскированы той же функцией, что и в логах: журнал читают для наблюдения, а
//! не для выписки персональных данных.

use std::net::IpAddr;

use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, patch};
use axum::{Json, Router};
use serde_json::{Value, json};

use crate::admin::{
    ACTION_AUDIT, ACTION_DENIED, ACTION_FEEDBACK_UPDATE, ACTION_STATS, AUDIT_PAGE, Allowlist,
    AuditEntry, record_logged,
};
use crate::auth::AuthUser;
use crate::error::AppError;
use crate::feedback::dto::{AdminFeedbackItem, AdminFeedbackListResponse, PatchFeedbackRequest};
use crate::feedback::repo;
use crate::feedback::{FeedbackStatus, MAX_NOTE_LEN};
use crate::jobs::queue;
use crate::state::AppState;
use crate::telemetry::mask::Masker;
use uuid::Uuid;

/// Группа админ-маршрутов.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/admin/stats", get(stats))
        .route("/api/v1/admin/audit", get(audit))
        .route("/api/v1/admin/feedback", get(feedback_list))
        .route("/api/v1/admin/feedback/{id}", patch(feedback_patch))
}

/// `GET /api/v1/admin/stats` — агрегаты по системе.
///
/// # Ошибки
/// [`AppError::Unauthorized`] — нет валидного `initData`;
/// [`AppError::AdminOnly`] — пользователь не в списке операторов (403 +
/// запись в аудит); [`AppError::Database`] — сбой выборки.
async fn stats(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
) -> Result<Json<Value>, AppError> {
    require_admin(&state, &user, &headers, ACTION_STATS).await?;
    let pool = state.pool();

    let users: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(pool)
        .await?;
    let tasks_by_status: Vec<(String, i64)> =
        sqlx::query_as("SELECT status::text, count(*) FROM tasks GROUP BY status ORDER BY status")
            .fetch_all(pool)
            .await?;
    let queue_by_kind: Vec<(String, i64)> = sqlx::query_as(
        "SELECT kind, count(*) FROM jobs WHERE status = 'pending' GROUP BY kind ORDER BY kind",
    )
    .fetch_all(pool)
    .await?;
    let failed: i64 = sqlx::query_scalar("SELECT count(*) FROM jobs WHERE status = 'failed'")
        .fetch_one(pool)
        .await?;
    let pending = queue::depth(pool).await?;

    record_logged(
        pool,
        &AuditEntry::admin(user.id, ACTION_STATS, client_ip(&headers)),
    )
    .await;

    let tasks_total: i64 = tasks_by_status.iter().map(|(_, count)| count).sum();
    Ok(Json(json!({
        "users": users,
        "tasks": { "total": tasks_total, "byStatus": pairs(&tasks_by_status) },
        "queue": { "pending": pending, "failed": failed, "byKind": pairs(&queue_by_kind) },
        "admins": Allowlist::from_config(state.config()).len(),
    })))
}

/// `GET /api/v1/admin/audit` — последние события журнала.
///
/// # Ошибки
/// [`AppError::Unauthorized`] — нет валидного `initData`;
/// [`AppError::AdminOnly`] — не оператор (403 + запись в аудит);
/// [`AppError::Database`] — сбой выборки.
async fn audit(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
) -> Result<Json<Value>, AppError> {
    require_admin(&state, &user, &headers, ACTION_AUDIT).await?;
    let pool = state.pool();

    let rows: Vec<AuditRow> = sqlx::query_as(
        "SELECT id, user_id, action, entity, created_at FROM audit_log ORDER BY id DESC LIMIT $1",
    )
    .bind(AUDIT_PAGE)
    .fetch_all(pool)
    .await?;

    record_logged(
        pool,
        &AuditEntry::admin(user.id, ACTION_AUDIT, client_ip(&headers)),
    )
    .await;

    let masker = Masker::from_config(state.config());
    let items: Vec<Value> = rows
        .into_iter()
        .map(|row| {
            json!({
                "id": row.id,
                // Идентификатор отдаём замаскированным: для наблюдения хватает
                // устойчивого псевдонима, полный — в БД.
                "userId": row.user_id.map(|uid| masker.uid(uid)),
                "action": row.action,
                "entity": row.entity,
                "createdAt": row.created_at.to_rfc3339(),
            })
        })
        .collect();

    Ok(Json(json!({ "items": items, "limit": AUDIT_PAGE })))
}

/// Строка журнала для выдачи оператору.
///
/// Отдельная структура, а не кортеж: у кортежа из пяти полей нет имён, и в
/// ответе легко перепутать местами `action` с `entity` — компилятор такого не
/// поймает, типы совпадают.
#[derive(sqlx::FromRow)]
struct AuditRow {
    id: i64,
    user_id: Option<i64>,
    action: String,
    entity: String,
    created_at: chrono::DateTime<chrono::Utc>,
}

/// Пропустить запрос только оператору; остальным — 403 **и** запись в аудит.
///
/// Запись делается до отказа: если сначала ответить, а потом записать, любой
/// сбой журнала превращает попытку доступа в бесследную.
async fn require_admin(
    state: &AppState,
    user: &AuthUser,
    headers: &HeaderMap,
    action: &'static str,
) -> Result<(), AppError> {
    let allowlist = Allowlist::from_config(state.config());
    if allowlist.contains(user.id) {
        return Ok(());
    }

    record_logged(
        state.pool(),
        &AuditEntry::admin(user.id, ACTION_DENIED, client_ip(headers)),
    )
    .await;
    // `tg_user_id` в событие не пишем — его маскирует формат логов (P8-T2).
    tracing::warn!(action, admins = allowlist.len(), "админ-доступ: отказ");
    Err(AppError::AdminOnly)
}

/// Пара «ключ → число» как объект JSON.
fn pairs(rows: &[(String, i64)]) -> Value {
    let mut object = serde_json::Map::new();
    for (key, value) in rows {
        object.insert(key.clone(), json!(value));
    }
    Value::Object(object)
}

// ---------- 0.5.0-1 · заявки обратной связи ----------

/// Параметры фильтра списка (§6.4).
#[derive(Debug, serde::Deserialize)]
struct AdminListQuery {
    status: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

/// `GET /api/v1/admin/feedback` — список заявок (§6.4).
///
/// Фильтр по статусу — `?status=new|triaged|planned|done|rejected` (по умолчанию
/// все); `limit` 1…100 (по умолчанию 50); `offset` ≥ 0. Сортировка
/// `created_at DESC`. В ответе нет `user_id`/`tg_user_id` (§10).
async fn feedback_list(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
    Query(query): Query<AdminListQuery>,
) -> Result<Json<Value>, AppError> {
    // Просмотр списка аудируется по образцу stats (§10): действие ACTION_STATS.
    require_admin(&state, &user, &headers, ACTION_STATS).await?;

    let status = match query.status {
        Some(raw) => {
            let parsed = FeedbackStatus::parse(raw.trim()).ok_or_else(|| {
                AppError::BadRequest(
                    "status должен быть new, triaged, planned, done или rejected".to_owned(),
                )
            })?;
            Some(parsed)
        }
        None => None,
    };

    let limit = match query.limit {
        Some(limit) if (1..=100).contains(&limit) => limit,
        Some(_) => {
            return Err(AppError::BadRequest(
                "limit должен быть в диапазоне 1..100".to_owned(),
            ));
        }
        None => 50,
    };
    let offset = match query.offset {
        Some(offset) if offset >= 0 => offset,
        Some(_) => return Err(AppError::BadRequest("offset должен быть >= 0".to_owned())),
        None => 0,
    };

    let (rows, total) =
        repo::list_admin(state.pool(), status.map(|s| s.as_str()), limit, offset).await?;

    record_logged(
        state.pool(),
        &AuditEntry::admin(user.id, ACTION_STATS, client_ip(&headers)),
    )
    .await;

    let items = rows.iter().map(AdminFeedbackItem::from_row).collect();
    let response = AdminFeedbackListResponse { items, total };
    Ok(Json(
        json!({ "data": serde_json::to_value(&response).unwrap() }),
    ))
}

/// `PATCH /api/v1/admin/feedback/{id}` — смена статуса (§6.4).
///
/// Допустимые переходы — по §1 (`FeedbackStatus::can_transition_to`). Неверный
/// переход → 409. Поле `note` ≤ 500 символов; `null` — заявка сохраняется
/// без замены заметки. Аудит — действием `admin.feedback.update`.
async fn feedback_patch(
    State(state): State<AppState>,
    user: AuthUser,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(body): Json<PatchFeedbackRequest>,
) -> Result<Json<Value>, AppError> {
    require_admin(&state, &user, &headers, ACTION_FEEDBACK_UPDATE).await?;

    let target = FeedbackStatus::parse(body.status.trim()).ok_or_else(|| {
        AppError::BadRequest("status должен быть triaged, planned, done или rejected".to_owned())
    })?;

    let note = match body.note {
        Some(raw) => {
            let trimmed = raw.trim().to_owned();
            if trimmed.chars().count() > MAX_NOTE_LEN {
                return Err(AppError::BadRequest(format!(
                    "note должен быть не длиннее {MAX_NOTE_LEN} символов"
                )));
            }
            Some(trimmed)
        }
        None => None,
    };

    let row = repo::find(state.pool(), id)
        .await?
        .ok_or(AppError::NotFound)?;
    let current = row.status_enum().ok_or_else(|| AppError::Internal)?;
    if !current.can_transition_to(target) {
        return Err(AppError::Conflict(format!(
            "переход {} -> {} недопустим",
            current.as_str(),
            target.as_str()
        )));
    }

    let updated = repo::update_status(state.pool(), id, target.as_str(), note.as_deref()).await?;

    record_logged(
        state.pool(),
        &AuditEntry::admin(user.id, ACTION_FEEDBACK_UPDATE, client_ip(&headers)),
    )
    .await;

    Ok(Json(
        json!({ "data": serde_json::to_value(AdminFeedbackItem::from_row(&updated)).unwrap() }),
    ))
}

/// Адрес источника запроса, если он разобран.
///
/// Значение приходит от прокси (`X-Forwarded-For`/`X-Real-IP`) и является
/// недоверенным: в журнал попадает только то, что разбирается как IP-адрес.
/// Иначе произвольная строка из заголовка оказалась бы в колонке `inet` (а до
/// этого — в логе).
fn client_ip(headers: &HeaderMap) -> Option<IpAddr> {
    let forwarded = headers
        .get("x-forwarded-for")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .map(str::trim)
        .and_then(|value| value.parse().ok());
    forwarded.or_else(|| {
        headers
            .get("x-real-ip")
            .and_then(|value| value.to_str().ok())
            .map(str::trim)
            .and_then(|value| value.parse().ok())
    })
}
