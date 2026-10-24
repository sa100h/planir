//! Приём апдейтов Telegram (P3-T1): `POST /webhook/<hex12>`.
//!
//! Порядок проверок закреплён испытаниями (`tests/webhook_security.rs`),
//! потому что от него зависит и безопасность, и поведение при остановке:
//!
//! 1. заголовок `X-Telegram-Bot-Api-Secret-Token` (`subtle`, константное время)
//!    — **до** чтения тела: поддельный запрос не заставляет читать 128 КБ и
//!    разбирать JSON;
//! 2. остановка сервиса — новые апдейты не берём (503, Telegram повторит);
//! 3. тело ≤ 128 КБ (ТЗ §7) и разбор `Update`; не разбирается — 400;
//! 4. дедуп `update_id` в Redis: повтор → 200 и без обработки (ТЗ §7);
//! 5. обработка — отдельной задачей; счётчик дренажа (`Guard`, см.
//!    `src/shutdown.rs`) держит её до конца, пока `axum` доводит запросы.

use axum::Router;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::routing::post;
use teloxide::types::Update;

use crate::bot::webhook::{SECRET_HEADER, WebhookSettings, claim_update};
use crate::error::AppError;
use crate::http::BODY_LIMIT_BYTES;
use crate::state::AppState;

/// Маршрут приёма апдейтов: скрытый путь из настроек webhook-а.
///
/// Сегмент пути — `hex12`, проверенный в [`WebhookSettings::from_config`],
/// поэтому в строку маршрута не может попасть синтаксис axum (`{}`, `*`).
pub fn router(settings: &WebhookSettings) -> Router<AppState> {
    Router::new()
        .route(&settings.path(), post(receive))
        // P9-T2: счётчик запросов по коду ответа (`Webhook401Spike`). Считаем по
        // фактическому коду ответа, поэтому middleware, а не тело хендлера —
        // иначе коды ошибок (`AppError` → 4xx/5xx) не попали бы в метрику.
        .layer(axum::middleware::from_fn(record_webhook_response))
}

/// Записать код ответа webhook-маршрута в `planner_webhook_requests_total{code}`.
async fn record_webhook_response(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let response = next.run(req).await;
    crate::metrics::record_webhook(response.status());
    response
}

/// Принять апдейт и ответить 200 быстро (ТЗ §7: < 100 мс).
async fn receive(State(state): State<AppState>, request: Request) -> Result<StatusCode, AppError> {
    let settings = match WebhookSettings::from_config(state.config()) {
        Ok(Some(settings)) => settings,
        // Маршрут монтируется только при настроенном webhook-е: сюда попасть
        // нельзя, поэтому 404 — честный ответ, а не «внутренняя ошибка».
        Ok(None) => return Err(AppError::NotFound),
        Err(err) => {
            tracing::error!(error = %err, "webhook: конфигурация неверна");
            return Err(AppError::Internal);
        }
    };

    // 1) Секрет: заголовок обязан совпасть с настроенным значением.
    if !settings.accepts(request.headers().get(SECRET_HEADER)) {
        tracing::warn!("webhook: запрос отклонён — заголовок с секретом отсутствует или не совпал");
        return Err(AppError::Rejected(
            "неверный secret_token webhook".to_owned(),
        ));
    }

    // 2) Остановка: новую работу не начинаем (ТЗ §7). Ответ не 200, поэтому
    //    Telegram повторит доставку позже — апдейт не теряется.
    let Some(guard) = state.shutdown().begin() else {
        tracing::warn!("webhook: сервис останавливается — апдейт отклонён");
        return Err(AppError::NotReady("сервис останавливается"));
    };

    // 3) Тело: лимит и разбор апдейта.
    let body = axum::body::to_bytes(request.into_body(), BODY_LIMIT_BYTES)
        .await
        .map_err(|_| {
            AppError::Malformed(format!(
                "тело апдейта больше {BODY_LIMIT_BYTES} байт или не прочитано"
            ))
        })?;
    let update: Update = serde_json::from_slice(&body).map_err(|err| {
        tracing::warn!(error = %err, "webhook: тело не разбирается как апдейт Telegram");
        AppError::Malformed("тело апдейта не разбирается".to_owned())
    })?;
    let update_id = update.id.0;

    // 4) Дедуп: повторный update_id не обрабатываем, но отвечаем 200 — иначе
    //    Telegram будет повторять доставку уже обработанного апдейта.
    let mut conn = state.redis_connection().await?;
    if !claim_update(&mut conn, update_id).await? {
        tracing::info!(update_id, "webhook: повторный апдейт проигнорирован");
        return Ok(StatusCode::OK);
    }

    // 5) Ответ уходит сразу: тяжёлая работа (команды, голос) — отдельной
    //    задачей, её держит счётчик дренажа.
    let handler = state.updates().clone();
    tokio::spawn(async move {
        let _guard = guard;
        handler.handle(update).await;
    });

    Ok(StatusCode::OK)
}
