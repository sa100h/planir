//! DTO календаря для Mini App (P5-T6).
//!
//! Здесь только контракт JSON: форма создания подключения, форма ответа
//! (без секретов) и ответ «задача поставлена». Разбор и проверки значений
//! начинаются здесь и заканчиваются в маршруте — домен подключений
//! (`calendar::store`) типов значений не проверяет.
//!
//! Решения, зафиксированные здесь:
//!
//! 1. **`secret` обязателен при создании**, а в ответе его нет никогда:
//!    подключение без секрета смысла не имеет (CalDAV без пароля приложения
//!    не авторизуется), но и вернуть его клиенту нечего — секрет живёт только
//!    в зашифрованном `config`.
//! 2. **`folder` по умолчанию `/tasks`** — календарь владельца, куда падают
//!    задачи; переданный путь должен начинаться с `/` (путь коллекции CalDAV).
//! 3. **`provider` — перечисление из одного значения** (`caldav`): `google`
//!    отвергается постоянным отказом (решение D7 — Google в v1.1), а не
//!    «попробуем и посмотрим».
//! 4. Ответы — camelCase (`lastSyncAt`, `jobId`), как у остальных маршрутов API.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::calendar::store::{Connection, DEFAULT_FOLDER};
use crate::error::AppError;

/// Максимальная длина базового адреса.
pub const MAX_BASE_URL_LEN: usize = 512;
/// Максимальная длина логина.
pub const MAX_USERNAME_LEN: usize = 320;
/// Максимальная длина пароля приложения (в ответ он не попадает).
pub const MAX_SECRET_LEN: usize = 512;
/// Максимальная длина пути коллекции.
pub const MAX_FOLDER_LEN: usize = 256;

/// Тело `POST /api/v1/calendars`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateCalendarRequest {
    /// Провайдер: в v1 только `caldav`.
    pub provider: String,
    /// Базовый адрес CalDAV (например `https://caldav.icloud.com`).
    pub base_url: String,
    /// Логин у провайдера (для iCloud — Apple ID).
    pub username: String,
    /// Пароль приложения или токен; сохраняется только конвертом.
    pub secret: String,
    /// Путь коллекции; пусто — [`DEFAULT_FOLDER`].
    #[serde(default)]
    pub folder: Option<String>,
    /// Режим доступа (v0.8.0-3): `read`, `write`, `read_write`. Пусто — `write`.
    #[serde(default)]
    pub access_mode: Option<String>,
    /// Отображаемое имя календаря (v0.8.0-3).
    #[serde(default)]
    pub display_name: Option<String>,
}

/// Проверенная форма создания: значения, готовые к шифрованию и записи.
#[derive(Debug, Clone)]
pub struct CalendarDraft {
    /// Провайдер (в v1 — `caldav`).
    pub provider: String,
    /// Путь коллекции.
    pub folder: String,
    /// Базовый адрес.
    pub base_url: String,
    /// Логин.
    pub username: String,
    /// Пароль приложения.
    pub secret: String,
    /// Режим доступа (v0.8.0-3): `read`, `write`, `read_write`.
    pub access_mode: String,
    /// Отображаемое имя календаря (v0.8.0-3).
    pub display_name: Option<String>,
}

impl CreateCalendarRequest {
    /// Проверить тело запроса и привести его к [`CalendarDraft`].
    ///
    /// # Ошибки
    /// [`AppError::Validation`] — поле не прошло проверку (422 «поле → причина»).
    pub fn into_draft(self) -> Result<CalendarDraft, AppError> {
        let mut fields = BTreeMap::new();

        let provider = self.provider.trim().to_ascii_lowercase();
        if provider != crate::calendar::store::PROVIDER_CALDAV {
            // Постоянный отказ: Google перенесён в v1.1 (решение D7), и
            // притворяться, что мы «попробуем», значит обещать то, чего нет.
            fields.insert(
                "provider".to_owned(),
                format!(
                    "провайдер {provider:?} в v1 не поддержан: доступен только \
                     \"caldav\"; подключение Google появится в v1.1 (решение D7)"
                ),
            );
        }

        let base_url = self.base_url.trim().to_owned();
        if base_url.is_empty() {
            fields.insert("baseUrl".to_owned(), "адрес обязателен".to_owned());
        } else if base_url.len() > MAX_BASE_URL_LEN {
            fields.insert(
                "baseUrl".to_owned(),
                format!("длина больше {MAX_BASE_URL_LEN} символов"),
            );
        } else if !(base_url.starts_with("https://") || base_url.starts_with("http://")) {
            fields.insert(
                "baseUrl".to_owned(),
                "адрес должен начинаться с https:// (или http:// для локального стенда)".to_owned(),
            );
        } else if base_url.ends_with('/') {
            fields.insert(
                "baseUrl".to_owned(),
                "без завершающего «/»: путь коллекции добавляется отдельно".to_owned(),
            );
        }

        let username = self.username.trim().to_owned();
        if username.is_empty() {
            fields.insert("username".to_owned(), "логин обязателен".to_owned());
        } else if username.len() > MAX_USERNAME_LEN {
            fields.insert(
                "username".to_owned(),
                format!("длина больше {MAX_USERNAME_LEN} символов"),
            );
        }

        let secret = self.secret.trim().to_owned();
        if secret.is_empty() {
            fields.insert(
                "secret".to_owned(),
                "пароль приложения обязателен: CalDAV без него не авторизуется".to_owned(),
            );
        } else if secret.len() > MAX_SECRET_LEN {
            fields.insert(
                "secret".to_owned(),
                format!("длина больше {MAX_SECRET_LEN} символов"),
            );
        }

        let folder = match self.folder {
            Some(raw) => {
                let folder = raw.trim().to_owned();
                if folder.is_empty() {
                    fields.insert("folder".to_owned(), "путь не может быть пустым".to_owned());
                } else if folder.len() > MAX_FOLDER_LEN {
                    fields.insert(
                        "folder".to_owned(),
                        format!("длина больше {MAX_FOLDER_LEN} символов"),
                    );
                } else if !folder.starts_with('/') {
                    fields.insert(
                        "folder".to_owned(),
                        "путь коллекции CalDAV начинается с «/» (например /tasks)".to_owned(),
                    );
                }
                folder
            }
            None => DEFAULT_FOLDER.to_owned(),
        };

        let access_mode = match self.access_mode {
            Some(raw) => {
                let mode = raw.trim().to_ascii_lowercase();
                if mode.is_empty() || !matches!(mode.as_str(), "read" | "write" | "read_write") {
                    fields.insert(
                        "accessMode".to_owned(),
                        "режим доступа: read, write или read_write".to_owned(),
                    );
                }
                mode
            }
            None => "write".to_owned(),
        };

        let display_name = self
            .display_name
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());

        if !fields.is_empty() {
            return Err(AppError::Validation { fields });
        }

        Ok(CalendarDraft {
            provider,
            folder,
            base_url,
            username,
            secret,
            access_mode,
            display_name,
        })
    }
}

/// Подключение календаря в ответе: секретов нет ни в одном поле.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarView {
    /// Первичный ключ подключения.
    pub id: Uuid,
    /// Провайдер (`caldav`).
    pub provider: String,
    /// Путь коллекции.
    pub folder: String,
    /// Режим доступа (v0.8.0-3): `read`, `write`, `read_write`.
    pub access_mode: String,
    /// Отображаемое имя календаря (v0.8.0-3).
    pub display_name: Option<String>,
    /// Активно ли подключение.
    pub active: bool,
    /// Время последней синхронизации.
    pub last_sync_at: Option<DateTime<Utc>>,
    /// Когда подключение создано.
    pub created_at: DateTime<Utc>,
}

impl From<Connection> for CalendarView {
    fn from(connection: Connection) -> Self {
        Self {
            id: connection.id,
            provider: connection.provider,
            folder: connection.folder,
            access_mode: connection.access_mode,
            display_name: connection.display_name,
            active: connection.active,
            last_sync_at: connection.last_sync_at,
            created_at: connection.created_at,
        }
    }
}

/// Ответ `GET /api/v1/calendars`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarListResponse {
    /// Подключения пользователя, свежие сверху.
    pub calendars: Vec<CalendarView>,
}

/// Ответ «задача поставлена»: `POST /calendars/{id}/sync` и `DELETE`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuedJobResponse {
    /// Ключ идемпотентности строки очереди (`job_id`).
    pub job_id: String,
    /// Строка создана этим запросом; `false` — такая строка уже стояла.
    pub queued: bool,
}

/// Тело `PATCH /api/v1/calendars/{id}` (v0.8.0-3).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCalendarRequest {
    /// Режим доступа: `read`, `write`, `read_write`.
    #[serde(default)]
    pub access_mode: Option<String>,
    /// Отображаемое имя календаря.
    #[serde(default)]
    pub display_name: Option<String>,
}

/// Слот занятости календаря (v0.8.0-3).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BusySlotView {
    /// Первичный ключ слота.
    pub id: Uuid,
    /// Подключение, откуда получен слот.
    pub connection_id: Uuid,
    /// Начало вхождения в UTC.
    pub starts_at: DateTime<Utc>,
    /// Окончание вхождения в UTC.
    pub ends_at: DateTime<Utc>,
    /// All-day событие.
    pub is_all_day: bool,
    /// `SUMMARY` события (обрезанный).
    pub summary: Option<String>,
}

/// Ответ `GET /api/v1/calendars/busy`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BusySlotsResponse {
    /// Слоты занятости, отсортированные по `startsAt`.
    pub slots: Vec<BusySlotView>,
}
