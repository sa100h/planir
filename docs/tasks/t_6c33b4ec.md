# t_6c33b4ec · повторное ревью фикса t_9d8d2b1b (0.8.0-2)

ВЕРДИКТ: нужны правки (блокирующих 1)

## Что проверялось

Ветка `planner/t_ef3e4aee-0.8.0-2-backend`, tip на origin — `ae12b62`
(это `t_2ae4601b`, до фикса). Вердикт и блокеры — `docs/tasks/t_a22e4f07.md`
(коммит `580250e`).

**Важное обстоятельство:** фикс t_9d8d2b1b в origin отсутствует. Он лежит
только незакоммиченными изменениями в worktree `t_9d8d2b1b` на той же ветке
(`git status`: `M src/tasks/repo.rs`, `M src/users/repo.rs`,
`M tests/recurrence.rs`, `M tests/tasks_api.rs`, 240 insertions / 46 deletions),
а заявленный в handoff отчёт `docs/tasks/t_9d8d2b1b.md` отсутствует.
Ревьюер код не менял: дифф применён к собственному worktree поверх `ae12b62`
и проверен на нём; worktree фикса не тронут.

## Блокеры из t_a22e4f07 — по коду закрыты

1. **`update_with_clear` возвращает `recurrence_spawned_id` — ЗАКРЫТ.**
   `src/tasks/repo.rs:749` — `let mut task`; после UPDATE в транзакции
   `task.recurrence_spawned_id = Some(sid)` (строка 784) до возврата.
   `setup_pool` (`tests/recurrence.rs:150–158`) теперь `expect`-падает при
   ошибке подключения и миграций; `None` только когда `DATABASE_URL` не задан.
2. **HTTP-тесты 422 — ЗАКРЫТО.** `tests/tasks_api.rs`: create/PUT на
   `recurrenceMode: "sometimes"` → 422 `validation_failed`, поле названо,
   запись не создана / режим остался `on_due`; `startHasTime: true` без
   `startAt` → 422 на поле `startAt` в create и PUT, значения не записаны.
   Прогнано на живой свежей БД (миграции накатились, `[пропуск]` не печатался):
   3 passed; весь файл изолированно, `--test-threads=1` → 51 passed.
3. **`notify_enabled` не захардкожен — ЗАКРЫТ.** Новый
   `users::repo::get_notify_enabled` (`src/users/repo.rs:231`, bind-параметр);
   `src/tasks/repo.rs:796–800` берёт флаг из профиля, дефолт `true` только
   при отсутствии строки/ошибке запроса.
4. **`cargo fmt --check` — ЗАКРЫТ** (см. гейты).

Попутно: фиктивный тест `recurrence_rule_with_sql_special_chars` (было
обычное `daily`) заменён тремя parser-only тестами на реальные инъекции
(`DROP TABLE`, `DELETE`, `%_ $1`, newline) — парсер отклоняет до БД.

## Единственный блокер

1. **Фикс не закоммичен и не запушен; отчёт t_9d8d2b1b.md отсутствует.**
   origin `planner/t_ef3e4aee-0.8.0-2-backend` заканчивается на `ae12b62`,
   т. е. без всех 4 исправлений. Приёмка (`t_5915b675`) при `git checkout
   origin/planner/t_ef3e4aee-0.8.0-2-backend` получит ветку без фикса и
   смержит в `main` код с открытыми блокерами t_a22e4f07. Нужно: в worktree
   t_9d8d2b1b закоммитить существующий дифф (4 файла), дописать
   `docs/tasks/t_9d8d2b1b.md` и `git push`. По коду доработки не требуются;
   повторное ревью — проверка sha на origin.

## Самостоятельные гейты (worktree ревью, ae12b62 + дифф фикса)

```
$ cargo fmt --check; echo FMT:$?
FMT:0
$ python3 scripts/privacy-guard.py; echo PRIVACY:$?
privacy-guard: OK (697 файлов проверено) PRIVACY:0
$ cargo clippy --all-targets -- -D warnings
    Finished `dev` profile ... CLIPPY:0
$ DATABASE_URL=postgres:///planner_rev_t6c33_rec?... cargo test --test recurrence -- --test-threads=1
15 passed; 0 failed (было 13, из них 3 падали на накатанной БД)
$ DATABASE_URL=postgres:///planner_rev_t6c33_api?... cargo test --test tasks_api -- recurrence_mode_returns_422 start_has_time_without_start_at_returns_422 --test-threads=1
3 passed; 0 failed
$ DATABASE_URL=postgres:///planner_rev_t6c33_api2?... cargo test --test tasks_api -- --test-threads=1
51 passed; 0 failed
```

Полный `cargo test --workspace` на одной общей БД не зелёный — предсуществующий
дефект изоляции, а не регрессия фикса:

```
$ ... DATABASE_URL=planner_rev_t6c33_ws cargo test --workspace --no-fail-fast
passed=506 failed=191   (с фиксом)
$ git stash (база ae12b62) ... DATABASE_URL=planner_rev_t6c33_base cargo test --workspace --no-fail-fast
BASE passed=534 failed=158
```

На базе воспроизводится то же падение `42P07 relation "task_subtasks"
already exists` при параллельном `run_migrations` (см. t_a22e4f07).
Разница 534/158 → 506/191 объясняется именно фиксом: `setup_pool` раньше
молча пропускал интеграционные тесты recurrence (ложные «passed»),
теперь падает при гонке миграций — это и есть требуемое поведение.
Изолированные прогоны по набору на своей БД зелёные: recurrence 15/15,
tasks_api 51/51. Приёмке прогнать наборы раздельно.

## Мелкие замечания (не блокеры)

- `notify_enabled`: `.ok().flatten().unwrap_or(true)` — при ошибке запроса
  молча дефолт `true`; допустимо, но ошибку было бы честнее залогировать.
- `expect` в `setup_pool` — только в тестах, приемлемо.
- `live_app()` в `tests/tasks_api.rs` при недоступном PostgreSQL по-прежнему
  пропускает тесты молча (предсуществующий паттерн); при заданной БД
  ошибка миграций пробрасывается через `?`.
