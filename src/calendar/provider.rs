//! Интерфейс календарного провайдера (P5-T2).
//!
//! Реализации: CalDAV — P5-T3 (`src/calendar/caldav.rs`), Google — P5-T4
//! (перенесён в v1.1, решение D7). Синхронизация поверх этого трейта — P5-T5.
//!
//! # Почему трейт без `async fn`
//!
//! Как и [`crate::bot::webhook::UpdateHandler`], методы возвращают завёрнутый
//! future: провайдер нужен динамическим (`Arc<dyn CalendarProvider>`) и
//! подменяемым в испытаниях, а трейт-объект с `async fn` требует бокса на каждый
//! вызов всё равно.
//!
//! # Секреты в логах
//!
//! [`ConnectionParams`] реализует `Debug` вручную: `username` — это e-mail, а
//! `secret` — пароль приложения. ТЗ (§8) прямо запрещает и то, и другое в логах.

use std::fmt;
use std::future::Future;
use std::pin::Pin;

use chrono::{DateTime, Utc};

/// Событие на стороне провайдера.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteEvent {
    /// `UID` события (у наших событий — детерминированный от задачи,
    /// см. [`crate::calendar::ics::uid_for_task`]).
    pub uid: String,
    /// `ETag` версии события: нужен для `If-Match` при обновлении.
    pub etag: Option<String>,
    /// Сам iCalendar-текст.
    pub ics: String,
}

/// Параметры подключения к календарю. Приходящее из БД — уже расшифрованное.
#[derive(Clone, PartialEq, Eq)]
pub struct ConnectionParams {
    /// Базовый адрес (для CalDAV — обычно `https://caldav.icloud.com`).
    pub base_url: String,
    /// Путь/имя календаря у провайдера.
    pub folder: String,
    /// Логин (для CalDAV — e-mail Apple ID).
    pub username: Option<String>,
    /// Пароль приложения или токен.
    pub secret: Option<String>,
}

impl ConnectionParams {
    /// Подключение без учётных данных (публичный календарь, тесты).
    pub fn new(base_url: impl Into<String>, folder: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            folder: folder.into(),
            username: None,
            secret: None,
        }
    }

    /// Подключение с логином и секретом.
    pub fn with_credentials(
        base_url: impl Into<String>,
        folder: impl Into<String>,
        username: impl Into<String>,
        secret: impl Into<String>,
    ) -> Self {
        Self {
            base_url: base_url.into(),
            folder: folder.into(),
            username: Some(username.into()),
            secret: Some(secret.into()),
        }
    }
}

impl fmt::Debug for ConnectionParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectionParams")
            .field("base_url", &self.base_url)
            .field("folder", &self.folder)
            .field("username", &self.username.as_ref().map(|_| "<скрыт>"))
            .field("secret", &self.secret.as_ref().map(|_| "<скрыт>"))
            .finish()
    }
}

/// Ошибка провайдера. Текст не содержит учётных данных и текста запросов.
#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    /// Сеть, DNS, таймаут.
    #[error("транспорт: {0}")]
    Transport(String),
    /// Конфликт версий (`412 Precondition Failed`) — событие изменилось у
    /// провайдера; синхронизация решает, что делать (правило task-wins, P5-T5).
    #[error("конфликт версий: событие изменено на стороне провайдера")]
    Conflict {
        /// `ETag`, который вернул провайдер, если он его назвал.
        etag: Option<String>,
    },
    /// Событие/календарь не найдены.
    #[error("не найдено")]
    NotFound,
    /// Провайдер отверг учётные данные.
    #[error("провайдер отверг учётные данные")]
    Auth,
    /// Ответ не разобран или противоречит протоколу.
    #[error("провайдер ответил неожиданно: {0}")]
    Protocol(String),
}

/// Будущий результат операции провайдера.
pub type ProviderFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, ProviderError>> + Send + 'a>>;

/// Календарный провайдер.
///
/// Порядок вызовов при синхронизации (P5-T5): [`connect`](CalendarProvider::connect)
/// → [`list`](CalendarProvider::list)/[`pull`](CalendarProvider::pull) →
/// [`put`](CalendarProvider::put) → [`delete`](CalendarProvider::delete).
pub trait CalendarProvider: Send + Sync + 'static {
    /// Проверить подключение (discovery, авторизация) и, если нужно, создать
    /// календарь.
    fn connect<'a>(&'a self, params: &'a ConnectionParams) -> ProviderFuture<'a, ()>;

    /// Список событий календаря (или изменившихся с `since`, если провайдер
    /// умеет дельту).
    fn list<'a>(
        &'a self,
        params: &'a ConnectionParams,
        since: Option<DateTime<Utc>>,
    ) -> ProviderFuture<'a, Vec<RemoteEvent>>;

    /// Создать или обновить событие. Возвращает `ETag` новой версии.
    ///
    /// `etag = None` — создание; `etag = Some(_)` — обновление с `If-Match`,
    /// и тогда чужое изменение даёт [`ProviderError::Conflict`].
    fn put<'a>(
        &'a self,
        params: &'a ConnectionParams,
        event: &'a RemoteEvent,
    ) -> ProviderFuture<'a, String>;

    /// Удалить событие. `etag` — для `If-Match`, если провайдер его требует.
    fn delete<'a>(
        &'a self,
        params: &'a ConnectionParams,
        uid: &'a str,
        etag: Option<&'a str>,
    ) -> ProviderFuture<'a, ()>;

    /// Прочитать одно событие по `UID` (или `None`, если его нет).
    fn pull<'a>(
        &'a self,
        params: &'a ConnectionParams,
        uid: &'a str,
    ) -> ProviderFuture<'a, Option<RemoteEvent>>;

    /// Список занятости в окне `[start, end]` через `expand-report`
    /// (v0.8.0-3). Окно ≤ 90 дней; слоты ≤ 2000 (t_45356f10 · блокер 4).
    ///
    /// По умолчанию — `Protocol`: провайдеры без expand (будущие реализации)
    /// возвращают ошибку, а синхронизация по режиму `read`/`read_write`
    /// трактует её как «занятости нет» (см. `sync_read_only`).
    fn list_busy<'a>(
        &'a self,
        _params: &'a ConnectionParams,
        _start: DateTime<Utc>,
        _end: DateTime<Utc>,
    ) -> ProviderFuture<'a, Vec<crate::calendar::caldav::BusySlot>> {
        Box::pin(async {
            Err(ProviderError::Protocol(
                "expand-report не поддерживается этим провайдером".to_string(),
            ))
        })
    }
}
