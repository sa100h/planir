//! P8-T1 · приватность в HTTP-слое: удаление данных и страница политики.
//!
//! * `DELETE /api/v1/me` — требование субъекта удалить свои данные (152-ФЗ).
//!   Запрос ничего не удаляет сам: он ставит задачу вида
//!   [`privacy::DELETION_JOB_KIND`] и отвечает `202 Accepted` с
//!   `deletionId`. Удаление делает воркер очереди — там же, где живёт
//!   повтор и аренда, поэтому долгая операция (объекты S3 + строки в десятке
//!   таблиц) не держит HTTP-соединение.
//! * `GET /privacy-policy` — публичная страница политики обработки ПДн на
//!   русском языке. Тот же путь отдаёт поле `consentUrl` в ответе 403
//!   (`src/error.rs`), поэтому страница обязана открываться **без**
//!   аутентификации: пользователь читает её до того, как дал согласие.
//!
//! Согласие на удаление не проверяется: субъект вправе отозвать согласие и
//! потребовать удаления — отказ «сначала дайте согласие» противоречил бы закону.
//! Запись пользователя при этом не создаётся: `DELETE` не превращается в
//! создание профиля (при отсутствии записи отвечаем `nothing_to_delete`).

use axum::extract::State;
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get};
use axum::{Json, Router};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::auth::AuthUser;
use crate::error::AppError;
use crate::privacy;
use crate::state::AppState;
use crate::users::repo;

/// Публичный путь страницы политики обработки ПДн.
///
/// Совпадает со значением `consentUrl` в ответах 403 (см. `AppError::consent_url`)
/// и с путём, который бот подставляет в текст запроса согласия.
pub const POLICY_PATH: &str = "/privacy-policy";

/// Текст политики. Единственный источник — `web/privacy.html`: тот же файл
/// копируется в образ сборки (`Dockerfile`), поэтому страница в проде — это
/// ровно то, что лежит в репозитории.
const POLICY_HTML: &str = include_str!("../../../web/privacy.html");

/// CSP страницы: политика — статический текст, внешние ресурсы ей не нужны,
/// а встроенный `<style>` разрешён явно (файл в репозитории, не пользовательский
/// ввод).
const POLICY_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// Группа маршрутов приватности.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/v1/me", delete(delete_me))
        .route(POLICY_PATH, get(policy_page))
}

/// `DELETE /api/v1/me` — поставить задачу удаления данных пользователя.
///
/// # Ошибки
/// [`AppError::Unauthorized`] — нет валидного `initData` (401, отказ даёт
/// extractor [`AuthUser`]); [`AppError::Database`] — сбой постановки задачи.
async fn delete_me(State(state): State<AppState>, user: AuthUser) -> Result<Response, AppError> {
    if repo::get_user(state.pool(), user.id).await?.is_none() {
        // Записи нет — удалять нечего. Создавать её здесь нельзя: `DELETE`
        // обязан остаться идемпотентным и не заводить профиль «на будущее».
        return Ok((
            StatusCode::OK,
            Json(json!({ "status": "nothing_to_delete" })),
        )
            .into_response());
    }

    let deletion_id = Uuid::new_v4().to_string();
    privacy::enqueue_deletion(state.pool(), user.id, &deletion_id).await?;

    Ok((
        StatusCode::ACCEPTED,
        Json(json!({ "status": "scheduled", "deletionId": deletion_id })),
    )
        .into_response())
}

/// `GET /privacy-policy` — публичная страница политики (RU).
async fn policy_page() -> Response {
    let mut response = Response::new(POLICY_HTML.into());
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(
        HeaderName::from_static("content-security-policy"),
        HeaderValue::from_static(POLICY_CSP),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=3600"),
    );
    response
}

/// Ответ `DELETE /api/v1/me` при постановке задачи — для испытаний и клиента.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletionAccepted {
    /// Всегда `scheduled`.
    pub status: &'static str,
    /// Идентификатор поставленной задачи удаления.
    pub deletion_id: String,
}

impl DeletionAccepted {
    /// Тело ответа в JSON.
    pub fn body(&self) -> Value {
        json!({ "status": self.status, "deletionId": self.deletion_id })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_path_matches_consent_url_of_forbidden() {
        let err = AppError::Forbidden("согласие не дано".to_owned());
        assert_eq!(
            err.consent_url(),
            Some(POLICY_PATH),
            "ссылка из ответа 403 обязана открываться тем же путём"
        );
    }

    #[test]
    fn policy_is_russian_html_without_scripts() {
        assert!(
            POLICY_HTML.contains("Политика обработки персональных данных"),
            "страница политики — на русском языке"
        );
        assert!(
            POLICY_HTML.contains("<html lang=\"ru\">"),
            "язык документа объявлен"
        );
        assert!(
            !POLICY_HTML.contains("<script"),
            "политике не нужны скрипты: CSP запрещает их"
        );
        assert!(
            !POLICY_HTML.contains("http://") && !POLICY_HTML.contains("https://"),
            "внешние ресурсы на странице политики недопустимы (CSP default-src 'none')"
        );
        for period in ["7 суток", "90 суток"] {
            assert!(
                POLICY_HTML.contains(period),
                "в политике не назван срок хранения: {period}"
            );
        }
    }

    #[test]
    fn deletion_accepted_body_carries_the_job_id() {
        let accepted = DeletionAccepted {
            status: "scheduled",
            deletion_id: "0b6d0a2e-0000-4000-8000-000000000000".to_owned(),
        };
        let body = accepted.body();
        assert_eq!(body["status"], "scheduled");
        assert_eq!(body["deletionId"], accepted.deletion_id);
    }
}
