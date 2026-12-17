//! 0.5.0-1 · Маршруты заявок обратной связи (ТЗ §6.1–§6.3).
//!
//! - `POST /api/v1/feedback` — заявка из Mini App (multipart, ≤ 6 МБ, 10/сутки);
//! - `GET /api/v1/me/feedback` — мои заявки (новые сверху, пагинация);
//! - `GET /api/v1/me/feedback/{id}/screenshot` — файл заявки (только свой, иначе 404).
//!
//! Контракт:
//! - поле `file` — скриншот (опционально, `image/jpeg|png|webp` по сигнатуре, ≤ 5 МБ);
//! - метаданные: `kind`, `screen`, `title`, `body`, `importance` (опционально), `context` (JSON);
//! - лимит тела 6 МБ — свой `DefaultBodyLimit` на группе (как у voice);
//! - rate-limit: 10 заявок/сутки на пользователя (Redis; fail-open);
//! - согласие на ПДн — `consented_profile` (403 без согласия);
//! - MIME — по сигнатуре файла, не по заголовку клиента (§7).
//!
//! Порядок: авторизация → rate-limit → согласие → парсинг → валидация →
//! S3 → вставка строки → хук уведомления → ответ `201`. Заявка без файла
//! работает без S3; с файлом — `503`, если хранилище не настроено.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::AppError;
use crate::feedback::repo::{self, NewFeedback};
use crate::feedback::{
    FeedbackKind, Importance, MAX_BODY_LEN, MAX_CONTEXT_BYTES, MAX_SCREENSHOT_BYTES, MAX_TITLE_LEN,
    MIN_BODY_LEN, MIN_TITLE_LEN,
};
use crate::http::reject::MultipartBody;
use crate::http::routes::consented_profile;
use crate::ratelimit::{self, Decision, Scope};
use crate::state::AppState;

/// Группа маршрутов обратной связи.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/feedback", post(create))
        .route("/api/v1/me/feedback", get(list))
        .route("/api/v1/me/feedback/{id}/screenshot", get(screenshot))
}

/// Запрос списка (§6.2). `limit` — 1..=100 (по умолчанию 50), `offset` ≥ 0.
#[derive(Debug, serde::Deserialize)]
struct ListQuery {
    limit: Option<i64>,
    offset: Option<i64>,
}

/// `POST /api/v1/feedback` — принять заявку (201) или отказ.
async fn create(
    State(state): State<AppState>,
    user: AuthUser,
    MultipartBody(multipart): MultipartBody,
) -> Result<(StatusCode, Json<serde_json::Value>), AppError> {
    // Rate-limit 10/сутки на пользователя (ТЗ §6.1; fail-open при Redis).
    let subject = crate::http::middleware::ratelimit::user_subject(user.id);
    if let Decision::Limited { retry_after } =
        ratelimit::check(&state, Scope::Feedback, &subject).await
    {
        return Err(AppError::TooManyRequests { retry_after });
    }

    let profile = consented_profile(&state, &user).await?;

    let raw = read_multipart(multipart).await?;
    let validated = validate(&raw)?;

    // Идентификатор нужен до S3 (`feedback/<id>/<uuid>.<ext>`).
    let id = Uuid::new_v4();

    // Скриншот: с файлом — хранилище обязано быть настроено (§7).
    let mut screenshot_key: Option<String> = None;
    let mut screenshot_mime: Option<String> = None;
    if let Some(file) = &validated.file {
        let Some(storage) = state.storage().cloned() else {
            tracing::warn!("feedback: S3 не сконфигурирован, но файл прислан");
            return Err(AppError::NotReady("хранилище не настроено"));
        };
        let key = format!("feedback/{}/{}.{}", id, Uuid::new_v4(), file.ext);
        storage
            .put(key.clone(), file.bytes.clone(), file.mime.to_owned())
            .await
            .map_err(|err| {
                tracing::warn!(error = %err, "feedback: загрузка скриншота в S3");
                AppError::Internal
            })?;
        screenshot_key = Some(key);
        screenshot_mime = Some(file.mime.to_owned());
    }

    let row = repo::create(
        state.pool(),
        NewFeedback {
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
        },
    )
    .await?;

    // Хук уведомления владельцу (§8): только лог; ошибку Telegram — не валит заявку.
    // `tg_message_id` сохраняется — по нему бот будет править уведомление.
    if let Some(chat_id) = state.config().feedback_notify_chat_id() {
        if let Some(bot_api) = state.bot_api() {
            let notification = crate::feedback::dto::OwnerNotification::from_row(chat_id, &row);
            match crate::feedback::notify::send_owner_notification(bot_api, &notification).await {
                Ok(message_id) => {
                    if let Err(err) =
                        crate::feedback::repo::set_tg_message_id(state.pool(), row.id, message_id)
                            .await
                    {
                        tracing::warn!(
                            error = %err,
                            "feedback: не удалось сохранить tg_message_id (заявка уже создана)"
                        );
                    }
                }
                Err(err) => {
                    tracing::warn!(
                        error = %err,
                        "feedback: хук уведомления не сработал (не валит заявку)"
                    );
                }
            }
        } else {
            tracing::info!(
                "feedback: уведомление владельцу пропущено — BotApi не настроен (TELEGRAM_BOT_TOKEN)"
            );
        }
    }

    let response = crate::feedback::dto::CreateFeedbackResponse::from_row(&row);
    Ok((
        StatusCode::CREATED,
        Json(serde_json::json!({ "data": serde_json::to_value(&response).unwrap() })),
    ))
}

/// `GET /api/v1/me/feedback?limit=&offset=` — мои заявки, новые сверху (§6.2).
async fn list(
    State(state): State<AppState>,
    user: AuthUser,
    Query(query): Query<ListQuery>,
) -> Result<Json<serde_json::Value>, AppError> {
    let profile = consented_profile(&state, &user).await?;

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

    let (rows, total) = repo::list_for_user(state.pool(), profile.id, limit, offset).await?;
    let items = rows
        .iter()
        .map(crate::feedback::dto::FeedbackItem::from_row)
        .collect::<Vec<_>>();
    let response = crate::feedback::dto::FeedbackListResponse { items, total };
    Ok(Json(
        serde_json::json!({ "data": serde_json::to_value(&response).unwrap() }),
    ))
}

/// `GET /api/v1/me/feedback/{id}/screenshot` — файл заявки (§6.3).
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
        .ok_or(AppError::NotFound)?;

    let Some(key) = row.screenshot_key else {
        return Err(AppError::NotFound);
    };

    let Some(storage) = state.storage().cloned() else {
        tracing::warn!("feedback: S3 не сконфигурирован, скриншот недоступен");
        return Err(AppError::NotReady("хранилище не настроено"));
    };

    let body = storage.get(key).await.map_err(|err| {
        tracing::warn!(error = %err, "feedback: чтение скриншота из S3");
        AppError::NotFound
    })?;

    let mime = row.screenshot_mime.as_deref().unwrap_or("image/jpeg");
    let mime_value = axum::http::HeaderValue::from_str(mime)
        .unwrap_or(axum::http::HeaderValue::from_static("image/jpeg"));
    let mut response = Response::new(axum::body::Body::from(body));
    let headers = response.headers_mut();
    headers.insert(axum::http::header::CONTENT_TYPE, mime_value);
    headers.insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("private, max-age=300"),
    );
    Ok(response)
}

// ---------- внутренние хелперы ----------

/// Окончательно разобранные поля заявки (после всех проверок).
#[derive(Debug)]
struct Validated {
    kind: FeedbackKind,
    screen: String,
    title: String,
    body: String,
    importance: Importance,
    context: serde_json::Value,
    file: Option<ValidatedFile>,
}

#[derive(Debug)]
struct ValidatedFile {
    bytes: Vec<u8>,
    mime: &'static str,
    ext: &'static str,
}

/// Сырые поля из multipart (до валидации).
struct RawFields {
    kind: Option<String>,
    screen: Option<String>,
    title: Option<String>,
    body: Option<String>,
    importance: Option<String>,
    context: String,
    file: Option<(Vec<u8>, Option<String>)>,
}

/// Разобрать multipart. Неизвестные поля игнорируются (клиенты шлёт больше,
/// чем читаем).
async fn read_multipart(
    mut multipart: axum::extract::multipart::Multipart,
) -> Result<RawFields, AppError> {
    let mut raw = RawFields {
        kind: None,
        screen: None,
        title: None,
        body: None,
        importance: None,
        context: String::new(),
        file: None,
    };

    while let Some(field) = multipart.next_field().await.map_err(|err| {
        tracing::warn!(error = %err, "feedback: multipart не читается");
        AppError::Malformed("multipart не читается".to_owned())
    })? {
        let name = field.name().unwrap_or_default().to_owned();
        match name.as_str() {
            "kind" => raw.kind = Some(text_field(field).await?),
            "screen" => raw.screen = Some(text_field(field).await?),
            "title" => raw.title = Some(text_field(field).await?),
            "body" => raw.body = Some(text_field(field).await?),
            "importance" => raw.importance = Some(text_field(field).await?),
            "context" => raw.context = text_field(field).await?,
            "file" => {
                let part_mime = field.content_type().map(str::to_owned);
                let bytes = field.bytes().await.map_err(|err| {
                    tracing::warn!(error = %err, "feedback: файл не прочитан из multipart");
                    AppError::Malformed("файл не прочитан".to_owned())
                })?;
                raw.file = Some((bytes.to_vec(), part_mime));
            }
            _ => {}
        }
    }
    Ok(raw)
}

/// Прочитать текстовое поле multipart.
async fn text_field(field: axum::extract::multipart::Field<'_>) -> Result<String, AppError> {
    field.text().await.map_err(|err| {
        tracing::warn!(error = %err, "feedback: текстовое поле не читается");
        AppError::Malformed("текстовое поле не читается".to_owned())
    })
}

/// Валидировать поле и вернуть доменные формы.
fn validate(raw: &RawFields) -> Result<Validated, AppError> {
    let kind_raw = raw
        .kind
        .as_deref()
        .ok_or_else(|| AppError::BadRequest("поле kind обязательно".to_owned()))?;
    let kind = FeedbackKind::parse(kind_raw.trim()).ok_or_else(|| {
        AppError::BadRequest("поле kind должно быть bug, ux или feature".to_owned())
    })?;

    let screen = raw
        .screen
        .as_deref()
        .ok_or_else(|| AppError::BadRequest("поле screen обязательно".to_owned()))?
        .trim()
        .to_owned();
    if screen.is_empty() || screen.chars().count() > 40 {
        return Err(AppError::BadRequest(
            "поле screen должно быть от 1 до 40 символов".to_owned(),
        ));
    }

    let title = raw
        .title
        .as_deref()
        .ok_or_else(|| AppError::BadRequest("поле title обязательно".to_owned()))?
        .trim()
        .to_owned();
    if title.chars().count() < MIN_TITLE_LEN || title.chars().count() > MAX_TITLE_LEN {
        return Err(AppError::BadRequest(format!(
            "поле title должно быть от {MIN_TITLE_LEN} до {MAX_TITLE_LEN} символов"
        )));
    }

    let body = raw
        .body
        .as_deref()
        .ok_or_else(|| AppError::BadRequest("поле body обязательно".to_owned()))?
        .trim()
        .to_owned();
    if body.chars().count() < MIN_BODY_LEN || body.chars().count() > MAX_BODY_LEN {
        return Err(AppError::BadRequest(format!(
            "поле body должно быть от {MIN_BODY_LEN} до {MAX_BODY_LEN} символов"
        )));
    }

    let importance = match raw.importance.as_deref() {
        Some(raw_importance) => Importance::parse(raw_importance.trim()).ok_or_else(|| {
            AppError::BadRequest(
                "поле importance должно быть daily, sometimes или minor".to_owned(),
            )
        })?,
        None => Importance::Sometimes,
    };

    // Контекст: JSON-объект ≤ 8 КБ (§4: ключ «context», до 8 КБ). Пустое поле
    // означает {} (файлы/тела без context не должны падать).
    if raw.context.len() > MAX_CONTEXT_BYTES {
        return Err(AppError::BadRequest(
            "поле context не должен превышать 8 КБ".to_owned(),
        ));
    }
    let context: serde_json::Value = if raw.context.trim().is_empty() {
        serde_json::Value::Object(serde_json::Map::new())
    } else {
        serde_json::from_str(&raw.context).map_err(|err| {
            tracing::warn!(error = %err, "feedback: context не разбирается как JSON");
            AppError::BadRequest("поле context должно быть валидным JSON".to_owned())
        })?
    };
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
                AppError::BadRequest("скриншот должен быть jpeg, png или webp".to_owned())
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

// ---------- tests ----------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniff_detects_jpeg_png_webp() {
        assert_eq!(
            sniff_image(&[0xFF, 0xD8, 0xFF, 0xE0]),
            Some(("image/jpeg", "jpg"))
        );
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
    fn validate_rejects_short_body() {
        let raw = RawFields {
            kind: Some("bug".to_owned()),
            screen: Some("matrix".to_owned()),
            title: Some("нормальный заголовок".to_owned()),
            body: Some("короткий".to_owned()),
            importance: None,
            context: "{}".to_owned(),
            file: None,
        };
        let err = validate(&raw).expect_err("короткий body — отказ");
        assert!(matches!(err, AppError::BadRequest(_)));
    }

    #[test]
    fn validate_rejects_invalid_context_json() {
        let raw = RawFields {
            kind: Some("ux".to_owned()),
            screen: Some("matrix".to_owned()),
            title: Some("нормальный заголовок".to_owned()),
            body: Some("нормальный текст заявки, достаточный по длине".to_owned()),
            importance: None,
            context: "not json".to_owned(),
            file: None,
        };
        let err = validate(&raw).expect_err("невалидный context — отказ");
        assert!(matches!(err, AppError::BadRequest(_)));
    }

    #[test]
    fn validate_accepts_minimal_valid_input() {
        let raw = RawFields {
            kind: Some("feature".to_owned()),
            screen: Some("settings".to_owned()),
            title: Some("заголовок заявки".to_owned()),
            body: Some("текст заявки, достаточно длинный для проверки".to_owned()),
            importance: None,
            context: "{\"app_version\": \"0.5.0\"}".to_owned(),
            file: None,
        };
        let v = validate(&raw).expect("валидный вход проходит");
        assert_eq!(v.kind, FeedbackKind::Feature);
        assert_eq!(v.importance, Importance::Sometimes);
    }

    #[test]
    fn validate_rejects_oversized_context() {
        let big = "x".repeat(MAX_CONTEXT_BYTES + 1);
        let raw = RawFields {
            kind: Some("bug".to_owned()),
            screen: Some("matrix".to_owned()),
            title: Some("нормальный заголовок".to_owned()),
            body: Some("нормальный текст, достаточный по длине для прохода".to_owned()),
            importance: None,
            context: big,
            file: None,
        };
        let err = validate(&raw).expect_err("слишком большой context — отказ");
        assert!(matches!(err, AppError::BadRequest(_)));
    }
}
