# t_9d8d2b1b — фикс по ре-ревью t_a22e4f07 (4 блокера)

Ветка: `planner/t_ef3e4aee-0.8.0-2-backend` (tip до фикса `ae12b62`).

## Что сделано
1. `update_with_clear` (`src/tasks/repo.rs`): возвращаемая задача теперь переносит `recurrence_spawned_id` из транзакции; `notify_enabled` для порождённой задачи берётся из профиля (`users::repo::get_notify_enabled`, fallback `true`).
2. `tests/recurrence.rs`: `setup_pool` паникует при ошибке миграций на живом стенде (пропуск только при отсутствии `DATABASE_URL`); фиктивный тест со спецсимволами заменён на реальные входные данные.
3. HTTP-тесты 422: невалидный `recurrenceMode` (create и PUT), `startHasTime` без `startAt` (`tests/tasks_api.rs`).
4. `cargo fmt` исправлен.

## Проверки (по отчёту ревью t_6c33b4ec)
- `cargo fmt --check` OK, `cargo clippy --all-targets -- -D warnings` OK
- `cargo test --test recurrence -- --test-threads=1` — 15/15 (по ревью: 13/13 для t_9d8d2b1b + 2 новые)
- `cargo test --test tasks_api -- --test-threads=1` — 51/51 (изолированно)
- `python3 scripts/privacy-guard.py` — OK (697 files)

`cargo test --workspace` на общей БД — предсуществующий сброс схемы в db_schema.rs (42P07), не блокирующий.

Отчёт создан в приёмке (t_5915b675), т.к. воркер не закоммитил дифф.
