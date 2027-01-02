# Ре-ревью фикса t_a9465b0f — 0.8.0-1

**Карта:** t_beaaf120
**Ревью:** фикса t_a9465b0f, ветка `planner/t_a9465b0f-fix-blockers`, tip `6a8ee7e`
(родитель `855e060`, база `e17657e` = tip `planner/t_fdc384d6-0.8.0-1`)
**Дата:** 2027-01-02
**Роль:** ревьюер (`reviewer-mac`). Код не менялся; добавлен только этот отчёт.

## ВЕРДИКТ: принять по содержанию; один обязательный интеграционный шаг

Оба блокера ре-ревью t_a70fe98f закрыты в тестах `tests/sql_injection.rs`,
все гейты независимо зелёные. **Но** фикс не попал в ветку приёмки:
`6a8ee7e` не является предком `planner/t_fdc384d6-0.8.0-1`
(`git merge-base --is-ancestor 6a8ee7e planner/t_fdc384d6-0.8.0-1` → exit 1;
ветка содержит только `855e060`/`6a8ee7e` в `origin/planner/t_a9465b0f-fix-blockers`).
До приёмки/мерджа t_2f84fb79 фикс нужно перенести (cherry-pick `855e060`+`6a8ee7e`
или мердж `planner/t_a9465b0f-fix-blockers`) в `planner/t_fdc384d6-0.8.0-1`.
Без этого приёмка сольёт `e17657e` без фикса.

## Прогоны (самостоятельно, в `review-t_beaaf120` от `6a8ee7e`)

```bash
$ git checkout -b review-t_beaaf120 6a8ee7e
6a8ee7e t_a9465b0f: фикс 2 блокеров ре-ревью t_a70fe98f — тесты SQL-инъекций фиксируют конкретное поведение

$ cargo fmt --check
(exit 0; пустой вывод)

$ cargo clippy --all-targets -- -D warnings
    Finished `dev` profile [unoptimized] target(s) in 1m 07s
(exit 0; только note про proc-macro-error2 в future-incompat)

$ env -u TELEGRAM_BOT_TOKEN DATABASE_URL="postgres:///planner_check?host=/var/run/postgresql&user=$(id -un)" \
    REDIS_URL='redis://127.0.0.1:6379' cargo test --workspace
total_passed=679 total_failed=0
(exit 0; подсчёт по grep '^test result:')

$ env -u TELEGRAM_BOT_TOKEN DATABASE_URL=... REDIS_URL='redis://127.0.0.1:6379' \
    cargo test --test sql_injection -- --nocapture
running 11 tests
test null_byte_in_intake ... ok
test null_byte_in_title ... ok
test null_byte_in_q_search ... ok
test sql_percent_in_q_search ... ok
... (11 passed; 0 failed; без сообщений "[пропуск]", стенд был жив)

$ python3 scripts/privacy-guard.py
privacy-guard: OK (692 файлов проверено)

$ python3 scripts/sql-guard.py
✓ SQL-гейт: конкатенация SQL не найдена.

$ grep -n "match result" tests/sql_injection.rs   # exit 1 — дикого match Ok/Err не осталось
```

## Проверка пунктов

1. **`sql_percent_in_q_search` (стр. 372–403) — закрыт.**
   Теперь создаёт задачу «задача для поиска», ищет `q="задача%"` и
   утверждает по id, что она **найдена** (стр. 398–403) — не только
   `is_array()`. Это совпадает с производственным `search_tsquery`
   (`src/tasks/repo.rs:493–506`): `to_tsvector('russian', q)` →
   лексемы → `to_tsquery` с `:*` на последней лексеме; для одной
   лексемы `задач` получается префиксный поиск `'задач':*`.
   Тест проходит против живого PostgreSQL (см. прогон выше).
   Не блокирующее: вторая часть с `q="задача_"` (стр. 406–411) всё ещё
   утверждает только `is_array()`; поведение для `_` конкретным
   ожиданием не зафиксировано. Блокер t_a70fe98f требовал именно
   `задача%` и `\0`, поэтому не блокирую.
2. **`null_byte_in_q_search` (стр. 463–500) — закрыт.**
   `assert!(result.is_err())` + `database_error` + `500` в сообщении
   хелпера (`search_tasks failed: {status} {text}`, стр. 200).
   Маппинг подтверждён в `src/error.rs:106–107,128`: `Database` →
   500 `database_error`. `match Ok/Err` удалён.
3. **`null_byte_in_title` (422–460) и `null_byte_in_intake` (559–597) — закрыты.**
   Аналогично: `is_err()` + `database_error` + `500`, никакого
   `match` с двумя зелёными исходами. `contains("500")` здесь не
   случайный подстроковый тест: первый токен сообщения хелпера —
   именно код статуса (`create_task failed: {status} ...`).
4. **Дифф фикса** — только `tests/sql_injection.rs` (+ `docs/tasks/t_a9465b0f.md`).
   `git diff e17657e..6a8ee7e --stat`: 2 файла. Производственный код
   не тронут, `search_tsquery` не менялся.
5. **Отчёт t_a9465b0f** — содержит точные команды и результаты,
   совпадает с независимым прогоном (679 passed).
6. **Интеграция — не закрыта (см. вердикт выше):** фикс живёт только
   в `planner/t_a9465b0f-fix-blockers`, в `planner/t_fdc384d6-0.8.0-1`
   его нет.

## Что исправить (сводка)

- Приёмке: перенести `855e060`+`6a8ee7e` в `planner/t_fdc384d6-0.8.0-1`
  и перепроверить гейты там, прежде чем мержить в `main`.
- Не блокирующее: зафиксировать конкретное ожидание для `q="задача_"`.
