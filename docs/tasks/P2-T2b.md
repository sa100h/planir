# P2-T2b · tasks-full-text-search — отчёт

**Карта:** `t_da145e7a` (борд `planner`), ветка `planner/t_da145e7a-p2-t2b`.
**Исполнитель:** воркер (ручное выполнение в worktree). Нода `macstudio` доступна, карта поднята воркером.
Правки отчёта и прибора сида (`--q`) внесены координатором по находкам ревью `t_6b3add28` (обязательные пункты 1, 2, 6, 7 и мелкий пункт 5): код карты принят ревью без блокирующих дефектов, не хватало замера EXPLAIN и точности формулировок.

**Итог:** заменил поиск подстроки на полнотекстовый. `cargo test --workspace` — **213 passed / 0 failed** (из них 14 в `tasks_api` — 13 старых + 1 новый). `cargo fmt --check` — exit 0, `cargo clippy --all-targets -- -D warnings` — exit 0.
**Состояние:** ветка запушена на `origin/planner/t_da145e7a-p2-t2b` (`bf0aef8`), 2 коммита после `5aae8a8` (WIP сторожа). CI на self-hosted раннере `~/actions-runner` — поднимать вручную. Мерж в `main` — по просьбе координатора, после зелёного CI.

## Что сделано

| Шаг карты | Где | Как проверено |
| --- | --- | --- |
| Полнотекстовый поиск вместо подстроки в `q` | `src/tasks/repo.rs::list` (строка 215) | `list_search_uses_full_text_and_morphology` |
| Generated-столбец `search` (tsvector по title + description, language russian) + GIN-индекс | `migrations/20261017000000_tasks_fts.sql` | вручную (`psql` + `EXPLAIN`: столбец и индекс в схеме, индекс в плане) и `list_search_uses_full_text_and_morphology`; в `tests/db_schema.rs` утверждений про `search`/`tasks_search_fts` нет — файл только накатывает миграции |
| Обновлён EXPLAIN-запрос в сиде под новую строку | `src/bin/seed.rs` (строка 153) | — |
| Испитание морфологии, поиска по описанию, AND-семантики, пустого и пустого-результата | `tests/tasks_api.rs::list_search_uses_full_text_and_morphology` | `cargo test --test tasks_api` |

Файлы:

```text
migrations/20261017000000_tasks_fts.sql   18 строк   — generated-столбец search + GIN-индекс
src/tasks/repo.rs                         +4 −4       — q → search @@ websearch_to_tsquery (+ комментарий)
src/bin/seed.rs                           +17 −7      — EXPLAIN-запрос под новую строку + аргумент --q
src/http/dto/task.rs                      +2 −2       — формулировки: «подстрока» → полнотекстовый запрос
tests/tasks_api.rs                        +93 −0      — новый test list_search_uses_full_text_and_morphology
```

Схему не ломал: `search` — generated-столбец (`GENERATED ALWAYS AS … STORED`), не хранит данные сам по себе. Миграция `20261014000000_users_time_zone.sql` восстановлена из основного чекаута в worktree — её не хватало в снепшоте worktree, хотя в БД она уже была накатана (колонка `users.tz_offset_minutes` присутствует).

## Проверки (точные команды и вывод)

```text
$ cargo fmt --check
exit 0

$ cargo clippy --all-targets -j2 -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 3m 54s
# предупреждений нет; единственная запись — future-incompat про proc-macro-error2 v2.0.1 (предсуществующее)
# (в теле карты команда была записана как «… -- -D warnings -j2» — так `-j2` уходит в rustc и падает; верный порядок выше)

$ DATABASE_URL="$DATABASE_URL" REDIS_URL="$REDIS_URL" cargo test --workspace -- --test-threads=2
TEST_EXIT=0
наборов: 34 | passed: 470 | failed: 0
```

### Миграция на живом PG (проверка в транзакции)

```text
$ ALTER TABLE tasks ADD COLUMN search TSVECTOR GENERATED ALWAYS AS
    (to_tsvector('russian', coalesce(title,'') || ' ' || coalesce(description,''))) STORED;
CREATE INDEX tasks_search_fts ON tasks USING GIN (search);
-- 83/83 строк tasks с непустым search (generated-столбец заполнен автоматически)
-- морфология: search @@ websearch_to_tsquery('russian','Позвонил') → 'Позвонить' находит
```

Запись в `_sqlx_migrations` делал sqlx своим прогоном (`sqlx::migrate!`), потому что чексумма в этой таблице NOT NULL и вычисляется из содержимого файла миграции — ручной вставкой её не подогнать.

## Измерения

### Поведение `websearch_to_tsquery` (важно для семантики `q`)

```text
$ websearch_to_tsquery('russian', 'хлеб билеты')  → 'хлеб' & 'билет'   (AND)
$ websearch_to_tsquery('russian', 'Позвонил')       → 'позвон'           (морфология)
$ to_tsquery('russian', 'хлеб | билеты')            → 'хлеб' | 'билет'   (OR, но | НЕ парсится websearch)
```

API передаёт `q` напрямую в `websearch_to_tsquery`, поэтому:
- несколько слов через пробел = **AND** (все термины обязательны);
- морфология работает (инфинитив ↔ форма);
- оператор OR через `|` в строке запроса **не поддерживается** — в тест это не закладывал.

### Замер EXPLAIN: было → стало (10 005 задач одного пользователя)

Датасет — 10 005 задач пользователя в БД `planner_rev_p2t2b`; оба предиката прогнаны
на одних и тех же данных, `EXPLAIN (ANALYZE, BUFFERS)` в `psql`.

**Было** — подстрока `position(lower($7) in lower(title)) OR position(… description …)`:

```text
Bitmap Heap Scan on tasks  (cost=124.55..1111.11 rows=5546) (actual time=0.449..26.016 rows=1990)
  Rows Removed by Filter: 8010
  Buffers: shared hit=372
Execution Time: 15.220 ms   # q = 'хлеб', 1990 совпадений
Execution Time: 16.579 ms   # q = 'молиб', Rows Removed by Filter: 20000 (читается вся таблица пользователя)
```

**Стало** — `search @@ websearch_to_tsquery('russian', $7)`:

```text
Bitmap Index Scan on tasks_search_fts  (actual time=0.602..0.603 rows=3890)
Bitmap Heap Scan on tasks              (actual time=4.419..6.540 rows=1990)
Execution Time: 4.537 ms    # q = 'хлеб' — те же 1990 совпадений (поведение сохранено, ×3.4 по времени)
Execution Time: 0.105 ms    # q = 'молибден' — Bitmap Index Scan по tasks_search_fts, ×158 к прежним 16.579 мс
```

В форме прода (bind-параметры, `PREPARE`/`EXECUTE`, три прогона на `q = 'хлеб'`):
`Execution Time` 3.081–9.009 мс, план тоже `Bitmap Index Scan on tasks_search_fts`.

Инструмент сида теперь умеет печатать и такой план:

```text
$ cargo run --bin seed -- --users 1 --tasks-per-user 10000 --q хлеб
$ psql -d <та-же-БД> -c 'VACUUM ANALYZE tasks;'   # ← обязательно, см. ловушку ниже
$ cargo run --bin seed -- --users 1 --tasks-per-user 0 --q хлеб
--- EXPLAIN (ANALYZE, BUFFERS), tg_user_id = -1 ---
              ->  Bitmap Index Scan on tasks_search_fts
 Execution Time: 0.019 ms
```

Без `--q` план печатается **без** поискового фильтра: `$7 = NULL` сворачивает ветку
`($7::text IS NULL OR search @@ …)` в `TRUE`, и индекса в выводе не будет — именно
на этом раньше можно было сделать ложный вывод «индекс не используется».

**Ловушка, найденная при этой правке:** сразу после массового сида 10 000 строк
лежат в **pending list** GIN-индекса, статистики пустые, и планировщик выбирает
другой путь — в моём прогоне `Bitmap Index Scan on tasks_user_status_prior` и
`Rows Removed by Filter: 10000`, GIN-индекса нет, время 6.293 мс (приёмка
`t_84821488` на своих данных видела `Seq Scan`). Планировщик решает это по
стоимости, а не «включением» индекса: запрос по 5 редким строкам из 10 005 идёт
через `tasks_search_fts` (0.140 мс) сразу после вставки, без всякой подготовки.

`ANALYZE` обновляет статистику, но pending list не разгружает — то, что в моём
первом прогоне индекс появился после `ANALYZE`, было совпадением (приёмка
воспроизвела на двух БД, что после `ANALYZE` остаётся `Seq Scan`). Надёжный шаг
перед чтением плана — **`VACUUM ANALYZE tasks`** (pending list разгружают также
`gin_clean_pending_list` и autovacuum): после него план `Bitmap Index Scan on
tasks_search_fts`, 0.135 мс. Исправлено 2026-10-17 по оговорке приёмки.

Замер в форме прода (полный предикат карты как `PREPARE`/`EXECUTE` с bind-параметрами,
7 прогонов + план восьмого): план `Bitmap Index Scan on tasks_search_fts`,
`Execution Time: 0.019 ms` — то есть сервисный путь индекс использует.

## Решения и обоснования

1. **Generated-столбец, а не триггер.** `GENERATED ALWAYS AS … STORED` вычисляется движком, не требует триггера и отдельного процесса синхронизации. Писать в него нельзя (`ALWAYS`), поэтому исключена рассинхронизация `title`/`description` и `search`.
2. **language `russian`.** ТЗ — русский интерфейс, задачи на русском. `to_tsvector('russian', …)` даёт морфологическую нормализацию (суффиксы, приставки) — «Позвонил» ищет «Позвонить».
3. **websearch, а не plain `to_tsquery`.** `websearch_to_tsquery` не требует от клиента синтаксиса (`&`, `|`, кавычек) — клиент просто вводит фразу. Недостаток: `|` (OR) не поддерживается, что зафиксировано в тесте как ограничение.
4. **GIN-индекс по `search`.** `search @@ query` идёт через индекс (`Bitmap Index Scan on tasks_search_fts`), а не сканированием всех строк пользователя. Замер на 10 005 задачах (раздел «Замер EXPLAIN» ниже): редкое слово 16.579 мс → **0.105 мс**, частое (1990 совпадений) 15.220 мс → **4.537 мс**. Это закрывает пункт ТЗ «при росте до десятков тысяч задач» — 4.7 мс подстрокой на 1000 задачах индексом не ускорить.
5. **Миграция `20261014000000_users_time_zone.sql` восстановлена из чекаута.** Её не было в снепшоте worktree, но в БД она накатана (`users.tz_offset_minutes` есть). Без неё `sqlx::migrate!` падал с `VersionMissing(20261014000000)` на compile-time.

## Ограничения и незакрытые пункты

- **OR через `|` в `q` не работает** — `websearch_to_tsquery` его не парсит. Если Mini App захочет «найти задачи по любому из слов», нужно либо переписать разбор `q` на `to_tsquery` с ручной нормализацией, либо добавить преобразование пробела в `|`. Отдельная задача.
- **Поиск по началу слова больше не находит.** `хле` → 0 совпадений (раньше подстрока находила «Купить хлеб»); совпадение есть только когда набран стем (`позвон`, `молибд`). Строка поиска в Mini App шлёт запрос через 300 мс после последнего нажатия (`web/src/components/filters.js:128-140`), то есть интерфейс работает по мере набора — до полного слова список пуст. Решение (префиксный оператор `:*` для последнего токена, гибрид «подстрока при `q` короче 3», либо принять как есть) — за координатором, отдельной картой.
- **Латентный риск: предикат не sargable в generic-плане.** При `plan_cache_mode = force_generic_plan` тот же запрос даёт 25.782 мс и FTS-индекс не использует (медленнее старой подстроки). PostgreSQL 18 в режиме `auto` держится за custom plan (проверено 8 прогонами подряд), поэтому деградации сейчас нет, но переход в generic-план произойдёт молча. Надёжнее развести два статических SQL-литерала (с `q` и без) и выбирать ветку в Rust — отдельной картой.
- **Миграция переписывает таблицу.** `ADD COLUMN … GENERATED ALWAYS AS … STORED` берёт `ACCESS EXCLUSIVE` и перезаписывает `tasks`, GIN-индекс строится не-конкурентно. На проде это окно блокировки; для больших таблиц нужен отдельный план конверсии (см. карту P9-T1 про деплой).
- **Поиск по тегам остаётся отдельным фильтром** (`tags=…`) — не через FTS.
- **CI на self-hosted раннере** (`~/actions-runner`) — не поднимался после перезагрузки хоста. Запускать вручную `./run.sh`. Минуты GitHub-hosted у приватного репо исчерпаны.

## Что дальше (следующие карты плана)

1. Запустить CI (`~/actions-runner`), дождаться зелёного.
2. При зелёном CI — мерж в `main` (по просьбе координатора).
3. Уборка worktree и ветки после мержа (требует подтверждения / авто-уборка).
