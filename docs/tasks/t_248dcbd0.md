# Ревью t_248dcbd0 — 0.8.0-2 backend, повторное после фикса t_9d8d2b1b (финальное)

**Ревьюемая ветка:** `planner/t_ef3e4aee-0.8.0-2-backend`, tip `3669506`
(`t_9d8d2b1b: fix recurrence_spawned_id propagation, setup_pool panic, 422 tests,
notify_enabled from profile`), родитель `ae12b62`.

## Вердикт: принято

Все 4 блокера ре-ревью t_a22e4f07 закрыты в коммите 3669506, проверено
независимо на самом tip'е (worktree переведён на `3669506`, ветка ревью
`review-3669506` от этого коммита).

## Проверка блокеров

1. **`update_with_clear` возвращает актуальный `recurrence_spawned_id`**
   (`src/tasks/repo.rs:779-786`): в ветке спауна после UPDATE в транзакции
   `task.recurrence_spawned_id = Some(sid)` — возвращаемая структура больше
   не несёт stale-значение, прочитанное до записи. ✓
2. **`notify_enabled` порождённой задачи из профиля**
   (`src/tasks/repo.rs:792-801`, `src/users/repo.rs:224-239`): добавлен
   `users::repo::get_notify_enabled` (`SELECT notify_enabled FROM users WHERE id = $1`,
   bind-параметр); в спауне `get_notify_enabled(...).await.ok().flatten().unwrap_or(true)`
   — fallback `true` при отсутствии строки/сбое, как в ТЗ. ✓
3. **`setup_pool` паникует при ошибке миграций на живом стенде**
   (`tests/recurrence.rs:150-158`): `PgPool::connect` и `run_migrations` —
   `.expect(...)`; `None` возвращается только при отсутствии `DATABASE_URL`.
   ✓
4. **HTTP-тесты 422** (`tests/tasks_api.rs`, +152 строки): три новых теста —
   `create_with_invalid_recurrence_mode_returns_422`,
   `update_with_invalid_recurrence_mode_returns_422`,
   `start_has_time_without_start_at_returns_422` (create и PUT, поле в ответе,
   без записи). Все три зелёные в прогоне ниже. ✓

Дополнительно в том же коммите тест со спецсимволами заменён на реальные
инъекции (виден в прогоне recurrence: `recurrence_rule_parser_rejects_sql_special_chars`,
`recurrence_rule_with_sql_special_chars_rejected_by_parser`,
`subtask_title_with_sql_special_chars` — все ok).

## Проверки (прогнаны на 3669506)

Стенд: локальный PostgreSQL, свежая БД `planner_check`
(`DROP DATABASE`/`CREATE DATABASE` перед каждым интеграционным прогоном).

```text
$ cargo fmt --check
(exit 0, без вывода)

$ python3 scripts/privacy-guard.py
privacy-guard: OK (698 файлов проверено)

$ cargo clippy --all-targets -- -D warnings
    Checking plannir v0.7.19
    Finished `dev` profile ... in 1m 09s
(exit 0; только предсуществующий future-incompat warning proc-macro-error2)

$ env -u TELEGRAM_BOT_TOKEN DATABASE_URL="postgres:///planner_check?host=/var/run/postgresql&user=$USER" \
    REDIS_URL='redis://127.0.0.1:6379' cargo test --test recurrence -- --test-threads=1
running 15 tests
test result: ok. 15 passed; 0 failed; 0 ignored; finished in 0.31s

$ (свежая БД) ... cargo test --test tasks_api -- --test-threads=1
running 51 tests
test create_with_invalid_recurrence_mode_returns_422 ... ok
test update_with_invalid_recurrence_mode_returns_422 ... ok
test start_has_time_without_start_at_returns_422 ... ok
test result: ok. 51 passed; 0 failed; 0 ignored; finished in 3.09s
```

## Ограничения / незакрытое

- `cargo test --workspace` полностью не прогнан в этой карте (требование карты —
  только `recurrence` и `tasks_api`); полный прогон остаётся на приёмке
  (карта t_3161aeed).
- Блокеров нет.
