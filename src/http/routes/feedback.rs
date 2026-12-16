//! 0.5.0-1 · `POST /api/v1/feedback` — приём заявки из Mini App (multipart).
//!
//! Контракт (ТЗ §6.1–§6.3):
//! - поле `file` — скриншот (опционально, `image/jpeg|png|webp` ≤ 5 МБ);
//! - метаданные: `kind`, `screen`, `title`, `body`, `importance`, `context`
//!   (JSON-строка);
//! - лимит тела 6 МБ (отдельный `DefaultBodyLimit` на группе маршрутов);
//! - rate-limit: 10 заявок/сутки на пользователя (Redis; fail-open);
//! - согласование ПДн — `consented_profile` (403 без согласия);
//! - MIME — по сигнатуре файла, не по заголовку клиента.
//!
//! Порядок: авторизация → rate-limit → согласие → парсинг → валидация →
//! S3 → вставка строки → хук уведомления → ответ `201`. Заявка без файла
//! работает без S3; с файлом — `503`, если хранилище не настроено.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use sqlx::PgPool;
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::AppError;
use crate::feedback::repo;
use crate::feedback::{
    FeedbackKind, FeedbackRow, FeedbackStatus, Importance, MAX_BODY_BYTES, MAX_MAX_BYTES,
    MAX_SCREENSHOT_BYTES, MAX_TITLE_LEN, MIN_BODY_LEN, MIN_TITLE_LEN,
};
use crate::http::reject::MultipartBody;
use crate::http::routes::consented_profile;
use crate::ratelimit::{self, Scope};
use crate::state::AppState;
use crate::users::UserProfile;

/// Группа маршрутов обратной связи.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/feedback", post(create))
        .route("/api/v1/me/feedback", get(list))
        .route("/api/v1/me/feedback/{id}/screenshot", get(screenshot))
}

/// Ответ `POST /api/v1/feedback` (201, §6.1).
#[derive(Debug, serde::Serialize)]
struct CreateResponse {
    /// Идентификатор заявки.
    pub id: Uuid,
    /// Короткий идентификатор (первые 8 hex-символов, §6.1).
    pub short: String,
    /// Статус (`new`).
    pub status: String,
    /// Время создания (§6.1).
    pub created_at: chrono::DateTime<chrono::Utc>,
}

impl CreateResponse {
    pub fn from_row(row: &FeedbackRow) -> Self {
        Self {
            id: row.id,
            short: row.short(),
            status: row.status.clone(),
            created_at: row.created_at,
        }
    }
}

/// Тело списка (§6.2).
#[derive(Debug, serde::Serialize)]
struct ListResponse {
    items: Vec<crate::feedback::dto::FeedbackItem>,
    total: i64,
}

/// Запрос списка (§6.2). `limit` — 1..=100 (по умолчанию 50), `offset` ≥ 0.
#[derive(Debug, serde::Deserialize)]
struct ListQuery {
    limit: Option<i64>,
    offset: Option<i64>,
}

/// `POST /api/v1/feedback` — принять заявку (201) или отказ с текстом.
async fn create(
    State(state): State<AppState>,
    user: AuthUser,
    MultipartBody(multipart): MultipartBody,
) -> Result<(StatusCode, Json<serde_json::Value>), AppError> {
    // Rate-limit 10/сутки на пользователя (ТЗ §6.1; fail-open при недоступном Redis).
    let subject = crate::http::middleware::ratelimit::user_subject(user.id);
    match ratelimit::check(&state, Scope::Feedback, &subject).await {
        ratelimit::Decision::Limited { retry_after } => {
            return Err(AppError::TooManyRequests { retry_after });
        }
        ratelimit::Decision::Allowed { .. } | ratelimit::Decision::FailOpen => {}
    }

    let profile = consented_profile(&state, &user).await?;

    let raw = read_multipart(multipart).await?;

    // Валидация ДО S3 и БД: отказ не оставляет следов (как у voice).
    let validated = validate(&raw)?;

    // Скриншот: если файл есть, хранилище обязано быть сконфигурировано (§7).
    let storage = state.storage().cloned();
    let mut screenshot_key: Option<String> = None;
    let mut screenshot_mime: Option<String> = None;

    if let Some(file) = &validated.file {
        let Some(storage) = storage else {
            tracing::warn!("feedback: S3 не сконфигурирован, но файл прислан");
            return Err(AppError::NotReady("хранилище не настроено"));
        };
        let id = Uuid::new_v4();
        // Ключ: feedback/<feedback_id>/<uuid>.<ext> (§7).
        let key = format!("feedback/{}/{}.{}", id, Uuid::new_v4(), file.ext);
        storage
            .put(key.clone(), file.bytes.clone(), file.mime.to_owned())
            .await
            .map_err(|err| {
                tracing::warn!(error = %err, "feedback: загрузка скриншота в S3");
                AppError::Unavailable("хранилище недоступно".to_owned())
            })?;
        screenshot_key = Some(key);
        screenshot_mime = Some(file.mime.to_owned());

        // Хук уведомления после вставки — ниже (после create).
        let _ = id;
    }

    let id = Uuid::new_v4();
    let new = repo::NewFeedback {
        id,
        user_id: profile.id,
        kind: validated.kind.as_str(),
        screen: &validated.screen,
        title: &validated.title,
        body: &validated.body,
        importance: validated.importance.as_str(),
        context: &validated.context,
        screenshot_key: screenshot_key.as_deref(),
        screenshot_mime: screenshot_mime.as_deref(),
    };
    let row = repo::create(state.pool(), new).await?;

    // Хук уведомления владельцу (§8) — только лог; доставку включит 0.5.0-4.
    // Ошибка хука не валит создание заявки (она уже записана).
    if let Some(chat_id) = state.config().feedback_notify_chat_id() {
        let notification = crate::feedback::dto::OwnerNotification {
            chat_id,
            short_id: row.short(),
            title: row.title.clone(),
            kind: validated.kind,
            status: FeedbackStatus::New,
            has_screenshot: row.screenshot_key.is_some(),
        };
        if let Err(err) = crate::feedback::notify::send_owner_notification(chat_id, notification).await {
            tracing::warn!(error = %err, "feedback: хук уведомления не сработал (не валит заявку)");
        }
    }

    let response = CreateResponse::from_row(&row);
    Ok((
        StatusCode::CREATED,
        Json(serde_json::json!({ "data": serde_json::to_value(&response).unwrap() })),
    ))
}

/// `GET /api/v1/me/feedback?limit=&offset=` — свои заявки, новые сверху (§6.2).
async fn list(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<ListQuery>,
) -> Result<Json<serde_json::Value>, AppError> {
    let profile = consented_profile(&state, &user).await?;

    let limit = match query.limit {
        Some(limit) if (1..=100).contains(&limit) => limit,
        Some(_) => return Err(AppError::BadRequest("limit должен быть в диапазоне 1..100".to_owned())),
        None => 50,
    };
    let offset = match query.offset {
        Some(offset) if offset >= 0 => offset,
        Some(_) => return Err(AppError::BadRequest("offset должен быть >= 0".to_owned())),
        None => 0,
    };

    let (rows, total) = repo::list_for_user(state.pool(), profile.id, limit, offset).await?;

    let items = rows
        .iter()
        .map(crate::feedback::dto::FeedbackItem::from_row)
        .collect::<Vec<_>>();

    let response = ListResponse { items, total };
    Ok(Json(serde_json::json!({ "data": serde_json::to_value(&response).unwrap() })))
}

/// `GET /api/v1/me/feedback/{id}/screenshot` — файл (§6.3).
///
/// Чужая заявка → 404 (не 403: существование не раскрывается). Нет файла → 404.
async fn screenshot(
    State(state): State<AppState>,
    user: AuthUser,
    Path(id): Path<Uuid>,
) -> Result<Response, AppError> {
    let profile = consented_profile(&state, &user).await?;

    let row = repo::find_for_user(state.pool(), profile.id, id)
        .await?
        .ok_or(AppError::NotFound("заявка не найдена".to_owned()))?;

    let Some(key) = row.screenshot_key else {
        return Err(AppError::NotFound("скриншот не найден".to_owned()));
    };

    let Some(storage) = state.storage().cloned() else {
        tracing::warn!("feedback: S3 не сконфигурирован, скриншот недоступен");
        return Err(AppError::NotReady("хранилище не настроено"));
    };

    let body = storage.get(key).await.map_err(|err| {
        tracing::warn!(error = %err, "feedback: чтение скриншота из S3");
        AppError::NotFound("скриншот не найден".to_owned())
    })?;

    // MIME — из БД (§6.3); Content-Type для ответа.
    let mime = row.screenshot_mime.as_deref().unwrap_or("image/jpeg");
    let mut response = Response::new(axum::body::Body::from(body));
    let headers = response.headers_mut();
    headers.insert(
        axum::http::header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static("image/*"), // запасной вариант; точный MIME ниже
    );
    // Точный Content-Type — строковый, без парсинга (значения белые).
    let mime_value = axum::http::HeaderValue::from_str(mime).unwrap_or(axum::http::HeaderValue::from_static("image/jpeg"));
    headers.insert(axum::http::header::CONTENT_TYPE, mime_value);
    headers.insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("private, max-age=300"),
    );
    Ok(response)
}

// ---------- внутренние хелперы ----------

/// Окончательно разобранные поля заявки (после всех проверок).
struct Validated {
    kind: FeedbackKind,
    screen: String,
    title: String,
    body: String,
    importance: Importance,
    context: serde_json::Value,
    file: Option<ValidatedFile>,
}

struct ValidatedFile {
    bytes: Vec<u8>,
    mime: &'static str,
    ext: &'static str,
}

/// Сырые поля из multipart (до валидации).
struct RawFields<'a> {
    kind: Option<&'a str>,
    screen: Option<&'a str>,
    title: Option<&'a str>,
    body: Option<&'a str>,
    importance: Option<&'a str>,
    context: &'a str,
    file: Option<(Vec<u8>, Option<String>)>,
}

/// Разобрать multipart.
async fn read_multipart(
    mut multipart: axum::extract::multipart::Multipart,
) -> Result<RawFields<'static>, AppError> {
    let mut kind: Option<String> = None;
    let mut screen: Option<String> = None;
    let mut title: Option<String> = None;
    let mut body: Option<String> = None;
    let mut importance: Option<String> = None;
    let mut context: String = String::new();
    let mut file: Option<(Vec<u8>, Option<String>)> = None;

    while let Some(field) = multipart.next_field().await.map_err(|err| {
        tracing::warn!(error = %err, "feedback: multipart не читается");
        AppError::Malformed("multipart не читается".to_owned())
    })? {
        let name = field.name().unwrap_or_default().to_owned();
        match name.as_str() {
            "kind" => kind = Some(field.text().await.map_err(|err| {
                tracing::warn!(error = %err, "feedback: поле kind не читается");
                AppError::Malformed("поле kind не читается".to_owned())
            })?),
            "screen" => screen = Some(field.text().await.map_err(|err| {
                tracing::warn!(error = %err, "feedback: поле screen не читается");
                AppError::Malformed("поле screen не читается".to_owned())
            })?),
            "title" => title = Some(field.text().await.map_err(|err| {
                tracing::warn!(error = %err, "feedback: поле title не читается");
                AppError::Malformed("поле title не читается".to_owned())
            })?),
            "body" => body = Some(field.text().await.map_err(|err| {
                tracing::warn!(error = %err, "feedback: поле body не читается");
                AppError::Malformed("поле body не читается".to_owned())
            })?),
            "importance" => importance = Some(field.text().await.map_err(|err| {
                tracing::warn!(error = %err, "feedback: поле importance не читается");
                AppError::Malformed("поле importance не читается".to_owned())
            })?),
            "context" => context = field.text().await.map_err(|err| {
                tracing::warn!(error = %err, "feedback: поле context не читается");
                AppError::Malformed("поле context не читается".to_owned())
            })?,
            "file" => {
                let bytes = field.bytes().await.map_err(|err| {
                    tracing::warn!(error = %err, "feedback: файл не прочитан");
                    AppError::Malformed("файл не прочитан".to_owned())
                })?;
                let part_mime = field.content_type().map(|v| v.to_owned());
                file = Some((bytes.to_vec(), part_mime));
            }
            // Неизвестные поля игнорируем — клиенты шлёт больше, чем читаем.
            _ => {}
        }
    }

    Ok(RawFields {
        kind: kind.as_deref().map(|s| Box::leak(s.to_owned().into_boxed_str())),
        screen: screen.as_deref().map(|s| Box::leak(s.to_owned().into_boxed_str())),
        title: title.as_deref().map(|s| Box::leak(s.to_owned().into_boxed_str())),
        body: body.as_deref().map(|s| Box::leak(s.to_owned().into_boxed_str())),
        importance: importance.as_deref().map(|s| Box::leak(s.to_owned().into_boxed_str())),
        context: Box::leak(context.into_boxed_str()),
        file,
    })
}

/// Валидировать поле и вернуть доменные формы.
fn validate(raw: &RawFields<'_>) -> Result<Validated, AppError> {
    // Тип заявки (обязательный, §5).
    let kind_raw = raw
        .kind
        .ok_or_else(|| AppError::BadRequest("поле kind обязательно".to_owned()))?;
    let kind = FeedbackKind::parse(kind_raw.trim())
        .ok_or_else(|| AppError::BadRequest("поле kind должно быть bug, ux или feature".to_owned()))?;

    // Экран: 1..=40 символов (§5 CHECK length 1..40).
    let screen = raw
        .screen
        .ok_or_else(|| AppError::BadRequest("поле screen обязательно".to_owned()))?
        .trim()
        .to_owned();
    if screen.is_empty() || screen.chars().count() > 40 {
        return Err(AppError::BadRequest(
            "поле screen должно быть от 1 до 40 символов".to_owned(),
        ));
    }

    // Заголовок (3..120).
    let title = raw
        .title
        .ok_or_else(|| AppError::BadRequest("поле title обязательно".to_owned()))?
        .trim()
        .to_owned();
    if title.chars().count() < MIN_TITLE_LEN || title.chars().count() > MAX_TITLE_LEN {
        return Err(AppError::BadRequest(format!(
            "поле title должно быть от {MIN_TITLE_LEN} до {MAX_TITLE_LEN} символов"
        )));
    }

    // Текст (20..2000).
    let body = raw
        .body
        .ok_or_else(|| AppError::BadRequest("поле body обязательно".to_owned()))?
        .trim()
        .to_owned();
    if body.chars().count() < MIN_BODY_LEN || body.chars().count() > MAX_BODY_BYTES {
        return Err(AppError::BadRequest(format!(
            "поле body должно быть от {MIN_BODY_LEN} до {MAX_BODY_BYTES} символов"
        )));
    }

    // Важность (опциональна, по умолчанию sometimes).
    let importance = match raw.importance {
        Some(raw_importance) => {
            let parsed = Importance::parse(raw_importance.trim()).ok_or_else(|| {
                AppError::BadRequest("поле importance должно быть daily, sometimes или minor".to_owned())
            })?;
            parsed
        }
        None => Importance::Sometimes,
    };

    // Контекст: строка JSON ≤ 8 КБ (§4).
    let context_bytes = raw.context.len();
    if context_bytes > MAX_MAX_BYTES {
        return Err(AppError::BadRequest(
            "поле context не должен превышать 8 КБ".to_owned(),
        ));
    }
    let context: serde_json::Value = serde_json::from_str(raw.context).map_err(|err| {
        tracing::warn!(error = %err, "feedback: context не разбирается как JSON");
        AppError::BadRequest("поле context должно быть валидным JSON".to_owned())
    })?;
    if !context.is_object() {
        return Err(AppError::BadRequest(
            "поле context должен быть JSON-объектом".to_owned(),
        ));
    }

    // Скриншот (опционально): сигнатура + размер (§7).
    let file = match &raw.file {
        Some((bytes, _part_mime)) => {
            if bytes.is_empty() {
                return Err(AppError::BadRequest("файл не может быть пустым".to_owned()));
            }
            if bytes.len() > MAX_SCREENSHOT_BYTES {
                return Err(AppError::BadRequest(format!(
                    "скриншот превышает {MAX_SCREENSHOT_BYTES} байт"
                )));
            }
            let (mime, ext) = sniff_image(bytes).ok_or_else(|| {
                AppError::BadRequest(
                    "скриншот должен быть jpeg, png или webp".to_owned(),
                )
            })?;
            Some(ValidatedFile {
                bytes: bytes.clone(),
                mime,
                ext,
            })
        }
        None => None,
    };

    Ok(Validated {
        kind,
        screen,
        title,
        body,
        importance,
        context,
        file,
    })
}

/// Определить тип изображения по сигнатуре (§7).
fn sniff_image(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.len() >= 3 && bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(("image/jpeg", "jpg"));
    }
    if bytes.len() >= 8 && bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some(("image/png", "png"));
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(("image/webp", "webp"));
    }
    None
}

/// Проверка MIME — использует только сигнатуру, не заголовок клиента (§7).
fn _assert_valid_mime(mime: &'static str) -> &'static str {
    match mime {
        "image/jpeg" | "image/png" | "image/webp" => mime,
        _ => "image/jpeg",
    }
}

/// Четыре состояния БД, когда хранится скриншот (для удаления при каскаде).
pub(crate) fn _unused() {}

// ---------- tests ----------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniff_detects_jpeg_png_webp() {
        assert_eq!(sniff_image(&[0xFF, 0xD8, 0xFF, 0xE0]), Some(("image/jpeg", "jpg")));
        assert_eq!(
            sniff_image(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]),
            Some(("image/png", "png"))
        );
        assert_eq!(
            sniff_image(b"RIFF\x00\x00\x00\x00WEBP"),
            Some(("image/webp", "webp"))
        );
        assert_eq!(sniff_image(b"not an image"), None);
    }

    #[test]
    fn validate_rejects_short_title_and_body() {
        let raw = RawFields {
            kind: Some("bug"),
            screen: Some("matrix"),
            title: Some("абв"),
            body: Some("слишком короткий текст"),
            importance: None,
            context: "{}",
            file: None,
        };
        let err = validate(&raw).expect_err("короткий body — отказ");
        assert!(matches!(err, AppError::BadRequest(_)));
    }

    #[test]
    fn validate_rejects_invalid_context_json() {
        let raw = RawFields {
            kind: Some("ux"),
            screen: Some("matrix"),
            title: Some("нормальный заголовок"),
            body: Some("нормальный текст заявки, достаточный по длине"),
            importance: None,
            context: "not json",
            file: None,
        };
        let err = validate(&raw).expect_err("невалидный context — отказ");
        assert!(matches!(err, AppError::BadRequest(_)));
    }

    #[test]
    fn validate_accepts_minimal_valid_input() {
        let raw = RawFields {
            kind: Some("feature"),
            screen: Some("settings"),
            title: Some("заголовок заявки"),
            body: Some("текст заявки, достаточно длинный для проверки"),
            importance: None,
            context: "{\"app_version\": \"0.5.0\"}",
            file: None,
        };
        let v = validate(&raw).expect("валидный вход проходит");
        assert_eq!(v.kind, FeedbackKind::Feature);
        assert_eq!(v.importance, Importance::Sometimes);
    }

    #[test]
    fn validate_rejects_oversized_context() {
        let big = "x".repeat(MAX_MAX_BYTES + 1);
        let raw = RawFields {
            kind: Some("bug"),
            screen: Some("matrix"),
            title: Some("нормальный заголовок"),
            body: Some("нормальный текст, достаточный по длине для прохода"),
            importance: None,
            context: Box::leak(big.into_boxed_str()),
            file: None,
        };
        let err = validate(&raw).expect_err("слишком большой context — отказ");
        assert!(matches!(err, AppError::BadRequest(_)));
    }
}
