//! Модуль обратной связи (0.5.0-1): заявки из Mini App.
//!
//! Контракт — `docs/ops/feedback-tz.md` §5–§7. Здесь — только доменные типы
//! и правила состояний (§1); хранение — в [`repo`], тела запросов/ответов —
//! в [`dto`], уведомление владельцу — в [`notify`] (хук, включит 0.5.0-4).
//!
//! Правила состояний: `new → triaged | rejected`, `triaged → planned | rejected`,
//! `planned → done | rejected`. Любой переход — только админ-эндпоинтом
//! (§1), у пользователя нет способа поменять статус.

pub mod dto;
pub mod notify;
pub mod repo;

use serde::{Deserialize, Serialize};

/// Максимальное число заявок в сутки на пользователя (§6.1).
pub const MAX_PER_DAY: i64 = 10;

/// Максимальный размер контекста `context` в байтах (§4/§6.1).
pub const MAX_CONTEXT_BYTES: usize = 8 * 1024;

/// Максимальный размер скриншота в байтах (§7: 5 МБ; лимит тела запроса — 6 МБ).
pub const MAX_SCREENSHOT_BYTES: usize = 5 * 1024 * 1024;

/// Максимальный размер тела multipart-запроса (§6.1).
pub const MAX_BODY_BYTES: usize = 6 * 1024 * 1024;

/// Длина заголовка заявки (§5).
pub const MAX_TITLE_LEN: usize = 120;
pub const MIN_TITLE_LEN: usize = 3;

/// Длина описания заявки (§5).
pub const MAX_BODY_LEN: usize = 2000;
pub const MIN_BODY_LEN: usize = 20;

/// Длина экрана (§5).
pub const MAX_SCREEN_LEN: usize = 40;

/// Длина admin-ноты (§6.4).
pub const MAX_NOTE_LEN: usize = 500;

/// Тип заявки (§2.2 / §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FeedbackKind {
    Bug,
    Ux,
    Feature,
}

impl FeedbackKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bug => "bug",
            Self::Ux => "ux",
            Self::Feature => "feature",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "bug" => Some(Self::Bug),
            "ux" => Some(Self::Ux),
            "feature" => Some(Self::Feature),
            _ => None,
        }
    }
}

/// Важность заявки (§5: daily|sometimes|minor).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Importance {
    Daily,
    Sometimes,
    Minor,
}

impl Default for Importance {
    fn default() -> Self {
        Self::Sometimes
    }
}

impl Importance {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Daily => "daily",
            Self::Sometimes => "sometimes",
            Self::Minor => "minor",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "daily" => Some(Self::Daily),
            "sometimes" => Some(Self::Sometimes),
            "minor" => Some(Self::Minor),
            _ => None,
        }
    }
}

/// Статус заявки (§1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackStatus {
    New,
    Triaged,
    Planned,
    Done,
    Rejected,
}

impl FeedbackStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Triaged => "triaged",
            Self::Planned => "planned",
            Self::Done => "done",
            Self::Rejected => "rejected",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "new" => Some(Self::New),
            "triaged" => Some(Self::Triaged),
            "planned" => Some(Self::Planned),
            "done" => Some(Self::Done),
            "rejected" => Some(Self::Rejected),
            _ => None,
        }
    }

    /// Допустимый переход по §1. Повтор same-status и любые обратные — нет.
    pub fn can_transition_to(self, next: Self) -> bool {
        use FeedbackStatus::*;
        matches!(
            (self, next),
            (New, Triaged | Rejected)
                | (Triaged, Planned | Rejected)
                | (Planned, Done | Rejected)
        )
    }
}

impl std::fmt::Display for FeedbackStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Строка заявки из БД (§5).
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct FeedbackRow {
    pub id: uuid::Uuid,
    pub user_id: uuid::Uuid,
    pub kind: String,
    pub screen: String,
    pub title: String,
    pub body: String,
    pub importance: String,
    pub context: serde_json::Value,
    pub screenshot_key: Option<String>,
    pub screenshot_mime: Option<String>,
    pub status: String,
    pub admin_note: Option<String>,
    pub voice_transcript: Option<String>,
    pub duplicate_of: Option<uuid::Uuid>,
    pub tg_message_id: Option<i64>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

impl FeedbackRow {
    /// Короткий идентификатор заявки (первые 8 hex-символов uuid, §6.1).
    pub fn short(&self) -> String {
        self.id.to_string().replace('-', "")[..8].to_owned()
    }

    /// Статус заявки в виде доменной формы (никогда не паникует: неизвестный
    /// статус — баг данных, но пусть он не роняет ответ).
    pub fn status_enum(&self) -> Option<FeedbackStatus> {
        FeedbackStatus::parse(&self.status)
    }

    pub fn kind_enum(&self) -> Option<FeedbackKind> {
        FeedbackKind::parse(&self.kind)
    }

    pub fn importance_enum(&self) -> Option<Importance> {
        Importance::parse(&self.importance)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_transitions_follow_section_one() {
        use FeedbackStatus::*;
        assert!(New.can_transition_to(Triaged));
        assert!(New.can_transition_to(Rejected));
        assert!(!New.can_transition_to(Planned));
        assert!(!New.can_transition_to(Done));
        assert!(!New.can_transition_to(New));
        assert!(Triaged.can_transition_to(Planned));
        assert!(Triaged.can_transition_to(Rejected));
        assert!(!Triaged.can_transition_to(Done));
        assert!(!Triaged.can_transition_to(New));
        assert!(Planned.can_transition_to(Done));
        assert!(Planned.can_transition_to(Rejected));
        assert!(!Planned.can_transition_to(Triaged));
        assert!(!Planned.can_transition_to(New));
        assert!(!Done.can_transition_to(Rejected));
        assert!(!Done.can_transition_to(Triaged));
        assert!(!Rejected.can_transition_to(New));
        assert!(!Rejected.can_transition_to(Triaged));
    }

    #[test]
    fn kind_and_importance_round_trip() {
        use FeedbackKind::*;
        use Importance::*;
        for kind in [Bug, Ux, Feature] {
            assert_eq!(FeedbackKind::parse(kind.as_str()), Some(kind));
        }
        for imp in [Daily, Sometimes, Minor] {
            assert_eq!(Importance::parse(imp.as_str()), Some(imp));
        }
        assert_eq!(FeedbackKind::parse("nope"), None);
        assert_eq!(Importance::parse("nope"), None);
    }

    #[test]
    fn short_id_is_eight_hex_chars() {
        let mut row = sample_row(uuid::Uuid::nil());
        row.id = uuid::Uuid::parse_str("a1b2c3d4-e5f6-7890-abcd-ef1234567890").unwrap();
        assert_eq!(row.short(), "a1b2c3d4");
    }

    fn sample_row(id: uuid::Uuid) -> FeedbackRow {
        FeedbackRow {
            id,
            user_id: uuid::Uuid::nil(),
            kind: "ux".into(),
            screen: "matrix".into(),
            title: "title".into(),
            body: "body".into(),
            importance: "sometimes".into(),
            context: serde_json::json!({}),
            screenshot_key: None,
            screenshot_mime: None,
            status: "new".into(),
            admin_note: None,
            voice_transcript: None,
            duplicate_of: None,
            tg_message_id: None,
            created_at: chrono::DateTime::<chrono::Utc>::from_timestamp(0, 0).unwrap(),
            updated_at: chrono::DateTime::<chrono::Utc>::from_timestamp(0, 0).unwrap(),
        }
    }
}
