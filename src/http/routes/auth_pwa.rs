//! PWA-вход по коду из бота (0.6.0-1, ТЗ docs/ops/pwa-tz.md §3).
//!
//! Контракты §3.2–3.3:
//! - `POST /api/v1/auth/pwa/start` — заявка на вход: `201` +
//!   `{request_id, code, bot_username, deep_link, expires_in, poll_interval}`;
//! - `GET /api/v1/auth/pwa/status?request_id=<uuid>` — `{status: "pending"|"approved"|"consumed"|"rejected"|"expired"}`;
//!   ровно один раз при переходе в `approved` дописывается `{token, device_name}`;
//!   неизвестный `request_id` → `404` без деталей;
//! - `POST /api/v1/auth/pwa/logout` — отзыв токена текущего устройства (Bearer), `204`;
//! - `GET /api/v1/auth/pwa/devices` — `{devices: [{id, device_name, created_at, last_seen_at, current}]}`, только
//!   активные, `last_seen_at DESC`, `current=true` только у Bearer-устройства;
//! - `DELETE /api/v1/auth/pwa/devices/{id}` — отзыв устройства, `204`/`404`.
//!
//! Существующий Mini App-режим (initData) не затрагивается: экстрактор
//! [`AuthUser`] остаётся двухпутевым. Токен хранится только как `sha256(token)`;
//! секреты и `tg_user_id` в ответ не попадают.

use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use sqlx::Row as _;
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::AppError;
use crate::http::middleware::ratelimit::{anonymous_subject, client_ip_for};
use crate::pwa::{
    format_code, generate_code, generate_token_bytes, normalize_device_name, sha256_token,
    token_from_bytes,
};
use crate::ratelimit::{self, Decision, Scope};
use crate::state::AppState;
use crate::users;

/// Время жизни заявки на вход (ТЗ §3.2: `expires_in: 600`).
const START_TTL_SECS: i64 = 600;
/// Интервал опроса статуса (ТЗ §3.2: `poll_interval: 2`).
const POLL_INTERVAL_SECS: i64 = 2;
/// Максимум попыток генерации кода до перерода — коллизии среди `pending` редки
/// (~1e-6 на одну пару), но гонка двух одновременно создающих запросов
/// возможна.
const MAX_CODE_ATTEMPTS: usize = 8;

/// Группа маршрутов PWA-входа.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/auth/pwa/start", post(start))
        .route("/api/v1/auth/pwa/status", get(status))
        .route("/api/v1/auth/pwa/logout", post(logout))
        .route("/api/v1/auth/pwa/devices", get(devices))
        .route("/api/v1/auth/pwa/devices/{id}", delete(delete_device))
}

#[derive(Debug, Deserialize)]
struct StartBody {
    device_name: Option<String>,
}

#[derive(Debug, Serialize)]
struct StartResponse {
    request_id: Uuid,
    code: String,
    bot_username: String,
    deep_link: String,
    expires_in: i64,
    poll_interval: i64,
}

#[derive(Debug, Serialize)]
struct StatusResponse {
    status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    device_name: Option<String>,
}

#[derive(Debug, Serialize)]
struct DevicesResponse {
    devices: Vec<DeviceEntry>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DeviceEntry {
    id: Uuid,
    device_name: String,
    created_at: chrono::DateTime<chrono::Utc>,
    last_seen_at: chrono::DateTime<chrono::Utc>,
    current: bool,
}

/// Читает тело запроса как один байтовый буфер (лимит §7 — 64 КБ, глобально
/// 128 КБ).
async fn read_body(request: Request) -> Result<Vec<u8>, AppError> {
    let (_parts, body) = request.into_parts();
    let bytes = axum::body::to_bytes(body, 64 * 1024)
        .await
        .map_err(|_| AppError::Malformed("тело запроса не прочитано".into()))?;
    Ok(bytes.to_vec())
}

/// Парсит JSON-тело: отсечение 422 по схеме, 400 по синтаксису
/// (тот же контракт, что у `JsonBody`).
fn parse_json<T: serde::de::DeserializeOwned>(raw: &[u8]) -> Result<T, AppError> {
    let effective = if raw.is_empty() {
        b"{}".as_slice()
    } else {
        raw
    };
    serde_json::from_slice(effective).map_err(|err| {
        if err.is_data() {
            AppError::BadRequest(err.to_string())
        } else {
            AppError::Malformed(err.to_string())
        }
    })
}

/// Запрос на вход: создающий новый `pwa_login_requests` row.
async fn start(
    State(state): State<AppState>,
    request: Request,
) -> Result<(StatusCode, Json<StartResponse>), AppError> {
    let ip = client_ip_for(&request, state.config());
    let subject = match ip.as_deref() {
        Some(ip) => anonymous_subject(ip),
        None => "anon:unknown".to_owned(),
    };
    if let Decision::Limited { retry_after } =
        ratelimit::check(&state, Scope::PwaStart, &subject).await
    {
        return Err(AppError::TooManyRequests { retry_after });
    }

    let raw = read_body(request).await?;
    let body: StartBody = parse_json(&raw)?;

    // device_name опционален; нормализуем (обрезать до 64 символов, вычистить
    // управляющие). Пустой после нормализации — хранится как ''.
    let device_name =
        normalize_device_name(body.device_name.as_deref().unwrap_or("")).unwrap_or_default();

    let pool = state.pool();

    // ТЗ §3.1: заявки старше суток чистятся (при создании нового запроса).
    // Ошибка очистки не должна ронять создание заявки — лог и продолжаем.
    if let Err(err) =
        sqlx::query("DELETE FROM pwa_login_requests WHERE expires_at < now() - interval '1 day'")
            .execute(pool)
            .await
    {
        tracing::warn!(error = %err, "pwa: очистка старых заявок не удалась");
    }

    let expires_at = chrono::Utc::now() + chrono::Duration::seconds(START_TTL_SECS);
    let created_ip = ip.filter(|s| !s.is_empty());

    let mut request_id: Option<Uuid> = None;
    let mut code: Option<String> = None;
    for _ in 0..MAX_CODE_ATTEMPTS {
        let code_u32 = generate_code();
        let code_str = format_code(code_u32);
        let rid = Uuid::new_v4();
        let result = sqlx::query(
            "INSERT INTO pwa_login_requests (id, code, status, device_name, expires_at, created_ip) \
             VALUES ($1, $2, 'pending', $3, $4, $5)",
        )
        .bind(rid)
        .bind(&code_str)
        .bind(&device_name)
        .bind(expires_at)
        .bind(&created_ip)
        .execute(pool)
        .await;
        match result {
            Ok(_) => {
                request_id = Some(rid);
                code = Some(code_str);
                break;
            }
            Err(err) => {
                // Конкурентное создание: тот же код среди pending — генератор
                // переродит новый код.
                if let Some(db_err) = err.as_database_error()
                    && db_err.code().as_deref() == Some("23505")
                {
                    continue;
                }
                return Err(err.into());
            }
        }
    }
    let (Some(rid), Some(code)) = (request_id, code) else {
        return Err(AppError::Internal);
    };

    // bot_username: из конфигурации (без ведущего @). Без него deep_link нельзя
    // собрать — сервис не готов.
    let bot_username = match state.config().telegram_bot_username.as_deref() {
        Some(name) => name.trim_start_matches('@').trim().to_owned(),
        None => return Err(AppError::NotReady("bot_username не сконфигурирован")),
    };
    if bot_username.is_empty() {
        return Err(AppError::NotReady("bot_username не сконфигурирован"));
    }
    let deep_link = crate::pwa::deep_link(&bot_username, rid);

    Ok((
        StatusCode::CREATED,
        Json(StartResponse {
            request_id: rid,
            code,
            bot_username,
            deep_link,
            expires_in: START_TTL_SECS,
            poll_interval: POLL_INTERVAL_SECS,
        }),
    ))
}

/// Опрос статуса: pending → expired при истечении, approved → consumed (ровно
/// один раз, токен), rejected/consumed/expired без изменений.
async fn status(
    State(state): State<AppState>,
    request: Request,
) -> Result<Json<StatusResponse>, AppError> {
    let ip = client_ip_for(&request, state.config());
    let subject = match ip.as_deref() {
        Some(ip) => anonymous_subject(ip),
        None => "anon:unknown".to_owned(),
    };
    if let Decision::Limited { retry_after } =
        ratelimit::check(&state, Scope::PwaStatus, &subject).await
    {
        return Err(AppError::TooManyRequests { retry_after });
    }

    let headers = request.headers().clone();
    let raw_query = request.uri().query().unwrap_or_default().to_owned();
    let mut request_id: Option<Uuid> = None;
    for pair in raw_query.split('&') {
        if let Some((key, val)) = pair.split_once('=')
            && key == "request_id"
        {
            request_id = Uuid::parse_str(val).ok();
        }
    }
    let Some(request_id) = request_id else {
        return Err(AppError::BadRequest("request_id обязателен".into()));
    };

    let pool = state.pool();
    let row = sqlx::query(
        "SELECT id, status, tg_user_id, device_name, created_ip, expires_at \
         FROM pwa_login_requests WHERE id = $1",
    )
    .bind(request_id)
    .fetch_optional(pool)
    .await?
    .ok_or(AppError::NotFound)?;

    let row_status: String = row.try_get("status")?;
    let row_device_name: String = row.try_get("device_name")?;
    let row_expires_at: chrono::DateTime<chrono::Utc> = row.try_get("expires_at")?;
    let row_tg_user_id: Option<i64> = row.try_get("tg_user_id")?;
    let row_created_ip: Option<String> = row.try_get("created_ip")?;

    match row_status.as_str() {
        "pending" => {
            // Истёкшая заявка → expired (единственный срок жизни).
            if crate::pwa::effective_request_status(
                &row_status,
                row_expires_at,
                chrono::Utc::now(),
            ) == "expired"
            {
                sqlx::query(
                    "UPDATE pwa_login_requests SET status = 'expired' \
                     WHERE id = $1 AND status = 'pending'",
                )
                .bind(request_id)
                .execute(pool)
                .await?;
                return Ok(Json(StatusResponse {
                    status: "expired".into(),
                    token: None,
                    device_name: None,
                }));
            }
            Ok(Json(StatusResponse {
                status: "pending".into(),
                token: None,
                device_name: None,
            }))
        }
        "approved" => {
            // approved → consumed атомарно: ровно один клиент получит токен.
            let consumed = sqlx::query(
                "UPDATE pwa_login_requests SET status = 'consumed', consumed_at = now() \
                 WHERE id = $1 AND status = 'approved'",
            )
            .bind(request_id)
            .execute(pool)
            .await?;
            if consumed.rows_affected() == 0 {
                return Ok(Json(StatusResponse {
                    status: "consumed".into(),
                    token: None,
                    device_name: None,
                }));
            }

            // Создаём устройство.
            let tg_user_id =
                row_tg_user_id.ok_or(AppError::NotReady("заявка approved без tg_user_id"))?;
            let profile = users::ensure_user(pool, tg_user_id).await?;
            let token = token_from_bytes(&generate_token_bytes());
            let token_hash = sha256_token(&token);
            let user_agent = headers
                .get(axum::http::header::USER_AGENT)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.chars().take(256).collect::<String>());
            let last_ip = ip.filter(|s| !s.is_empty()).or(row_created_ip);
            let device_id = Uuid::new_v4();
            sqlx::query(
                "INSERT INTO pwa_devices (id, user_id, token_hash, device_name, user_agent, last_ip, created_at, last_seen_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, now(), now())",
            )
            .bind(device_id)
            .bind(profile.id)
            .bind(token_hash)
            .bind(&row_device_name)
            .bind(&user_agent)
            .bind(&last_ip)
            .execute(pool)
            .await?;

            // Уведомление о новом устройстве (§3.5) — fire-and-forget; сбой
            // уведомления не должен ронять опрос.
            notify_new_device(
                state.bot_api(),
                tg_user_id,
                &row_device_name,
                &last_ip,
                device_id,
            )
            .await;

            Ok(Json(StatusResponse {
                status: "approved".into(),
                token: Some(token),
                device_name: Some(row_device_name),
            }))
        }
        "consumed" => Ok(Json(StatusResponse {
            status: "consumed".into(),
            token: None,
            device_name: None,
        })),
        "rejected" => Ok(Json(StatusResponse {
            status: "rejected".into(),
            token: None,
            device_name: None,
        })),
        "expired" => Ok(Json(StatusResponse {
            status: "expired".into(),
            token: None,
            device_name: None,
        })),
        // Неизвестный статус: не выдаём ничего.
        _ => Err(AppError::Internal),
    }
}

/// Отзыв токена текущего устройства (Bearer). Повторный вызов → 401 экстрактора
/// (токен уже отозван).
async fn logout(State(state): State<AppState>, user: AuthUser) -> Result<Response, AppError> {
    let Some(device_id) = user.device_id else {
        return Err(AppError::BadRequest(
            "logout доступен только по Bearer-токену (initData-вход — нечего отзывать)".into(),
        ));
    };
    sqlx::query("UPDATE pwa_devices SET revoked_at = now() WHERE id = $1 AND revoked_at IS NULL")
        .bind(device_id)
        .execute(state.pool())
        .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// Список активных устройств (initData или Bearer).
async fn devices(
    State(state): State<AppState>,
    user: AuthUser,
) -> Result<Json<DevicesResponse>, AppError> {
    let profile = users::ensure_user(state.pool(), user.id).await?;
    let rows = sqlx::query(
        "SELECT id, device_name, created_at, last_seen_at \
         FROM pwa_devices WHERE user_id = $1 AND revoked_at IS NULL \
         ORDER BY last_seen_at DESC",
    )
    .bind(profile.id)
    .fetch_all(state.pool())
    .await?;

    let mut devices = Vec::with_capacity(rows.len());
    for row in &rows {
        let id: Uuid = row.try_get("id")?;
        devices.push(DeviceEntry {
            id,
            device_name: row.try_get("device_name")?,
            created_at: row.try_get("created_at")?,
            last_seen_at: row.try_get("last_seen_at")?,
            current: Some(id) == user.device_id,
        });
    }

    Ok(Json(DevicesResponse { devices }))
}

/// Отзыв устройства по id. Чужое/неактивное — `404` без деталей.
async fn delete_device(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<String>,
) -> Result<Response, AppError> {
    let device_id = Uuid::parse_str(&id)
        .map_err(|_| AppError::BadRequest("id устройства не является UUID".into()))?;
    let profile = users::ensure_user(state.pool(), user.id).await?;

    let row = sqlx::query("SELECT id, revoked_at FROM pwa_devices WHERE id = $1 AND user_id = $2")
        .bind(device_id)
        .bind(profile.id)
        .fetch_optional(state.pool())
        .await?;

    let Some(row) = row else {
        return Err(AppError::NotFound);
    };
    let revoked_at: Option<chrono::DateTime<chrono::Utc>> = row.try_get("revoked_at")?;
    if revoked_at.is_some() {
        return Err(AppError::NotFound);
    }

    sqlx::query("UPDATE pwa_devices SET revoked_at = now() WHERE id = $1")
        .bind(device_id)
        .execute(state.pool())
        .await?;

    Ok(StatusCode::NO_CONTENT.into_response())
}

/// Уведомление о новом устройстве: текст + inline-кнопка «Отозвать».
/// Сбой отправки — warn, не ошибка ответа.
async fn notify_new_device(
    bot_api: Option<&std::sync::Arc<crate::bot::api::BotApi>>,
    tg_user_id: i64,
    device_name: &str,
    last_ip: &Option<String>,
    device_id: Uuid,
) {
    let Some(bot) = bot_api else {
        return;
    };

    let device_label = if device_name.trim().is_empty() {
        "(без имени)".to_owned()
    } else {
        device_name.to_owned()
    };
    let now = chrono::Utc::now().format("%d.%m.%Y %H:%M UTC");
    let mut text = format!(
        "Вход в приложение «Планир» с нового устройства\n\nУстройство: {device_label}\nВремя: {now}"
    );
    if let Some(ip) = last_ip
        && !ip.is_empty()
    {
        text.push_str(&format!("\nIP: {ip}"));
    }

    let keyboard = teloxide::types::InlineKeyboardMarkup::new([[
        teloxide::types::InlineKeyboardButton::callback(
            "Отозвать",
            crate::bot::handlers::callbacks::CallbackAction::PwaRevoke { device_id }.encode(),
        ),
    ]]);

    if let Err(err) = bot.send_message(tg_user_id, &text, Some(&keyboard)).await {
        tracing::warn!(error = %err, "pwa: уведомление о новом устройстве не доставлено");
    }
}
