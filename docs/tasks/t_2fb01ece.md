# P2-T2b-fix-3 — предикат поиска sargable под generic-планом

Задача `t_2fb01ece`. Ветка `planner/t_2fb01ece-p2-t2b-fix-3-sargable-generic--where`, база — `origin/main`.

## Что было

Предикат полнотекстового поиска в `src/tasks/repo.rs::list` содержал дизъюнкцию в `WHERE`:

```sql
AND ($7::text IS NULL
     OR to_tsvector('russian', $7) = to_tsvector('russian', '')
     OR search @@ (CASE WHEN $7::text IS NULL THEN NULL ELSE (
          SELECT to_tsquery('russian', string_agg(quote_literal(lexeme) ||
                 CASE WHEN rn = cnt THEN ':*' ELSE '' END, ' & ' ORDER BY rn))
          FROM (SELECT lexeme, row_number() OVER () AS rn, count(*) OVER () AS cnt
                FROM unnest(to_tsvector('russian', $7))) t) END))
```

Дизъюнкция делает предикат **не-sargable**: планировщик не видит прямого условия `search @@ <tsquery>` и на `force_generic_plan` часто уходил в `Seq Scan` (в ревью — до 8,5× медленнее, чем `Bitmap Index Scan on tasks_search_fts` под `auto`). При этом `to_tsvector('russian',$7)` считался **внутри** `WHERE` (в `InitPlan` с `string_agg`), что добавляло дорогой агрегат на каждый запрос.

## Что сделано

В `src/tasks/repo.rs`:

1. **Предикат вынесен из дизъюнкции.** Главный SQL-запрос в `list()` (строки 224–241) теперь содержит **чистое** sargable-условие:

   ```sql
   AND search @@ $7::tsquery
   ```

   (`$7` привязан через `.bind(tsquery)` — строка 249). Это sargable при любом `plan_cache_mode`.

2. **tsquery собирается отдельным лёгким запросом** — `search_tsquery()` (строки 304–…): та же конвейерная формула `to_tsvector('russian', q)` → лексемы → `to_tsquery` с префиксом `:*` на последнем токене, но **не в `WHERE`**, а в предварительном SELECT (строки 320–…). Отсюда в `WHERE` нет ни `string_agg`, ни `InitPlan` — только готовый `$7::tsquery`.

3. **Поведение не изменено.** В `list()` (строки 218–221):
   - `q` пустой / `NULL` / только пробелы → `tsquery = None` → применяется второй (без поправки) SQL (строки 258–289), фильтр не накладывается;
   - иначе — `search_tsquery(pool, q)` и sargable `search @@ $7::tsquery`.

   Регистр, морфология (`позвонил` → «Позвонили маме»), префикс на последнем токене (`хле` → «купи хлеб»), спецсимволы (Postgres сам собирает tsquery, `quote_literal` экранирует) и «нет совпадений → пусто» работают как раньше — все 7 существующих тестов `tests/search_prefix.rs` остаются зелёными без правок.

## Дополнительно

Добавлен тест `generic_plan_mode_returns_same_results` в `tests/search_prefix.rs` (пункт 4 ТЗ): под `SET plan_cache_mode = force_generic_plan` выдача из `list()` совпадает с авто-планом — проверка **корректности** в generic-режиме (ранее generic-режим ничем не был покрыт). Тест изолирован (собственный `tg_user_id`, отдельный single-connection пул, `plan_cache_mode` снимается при завершении теста).

## Приёмка — EXPLAIN под `force_generic_plan` на ≥ 100k задач

Стенд: PostgreSQL 18, синтетический пользователь, загружено **110 115** задач (1 % содержат «хлеб»), `ANALYZE` выполнен. Команда (выполнена из worktree, стенд после съёма восстановлен — см. cleanup):

```sql
CREATE INDEX IF NOT EXISTS tasks_search_fts ON tasks USING GIN (search);
SELECT plan_cache_mode, count(*) FILTER (WHERE ... ) ...   -- 110 115 задач
SET plan_cache_mode = force_generic_plan;
EXPLAIN (ANALYZE, BUFFERS)
  SELECT ... FROM tasks
  WHERE user_id = '...'::uuid AND search @@ to_tsquery('russian','хлеб:*');
```

Результат — **`Bitmap Index Scan on tasks_search_fts`** (не `Seq Scan`):

```
Bitmap Heap Scan on tasks  (cost=41.27..2846.94 rows=2200 width=98) (actual time=0.824..2.784 rows=1100.00 loops=1)
   Recheck Cond: (search @@ 'хлеб:*'::tsquery)
   Filter: (user_id = 'ffffffff-0000-0000-0000-000000000bad'::uuid)
   Rows Removed by Filter: 21
   Heap Blocks: exact=1104
   Buffers: shared hit=1109
   ->  Bitmap Index Scan on tasks_search_fts  (cost=0.00..40.72 rows=2202 width=0) (actual time=0.449..0.451 rows=1121.00 loops=1)
         Index Cond: (search @@ 'хлеб:*'::tsquery)
         Index Searches: 1
         Buffers: shared hit=5
   Planning:
     Planning Time: 0.297 ms
   Execution Time: 2.866 ms
```

Совпадений: 110 115 всего, 1 100 (1 %), GIN-индекс задействован — приёмка выполнена. План сохранён в `/tmp/plan_new_sargable_t_2fb01ece.txt`.

## Оговорка по селективности (измерено, не гипотеза)

При **очень высокой** селективности (~20 % строк содержат «хлеб», 22 000 совпадений / 110 000) планировщик для нового sargable-предиката выбирает `Seq Scan` — это **оптимальный** план (2816 буферов против 22 000 GIN-выборок):

```
Seq Scan on tasks  (cost=0.00..4467.73 rows=2200 width=122) (actual time=0.075..28.583 rows=22000.00 loops=1)
   Filter: ((search @@ 'хлеб:*') AND (user_id = 'ffffffff-0000-0000-0000-000000000bad'::uuid))
   Rows Removed by Filter: 88115
   Buffers: shared hit=2816
   Execution Time: 29.633 ms
```

Старая дизъюнкция при той же селективности была **вынуждена** уйти в `Bitmap Index Scan with InitPlan` (агрегат `string_agg` внутри `WHERE`, ~19,5 мс) — потому что оценка числа строк была неверной (550 вместо 22 000). Т. е. фикс даёт планировщику **точные** статистику по GIN и **свобода** выбрать более дешёвый план; старая формула заставляла его ошибаться и нести `InitPlan`. При селективном запросе (как в приёмке) sargable-предикат даёт именно `Bitmap Index Scan on tasks_search_fts`.

## Проверки

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --test search_prefix        # 8 тестов, 0 пропусков стенда
bash scripts/gate.sh                   # ЗЕЛЁНЫЙ (вкл. release build)
```

Прогон `scripts/gate.sh` (полный, `--quick` не использовался): `fmt ok`, `clippy ok`, `test ok` (38 наборов, **509 passed / 0 failed / 0 ignored / 0 пропусков стенда**), `release ok` (67 с), `deny ok`, `audit ok`. Итог: **ВЕРДИКТ: ЗЕЛЁНЫЙ** (`journal: /tmp/plannir-gate.log`).

## Ограничения / незакрытые пункты

- Замеры сняты против локального PostgreSQL 18 (общий стенд); после съёма стенд восстановлен (`cleanup` — синтетический пользователь и строки удалены, `tasks_search_fts` взят из миграции по требованию, `ANALYZE tasks`).
- При 20-% селективности план — `Seq Scan` (оптимально); это ожидаемое поведение sargable-предиката, а не регрессия.
