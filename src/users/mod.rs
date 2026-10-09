//! Модуль `users` (P1-T2 · users-me-api): профиль и настройки Mini App.
//!
//! Публичный фасад: снаружи модуль представлен типом [`UserProfile`] и функциями
//! доступа к данным [`ensure_user`], [`get_user`], [`update_settings`].
//! HTTP-слой (`src/http/routes/me.rs`) их только вызывает — второго слоя
//! (service/dto) здесь нет, как и решено в комментарии координатора к карте.
//!
//! Семантика согласия (зафиксирована в отчёте `docs/tasks/P1-T2.md`):
//! согласие на обработку ПДн **не** считается выданным при первом входе.
//! Bootstrap создаёт запись с `consent_at IS NULL` и PII не собирает
//! (`first_name` остаётся пустым); пока согласия нет, `GET/PUT /api/v1/me`
//! отвечают 403 со ссылкой на политику, а `POST /api/v1/auth/whoami` — 200
//! (идентификация доступна всегда).

pub mod repo;

pub use repo::{
    DEFAULT_REMINDER_OFFSET_MIN, MAX_REMINDER_OFFSET_MIN, MIN_REMINDER_OFFSET_MIN, UserProfile,
    ensure_user, get_user, grant_consent, update_settings,
};
