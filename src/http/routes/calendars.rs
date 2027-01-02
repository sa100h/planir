//! P5-T6 · маршруты календаря для Mini App.
//!
//! - `POST   /api/v1/calendars` — подключить календарь; 201 + подключение
//!   (без секретов).
//! - `GET    /api/v1/calendars` — подключения пользователя: статус,
//!   `lastSyncAt`, `createdAt`.
//! - `POST   /api/v1/calendars/{id}/sync` — ручная синхронизация; 202 + `jobId`.
//! - `DELETE /api/v1/calendars/{id}` — отключить; 202 + `jobId` задачи чистки.
//!
//! Все маршруты закрыты extractor'ом [`AuthUser`] (P1-T1) и требуют согласия на
//! обработку ПДн (§3 ТЗ): без согласия — 403.
//!
//! Изоляция пользователей — на уровне данных: каждый запрос фильтруется по
//! `user_id`, поэтому чужое подключение неотличимо от несуществующего (404), а
//! не отдаётся с 403 — по коду ответа нельзя перебирать чужие id.
//!
//! Решения, зафиксированные здесь:
//!
//! 1. **`secret` сохраняется только конвертом AES-256-GCM.** Без ключа
//!    шифрования в состоянии приложения создание отвечает 503, а не пишет
//!    пароль приложения открытым текстом: открытый `config` остаётся только
//!    у стенда, который наполняет базу сам.
//! 2. **`DELETE` не удаляет строку и не идёт в сеть.** Он помечает подключение
//!    `active = false` (синхронизация по нему прекращается сразу) и ставит
//!    задачу `calendar.purge`: сетевая чистка календаря — круг к провайдеру,
//!    и в HTTP-запросе он блокировал бы ответ на секунды, падая при
//!    недоступности CalDAV. Строку подключения убирает задача — **после**
//!    успешной чистки, иначе она потеряет `config` для подключения к
//!    провайдеру (подробности — `src/calendar/purge.rs`).
//! 3. **`POST .../sync` на выключенном подключении — 409**, а не 404: строка
//!    есть, но синхронизировать по ней больше нельзя.

use axum::Json;
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::calendar::purge::enqueue_purge;
use crate::calendar::store;
use crate::calendar::sync::{SyncEnqueue, enqueue_sync_for, secret_envelope, sync_window_key};
use crate::error::AppError;
use crate::http::dto::calendar::{
    BusySlotView, CalendarListResponse, CalendarView, CreateCalendarRequest, QueuedJobResponse,
    UpdateCalendarRequest,
};
use crate::http::reject::JsonBody;
use crate::http::routes::consented_profile;
use crate::state::AppState;

/// Группа маршрутов календаря (P5-T6).
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/calendars",
            get(list_calendars).post(create_calendar),
        )
        .route("/api/v1/calendars/busy", get(busy_slots))
        .route(
            "/api/v1/calendars/{id}",
            delete(delete_calendar).patch(update_calendar),
        )
        .route("/api/v1/calendars/{id}/sync", post(sync_calendar))
}

/// `GET /api/v1/calendars` — подключения пользователя.
///
/// # Ошибки
/// `AppError::Forbidden` — нет согласия (403); `AppError::Database` — сбой БД (500).
async fn list_calendars(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<CalendarListResponse>, AppError> {
    let profile = consented_profile(&state, &user).await?;
    let connections = store::list(state.pool(), profile.id).await?;
    Ok(Json(CalendarListResponse {
        calendars: connections.into_iter().map(CalendarView::from).collect(),
    }))
}

/// `POST /api/v1/calendars` — подключить календарь.
///
/// Секрет шифруется конвертом; в ответе его нет.
///
/// # Ошибки
/// `AppError::Forbidden` — нет согласия (403); `AppError::Validation` — поля
/// (422, в том числе `provider = "google"` — постоянный отказ, решение D7);
/// `AppError::NotReady` — ключ шифрования не настроен (503);
/// `AppError::Internal` — шифрование не удалось (500, детали в логе);
/// `AppError::Database` — сбой БД (500).
async fn create_calendar(
    State(state): State<AppState>,
    user: AuthUser,
    JsonBody(body): JsonBody<CreateCalendarRequest>,
) -> Result<(StatusCode, Json<CalendarView>), AppError> {
    let profile = consented_profile(&state, &user).await?;
    let draft = body.into_draft()?;

    // Без ключа создание отклоняется: писать пароль приложения открытым
    // текстом нельзя, а «сохранить как есть» — именно это и означало бы.
    let Some(keyring) = state.calendar_keyring() else {
        tracing::warn!(
            user_id = %profile.id,
            "календарь: CALENDAR_ENCRYPTION_KEY не задан — создание подключения отклонено"
        );
        return Err(AppError::NotReady(
            "календарь: ключ шифрования секретов не настроен",
        ));
    };

    let config = secret_envelope(
        keyring,
        &draft.base_url,
        Some(&draft.username),
        Some(&draft.secret),
    )
    .map_err(|err| {
        // Причина — в лог, клиенту — общая внутренняя ошибка: в тексте шифра
        // не должно быть ни секрета, ни его частей.
        tracing::error!(user_id = %profile.id, error = %err, "календарь: секрет не зашифрован");
        AppError::Internal
    })?;

    let connection = store::create(
        state.pool(),
        profile.id,
        &draft.provider,
        &draft.folder,
        &draft.access_mode,
        draft.display_name.as_deref(),
        &config,
    )
    .await?;
    tracing::info!(
        user_id = %profile.id,
        connection_id = %connection.id,
        provider = %connection.provider,
        folder = %connection.folder,
        key_id = keyring.primary_key_id().unwrap_or_default(),
        "календарь: подключение создано"
    );
    Ok((StatusCode::CREATED, Json(CalendarView::from(connection))))
}

/// `PATCH /api/v1/calendars/{id}` — обновить режим доступа и имя (v0.8.0-3).
///
/// Валидация (t_45356f10 · блокер 3):
/// * `accessMode` ∈ {`read`, `write`, `read_write`} — иначе 422 (CHECK-констрейнт
///   в БД отдал бы 500; валидируем до записи).
/// * Переход на `write` из `read`/`read_write` — чистит слоты занятости
///   ([`crate::calendar::busy::clear_busy_slots`]): режим `write` не читает чужую
///   занятость, старые слоты неактуальны.
/// * Понижение до `read` серверные события НЕ удаляет (только `cleanupRemote=true`).
///
/// # Ошибки
/// `AppError::Forbidden` — нет согласия (403); `AppError::Validation` — id не
/// UUID или неверный `accessMode` (422); `AppError::NotFound` — подключения нет
/// или оно чужое (404).
async fn update_calendar(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
    Query(query): Query<std::collections::HashMap<String, String>>,
    JsonBody(body): JsonBody<UpdateCalendarRequest>,
) -> Result<Json<CalendarView>, AppError> {
    let profile = consented_profile(&state, &user).await?;
    let connection_id = parse_connection_id(&id)?;

    // Валидация accessMode до записи в БД (иначе CHECK даст 500).
    if body.access_mode.as_deref().is_some_and(|m| {
        !matches!(
            m,
            store::ACCESS_READ | store::ACCESS_WRITE | store::ACCESS_READ_WRITE
        )
    }) {
        return Err(AppError::Validation {
            fields: std::collections::BTreeMap::from([(
                "accessMode".to_owned(),
                "допустимые значения: read, write, read_write".to_owned(),
            )]),
        });
    }

    // Читаем старое подключение, чтобы определить переход режима.
    let old_connection = store::get(state.pool(), profile.id, connection_id)
        .await?
        .ok_or(AppError::NotFound)?;

    let connection = store::update_access(
        state.pool(),
        profile.id,
        connection_id,
        body.access_mode.as_deref(),
        body.display_name.as_deref(),
    )
    .await?
    .ok_or(AppError::NotFound)?;

    // Переход на write: чистим слоты занятости (режим write их не читает).
    let new_mode = connection.access_mode.as_str();
    let old_mode = old_connection.access_mode.as_str();
    if new_mode == store::ACCESS_WRITE && old_mode != store::ACCESS_WRITE {
        crate::calendar::busy::clear_busy_slots(state.pool(), connection_id).await?;
        tracing::info!(
            connection_id = %connection_id,
            old_mode = %old_mode,
            new_mode = %new_mode,
            "календарь: переход на write — слоты занятости очищены"
        );
    }

    // Понижение до read: серверные события удаляются только при cleanupRemote=true
    // (t_8a0b02a2 · блокер 3). Ставится задача calendar.cleanup_remote: воркер
    // удалит события с сервера, строка подключения останется.
    if new_mode == store::ACCESS_READ && old_mode != store::ACCESS_READ {
        let cleanup = query
            .get("cleanupRemote")
            .map(|v| v == "true")
            .unwrap_or(false);
        if cleanup {
            // Ставим задачу очистки серверных событий.
            let (job_id, queued) = crate::calendar::purge::enqueue_cleanup_remote(
                state.pool(),
                profile.id,
                connection_id,
            )
            .await?;
            tracing::info!(
                connection_id = %connection_id,
                %job_id,
                queued,
                "календарь: понижение до read с cleanupRemote=true — задача очистки поставлена"
            );
        } else {
            tracing::info!(
                connection_id = %connection_id,
                "календарь: понижение до read — серверные события оставлены (cleanupRemote=false)"
            );
        }
    }

    Ok(Json(CalendarView::from(connection)))
}

/// `GET /api/v1/calendars/busy?from=<ISO>&to=<ISO>` — занятость пользователя (v0.8.0-3).
///
/// # Ошибки
/// `AppError::Forbidden` — нет согласия (403); `AppError::Validation` — окно > 90 дней
/// или параметры не разобраны (422).
async fn busy_slots(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<Vec<BusySlotView>>, AppError> {
    let profile = consented_profile(&state, &user).await?;

    let from = query
        .get("from")
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.with_timezone(&Utc))
        .ok_or_else(|| AppError::Validation {
            fields: std::collections::BTreeMap::from([(
                "from".to_owned(),
                "ISO 8601 дата (например 2027-01-01T00:00:00Z)".to_owned(),
            )]),
        })?;

    let to = query
        .get("to")
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.with_timezone(&Utc))
        .ok_or_else(|| AppError::Validation {
            fields: std::collections::BTreeMap::from([(
                "to".to_owned(),
                "ISO 8601 дата (например 2027-01-31T23:59:59Z)".to_owned(),
            )]),
        })?;

    if to < from {
        return Err(AppError::Validation {
            fields: std::collections::BTreeMap::from([(
                "to".to_owned(),
                "должно быть после from".to_owned(),
            )]),
        });
    }

    // Граница окна — строго по Duration, а не num_days() (t_45356f10 · блокер 5):
    // num_days() округляет вниз, окно 90 дней + 23 ч проходило проверку.
    let window = to - from;
    if window > chrono::Duration::days(90) {
        return Err(AppError::Validation {
            fields: std::collections::BTreeMap::from([(
                "window".to_owned(),
                "максимум 90 дней".to_owned(),
            )]),
        });
    }

    let slots = crate::calendar::busy::list_busy_slots(state.pool(), profile.id, from, to).await?;

    Ok(Json(
        slots
            .into_iter()
            .map(|slot| BusySlotView {
                id: slot.id,
                connection_id: slot.connection_id,
                starts_at: slot.starts_at,
                ends_at: slot.ends_at,
                is_all_day: slot.is_all_day,
                summary: slot.summary,
            })
            .collect(),
    ))
}

/// `POST /api/v1/calendars/{id}/sync` — поставить синхронизацию вручную.
///
/// Ключ идемпотентности — окно дебаунса (P5-T5c), поэтому нажатие «обновить»
/// несколько раз подряд ставит одну задачу: `queued = false` означает, что
/// строка уже стоит.
///
/// # Ошибки
/// `AppError::Forbidden` — нет согласия (403); `AppError::Validation` — id не
/// UUID (422); `AppError::NotFound` — подключения нет или оно чужое (404);
/// `AppError::Conflict` — подключение выключено (409).
async fn sync_calendar(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> Result<(StatusCode, Json<QueuedJobResponse>), AppError> {
    let profile = consented_profile(&state, &user).await?;
    let connection_id = parse_connection_id(&id)?;

    let connection = store::get(state.pool(), profile.id, connection_id)
        .await?
        .ok_or(AppError::NotFound)?;
    if !connection.active {
        return Err(AppError::Conflict(
            "подключение выключено: синхронизация по нему не идёт".to_owned(),
        ));
    }

    let job_id = sync_window_key(connection_id, Utc::now());
    let outcome = enqueue_sync_for(state.pool(), profile.id, connection_id, None).await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(QueuedJobResponse {
            job_id,
            queued: matches!(outcome, SyncEnqueue::Queued(_)),
        }),
    ))
}

/// `DELETE /api/v1/calendars/{id}` — отключить календарь.
///
/// Подключение выключается сразу, чистка календаря уходит задачей
/// `calendar.purge`; строка подключения остаётся до её выполнения.
///
/// # Ошибки
/// `AppError::Forbidden` — нет согласия (403); `AppError::Validation` — id не
/// UUID (422); `AppError::NotFound` — подключения нет, оно чужое или уже
/// выключено (404).
async fn delete_calendar(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> Result<(StatusCode, Json<QueuedJobResponse>), AppError> {
    let profile = consented_profile(&state, &user).await?;
    let connection_id = parse_connection_id(&id)?;

    let connection = store::deactivate(state.pool(), profile.id, connection_id)
        .await?
        .ok_or(AppError::NotFound)?;
    let (job_id, queued) = enqueue_purge(state.pool(), profile.id, connection.id).await?;
    tracing::info!(
        user_id = %profile.id,
        connection_id = %connection.id,
        %job_id,
        "календарь: подключение выключено, чистка поставлена"
    );
    Ok((
        StatusCode::ACCEPTED,
        Json(QueuedJobResponse { job_id, queued }),
    ))
}

/// Разобрать id подключения из пути.
///
/// # Ошибки
/// `AppError::Validation` — не UUID (422): это неверный параметр пути, и
/// клиенту полезнее увидеть причину, чем 404.
fn parse_connection_id(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::Validation {
        fields: std::collections::BTreeMap::from([(
            "id".to_owned(),
            format!("ожидается UUID подключения, получено {raw:?}"),
        )]),
    })
}
