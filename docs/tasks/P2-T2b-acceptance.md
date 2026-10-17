# Приёмка P2-T2b · полнотекстовый поиск задач вместо подстроки

Карта приёмки: `t_84821488` (роль — приёмщик). Проверенная ветка:
`planner/t_da145e7a-p2-t2b`, head `6d362fc07cd912fc0d292e2048b0010c8dfe0202`
(`6d362fc`) — тот же sha на origin (`git ls-remote --heads origin
'planner/t_da145e7a-*'` → единственная ветка карты). Проверял сам, в свежем
worktree `/tmp/acc-p2t2b` (detached HEAD на `6d362fc`), сборка —
`CARGO_TARGET_DIR=/home/dev/projects/planner/target` (общий, диск; `/tmp` —
tmpfs 3.9 ГБ, сборка туда не помещается).

Ни отчёту исполнителя (`docs/tasks/P2-T2b.md`), ни отчёту ревьюера
(`docs/reviews/P2-T2b-review.md`, ветка `planner/t_6b3add28-p2-t2b`, коммит
`9c26d53`) как доказательствам не доверял: все числа ниже — мой прогон.

## Вердикт

**ПРИНЯТО: 8 из 8 критериев воспроизведены своим прогоном, находки ревьюера
подтверждены 8 из 8.** Блокирующих дефектов кода нет; гейты зелёные
(`fmt` 0, `clippy` 0, `cargo test --workspace` — 34 набора / **470 passed /
0 failed / 0 ignored / 0 пропусков**), миграция накатывается на чистой БД и
создаёт ровно `tsvector`-столбец + GIN-индекс, индекс реально попадает в план на
10 000 задач (0.053–1.028 мс против 9.2–11.8 мс у старой подстроки), морфология,
регистр, поиск по описанию, пустой `q` и спецсимволы ведут себя как заявлено.

Две оговорки, обе — не дефекты кода (правки документации и порядка мержа):

1. **Отчёт карты содержит неверный механизм.** `docs/tasks/P2-T2b.md:116-121`
   утверждает, что после массового сида план переключается на
   `Bitmap Index Scan on tasks_search_fts` **после `ANALYZE tasks`**. У меня это
   не воспроизводится: после `ANALYZE` (дважды, на двух разных БД) план остаётся
   `Seq Scan`; индекс появляется только после **выталкивания GIN pending list**
   (`VACUUM`, `gin_clean_pending_list`, в проде — autovacuum). Числа — в разделе
   «Расхождения 1».
2. **Ветка стоит на старой базе.** `merge-base(90d07f2, 6d362fc) = e819d6c`, то
   есть `main` ушёл вперёд. Слияние проверено вне рамок карты: `git merge-tree`
   текстово чистое (exit 0), а на слитом дереве гейты тоже зелёные — `fmt` 0,
   `clippy` 0, тесты **483 passed / 0 failed / 0 пропусков**.

## Таблица: критерий → команда → вывод → итог

| # | Критерий | Команда / способ | Вывод | Итог |
|---|---|---|---|---|
| 1 | `cargo fmt --check` | `cargo fmt --check` в `/tmp/acc-p2t2b` | `fmt exit=0` | выполнен |
| 2 | `cargo clippy --all-targets … -D warnings` | `cargo clippy --workspace --all-targets -- -D warnings` (`CARGO_BUILD_JOBS=2`) | `clippy exit=0`; единственная запись — предсуществующее `proc-macro-error2 v2.0.1` (future-incompat), `Finished dev profile … in 18.70s` | выполнен |
| 3 | `cargo test --workspace` | `cargo test --workspace -- --test-threads=2` (`RUST_TEST_THREADS=2`, БД `acc_p2t2b_tests` — **пустая**, наборы накатывают миграции сами) | `test exit=0`; наборов **34**, passed **470**, failed **0**, ignored **0**, `[пропуск]` **0**; lib 213, `tasks_api` 14 (в т.ч. `list_search_uses_full_text_and_morphology ... ok`) | выполнен |
| 4 | Миграция создаёт `tsvector`-колонку и GIN-индекс | 6 файлов `migrations/*.sql` по порядку в свежую БД `acc_p2t2b_final` | `information_schema.columns` → `search \| tsvector \| ALWAYS \| to_tsvector('russian'::regconfig, (COALESCE(title,''::text) \|\| ' '::text) \|\| COALESCE(description,''::text)))`; `pg_indexes` → `CREATE INDEX tasks_search_fts ON public.tasks USING gin (search)`; после вставки 10 000 строк `search IS NOT NULL` = 10 000/10 000; реактивность проверена UPDATE-ом (совпадений по «молибден» 1 → 0 после чистки заголовка и описания → 1 после возврата); приложение принимает миграцию: в `_sqlx_migrations` (БД `acc_p2t2b_seed`, накат `plannir::db::run_migrations`) `20261017000000 \| tasks fts \| t` | выполнен |
| 5 | `EXPLAIN (ANALYZE, BUFFERS)` на 10 000 задач использует индекс, а не Seq Scan | свои 10 000 задач одного пользователя (`tg_user_id = -1`), PostgreSQL **18.6**, `EXPLAIN (ANALYZE, BUFFERS)`; обе формы — и подстановкой константы, и полным запросом `repo.rs` через `PREPARE`/`EXECUTE` (bind) | индекс `tasks_search_fts` в плане на выборках 0.01 %, 1 %, 10 %, 20 %: 0.053 / 0.215 / 1.028 / 0.970 мс; в форме прода (bind, `limit=51`, 5 прогонов подряд, `plan_cache_mode=auto`) — тот же `Bitmap Index Scan on tasks_search_fts`, 0.278–0.646 мс; `Seq Scan` планировщик выбирает только на выборке 89 % — это его правильный выбор, а не отсутствие индекса. **Оговорка:** в состоянии «сразу после массовой вставки» (GIN pending list полон) даже после `ANALYZE` планировщик берёт `Seq Scan` — см. расхождение 1 | выполнен с оговоркой |
| 6 | Морфология, регистр, пустой `q`, спецсимволы | SQL на тех же данных: `search @@ websearch_to_tsquery('russian', q)` против старой подстроки; плюс чтение `src/http/dto/task.rs:361-363` (`non_empty`) | морфология: `Позвонил` / `позвонили` / `ПОЗВОНИЛ` → **1** (у подстроки 0), `Позвонить` → 1; регистр: `ПОЗВОНИТЬ` → 1, `Билет` → 100, `билеты` → 100; описание: `молоко` → 2000; AND: `хлеб билеты` → 100 (у подстроки 0); пустой `q`: bind `NULL` → 10 000 строк, строка `''` в SQL → 0 строк (`websearch_to_tsquery('russian','')` пуст), но до репозитория `''` не доходит — `non_empty` = `trim` + отброс пустого, поэтому `?q=` и пробелы дают все задачи; спецсимволы (`"`, `&|!():*<>`, `--`, `;DROP TABLE tasks`, `"непарная`, `'; SELECT 1; --`, `*`, `\\`) — **0 ошибок**, всё сводится к пустому tsquery/0 совпадений (только NOTICE), `count(*) tasks` = 10 000 (вставки нет, только bind) | выполнен |
| 7 | Обе копии запроса (`repo.rs`, `seed.rs`) согласованы; `Cargo.lock` неизменен | свой скрипт извлечения SQL-литералов из исходников head'а (снятие Rust-переносов строк) + `git diff --numstat` | текст из `src/tasks/repo.rs:210-227` и из `src/bin/seed.rs:157-175` — **842 символа каждый, равны символ в символ** (у сида только префикс `EXPLAIN (ANALYZE, BUFFERS) `); в диффе нет `Cargo.lock`/`Cargo.toml` | выполнен |
| 8 | Замеры исполнителя проверены на одних и тех же данных | свой датасет + своя таблица «было → стало» (раздел ниже) | числа исполнителя/ревьюера **не воспроизвелись** (другой датасет — «Сидированная задача N»), проверял на своих: 9.2–11.8 мс → 0.053–1.028 мс на одной и той же таблице, вывод тот же | выполнен |

Дифф ветки против `main` (трёхточечный, `git diff --numstat 90d07f2...6d362fc`) —
7 файлов, лишнего нет: `docs/tasks/P2-T2b.md` 148/0,
`migrations/20261014000000_users_time_zone.sql` 23/0 (побайтово равна копии в
`main`: md5 `bf3e7368bd29852584b6dc5734c1a2ea` в обоих), `migrations/20261017000000_tasks_fts.sql`
18/0, `src/bin/seed.rs` 17/7, `src/http/dto/task.rs` 2/2, `src/tasks/repo.rs` 4/4,
`tests/tasks_api.rs` 93/0. `Cargo.lock`/`Cargo.toml` — пусто.

## EXPLAIN-выводы (свои, 10 000 задач одного пользователя, PG 18.6)

Датасет `acc_p2t2b_final`: 10 000 задач, `tg_user_id = -1`, точки избирательности
`молибден` 1 строка, `билет` 100, `хлеб` 1000, `молоко` 2000 (только в описании),
`задача` 8998. Одна и та же таблица для «было» (подстрока
`position(lower($7) in lower(title)) OR position(… description …)`) и «стало»
(`search @@ websearch_to_tsquery('russian', $7)`).

```text
было  q=молибден (1 строка):    Seq Scan  cost=0.00..659.00  rows=1     Execution Time: 9.178 ms
стало q=молибден:               Bitmap Index Scan on tasks_search_fts   Execution Time: 0.053 ms
было  q=билет (100 строк):      Seq Scan  cost=0.00..659.00  rows=100   Execution Time: 11.802 ms
стало q=билет:                  Bitmap Index Scan on tasks_search_fts   Execution Time: 0.215 ms
было  q=хлеб (1000 строк):      Seq Scan  cost=0.00..659.00  rows=1000  Execution Time: 11.734 ms
стало q=хлеб:                   Bitmap Index Scan on tasks_search_fts   Execution Time: 1.028 ms
было  q=молоко (2000 строк):    Seq Scan  cost=0.00..659.00  rows=2000  Execution Time: 8.152 ms
стало q=молоко:                 Bitmap Index Scan on tasks_search_fts   Execution Time: 0.970 ms
было  q=задача (8998 строк):    Seq Scan                              Execution Time: 6.931 ms
стало q=задача:                 Seq Scan (выбор планировщика)          Execution Time: 4.302 ms
```

Форма прода — полный запрос `src/tasks/repo.rs` (все 13 bind-параметров, `q`
задан, `limit = 50` → из БД читается 51) через `PREPARE`/`EXECUTE`:

```text
bind, q = билет, 5 прогонов подряд, plan_cache_mode = auto:
   Bitmap Index Scan on tasks_search_fts (Index Cond: search @@ '''билет'''::tsquery) каждый раз
   Execution Time: 0.646 / 0.358 / 0.383 / 0.278 / 0.362 ms
bind, q = билет, plan_cache_mode = force_generic_plan:
   Seq Scan  cost=0.00..3309.00 rows=1   Execution Time: 16.508 ms   ← FTS-индекс не использован
bind, q = билет, plan_cache_mode = force_custom_plan:
   Bitmap Index Scan on tasks_search_fts                            Execution Time: 0.396 ms
bind, q = NULL:
   Seq Scan, 10 000 строк, в плане нет поискового условия вовсе     Execution Time: 8.012 ms
```

Прибор сида (`/home/dev/projects/planner/target/debug/seed`, собран из
`6d362fc`), БД `acc_p2t2b_seed`, 10 000 задач, `q = 7777` (редкий токен):

```text
1) сразу после массовой вставки      → Bitmap Index Scan on tasks_user_status_prior,
                                       Rows Removed by Filter: 9999, 8.269 ms   (GIN-индекса в плане нет)
1b) без --q                         → в плане поискового условия нет вовсе (ловушка q = NULL)
2) после ANALYZE tasks              → Seq Scan, 5.071 ms                       (GIN-индекса НЕТ)
3) после выталкивания pending list  → Bitmap Index Scan on tasks_search_fts, 0.335 ms
```

## Способ проверки `q` без API (SQL) и с API

Поведение `q` проверено на одном и том же датасете двумя независимыми способами:
SQL-запросом (таблица выше) и настоящим тестом через роутер
(`cargo test --test tasks_api` → `list_search_uses_full_text_and_morphology ... ok`:
морфология «Позвонил» → «Позвонить», поиск по описанию, AND для двух слов, пустой
`q` и «нет совпадений → пустой список, не ошибка»).

## Расхождения

1. **Механизм в отчёте карты назван неверно (`docs/tasks/P2-T2b.md:116-121`).**
   Отчёт: «сразу после массового сида статистики пустые … после `ANALYZE tasks` на
   тех же данных план переключается на `Bitmap Index Scan on tasks_search_fts`
   (0.078–0.131 мс)». У меня после `ANALYZE` план остаётся `Seq Scan` — дважды, на
   двух независимых БД (мой датасет и датасет прибора сида):

   ```text
   ANALYZE tasks (1-й) → Seq Scan  cost=8.17..558.17 rows=50   Execution Time: 4.711 ms
   ANALYZE tasks (2-й) → Seq Scan  cost=8.17..558.17 rows=50   Execution Time: 6.008 ms
   VACUUM ANALYZE      → Bitmap Index Scan on tasks_search_fts  Execution Time: 0.116 ms
   ```

   Причина измерима: у GIN-индекса в `pg_class` меняются страницы только после
   выталкивания pending list (`tasks_search_fts.relpages` 189 → 268,
   `gin_clean_pending_list('tasks_search_fts')` вернул 164–209 страниц), и оценка
   стоимости индекса падает с «дороже Seq Scan» до `cost=13.07`. Практический
   вывод: в проде индекс подхватится autovacuum-ом, но «ANALYZE после сида» как
   рецепт из отчёта — неверен; для ручного замера нужен `VACUUM` (или
   `gin_clean_pending_list`). Это правка отчёта (одна строка), кода не касается.
2. **Числа исполнителя/ревьюера не воспроизводятся на моём датасете** (ожидаемо:
   другой состав данных, у них «Сидированная задача N»). Их 16.579 → 0.105 мс и
   12.135 → 0.490 мс у меня дают 9.178 → 0.053 мс и 11.802 → 0.215 мс. Вывод
   совпадает (индекс в плане, разница в 20–200 раз на избирательных выборках),
   цифры — мои.
3. **Команда в теле карты неисполнима как записана.** `cargo clippy --all-targets
   -- -D warnings -j2` → `-j2` уходит в rustc: `the -Z unstable-options flag must
   also be passed to enable the flag jobs`, exit 101. Проверял `cargo clippy
   --workspace --all-targets -- -D warnings` с `CARGO_BUILD_JOBS=2` (переменная,
   а не флаг после `--`). Это оговорка к тексту карты, не к коду.
4. **Моя собственная ошибка стенда (для протокола).** Первый прогон тестов я
   сделал на уже накатанной БД — 5 испытаний `admin_access` упали с
   `ExecuteMigration(… relation "users" already exists … 20261003000000)`: эти
   наборы накатывают миграции сами и ждут пустую БД. После `dropdb/createdb` —
   `exit=0`, 470 passed, 0 пропусков. Отчётность привожу как есть.

## Статус находок ревьюера `t_6b3add28` (8 из 8 проверены)

| # | Находка | Как проверил | Итог |
|---|---|---|---|
| 1 | Нет замера EXPLAIN «до/после» в отчёте | прочитал `docs/tasks/P2-T2b.md:74-125` в `6d362fc` + сделал свой замер | закрыта (числа есть, вывод подтверждён), **но механизм в этом же блоке описан неверно — расхождение 1** |
| 2 | Прибор сида биндит `q = NULL`, FTS-индекса в плане быть не может | прочитал `src/bin/seed.rs:146-191`, запустил прибор с `--q 7777` и без | закрыта: `--q` появился, доккомментарий про `q = NULL` есть, прибор печатает FTS-план (после выталкивания pending list) |
| 3 | Поиск по началу слова перестал работать | SQL на своём датасете | подтверждена: `хле` 0 против 1000 у подстроки, `позво` 0 против 1, `молиб` 0 против 1; совпадение только на стеме (`позвон` 1, `молибд` 1) |
| 4 | Предикат не sargable в generic-плане | `SET plan_cache_mode = force_generic_plan` + `EXECUTE` полного запроса | подтверждена: `Seq Scan`, 16.508 ms, FTS-индекс не использован; force_custom_plan — 0.396 ms с индексом |
| 5 | Устаревшие комментарии про «подстроку» | `grep -n "одстрока" src/tasks/repo.rs src/http/dto/task.rs` → пусто | закрыта |
| 6 | Неточности отчёта (`+14 −9`, ссылка на `db_schema`) | отчёт в `6d362fc`: `tests/tasks_api.rs +93 −0`; утверждения про `db_schema` больше нет | закрыта |
| 7 | В отчёте засвечен `DATABASE_URL` | `grep -n "DATABASE_URL\|postgres://" docs/tasks/P2-T2b.md` → только `$DATABASE_URL` в команде прогона | закрыта |
| 8 | Миграция переписывает таблицу (`ACCESS EXCLUSIVE`) | отчёт, раздел «Ограничения» (строка 140) | зафиксирована в отчёте; подтверждаю как риск развёртывания |

## Дополнительно, вне рамок карты: слияние с `main` не ломает `main`

`merge-base(90d07f2, 6d362fc) = e819d6c` — ветка не содержит более поздних
коммитов `main`. Проверил: `git merge-tree --write-tree --name-only 90d07f2
6d362fc` → exit 0, дерево `b5b2e06e299bab4681bf56ddcf77c657b17b92e0` (текстовых
конфликтов нет; staged-состав слияния — ровно `docs/tasks/P2-T2b.md`,
`migrations/20261017000000_tasks_fts.sql`, `src/bin/seed.rs`,
`src/http/dto/task.rs`, `src/tasks/repo.rs`, `tests/tasks_api.rs`). На слитом
дереве: `fmt exit=0`, `clippy exit=0`, `cargo test --workspace -- --test-threads=2
exit=0` — **483 passed / 0 failed / 0 пропусков** (разница с 470 — тесты, которые
`main` принёс после базы ветки). Все прогоны — во временных worktree, ветка карты
не изменялась.

## Чего не смог проверить

- **CI на self-hosted раннере** (`~/actions-runner`): не поднимал. Вердикт по CI —
  за координатором.
- **Прод-объёмы (100k+ строк)** и поведение generic-плана на них (находка 4) — не
  измерял, стенд локальный.
- **Mini App в браузере.** Регрессия префиксного поиска (находка 3) выведена из
  SQL-замеров и чтения `web/src/components/filters.js` (по отчёту ревьюера);
  набором букв в живом интерфейсе не проверял.
- **MinIO** не поднимал: наборы, которым он нужен, в прогоне не пропустились и не
  упали (`[пропуск]` = 0), отдельно их стенд не проверял.
- **Абсолютные числа отчётов исполнителя и ревьюера** на их датасете: их данные
  недоступны в моём прогоне (БД ревьюера `p2t2b_check` с 10 000 строк сохранена и
  я на ней индекс в плане вижу — `Bitmap Index Scan on tasks_search_fts` — но это
  их данные и их состояние статистик, а не основание для моего вывода).

## Как воспроизвести

```text
git worktree add --detach /tmp/acc-p2t2b 6d362fc
export CARGO_TARGET_DIR=/home/dev/projects/planner/target CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=2
cd /tmp/acc-p2t2b
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings
createdb acc_p2t2b_tests            # пустая: наборы накатывают миграции сами
DATABASE_URL='postgres:///acc_p2t2b_tests?host=/var/run/postgresql&user=planner' \
  REDIS_URL=redis://127.0.0.1:6379 cargo test --workspace -- --test-threads=2
# замеры: свежая БД + 6 миграций + свои 10 000 задач одного пользователя
createdb acc_p2t2b_final
for f in $(ls migrations/*.sql | sort); do psql -d acc_p2t2b_final -f "$f"; done
psql -d acc_p2t2b_final -f <сид 10 000 задач>
psql -d acc_p2t2b_final -c "ANALYZE tasks;"
psql -d acc_p2t2b_final -c "SELECT gin_clean_pending_list('tasks_search_fts');"   # ← без этого шага индекса в плане не будет
psql -d acc_p2t2b_final -c "EXPLAIN (ANALYZE, BUFFERS) SELECT id FROM tasks
  WHERE user_id = (SELECT id FROM users WHERE tg_user_id = -1)
    AND search @@ websearch_to_tsquery('russian','молибден');"
```

Полные журналы прогона (гейты, clippy, выводы EXPLAIN, опыт с pending list,
прогон прибора сида, слияние с `main`) — в
`/home/dev/.hermes/profiles/reviewer-remote/cache/scratch/acc-p2t2b/`
(`measure_final.out`, `plan_experiment.out`, `seed_run1.out`, `seed_run2.out`,
`seed_run3.out`, `clippy.log`, `tests2.log`, `merge_*.out`). Скрипты замера
(`extract_sql.py`, `gen_measure.py`, `plan_experiment.sh`, `pending_experiment.sh`,
`seed_instrument.sh`, `merge_check.sh`) — там же; в ветку приёмки их не кладу
(`docs/` — место отчётов, не стендов). Временные worktree `/tmp/acc-p2t2b` и
`/tmp/acc-merge` и свои БД (`acc_p2t2b_*`) после сдачи убраны.
