# Приёмка P2-T2b-fix-2 · префиксный поиск последнего токена

**Приёмщик**: координатор (за исполнителя приёмки — воркер `reviewer-remote` трижды
упал по протоколу: `worker exited cleanly (rc=0) without kanban_complete`, runs 421/423/425).
**Дата**: 2026-10-25
**Предмет**: ветка `planner/t_578c4f4e-p2-t2b-fix-2` @ `116d8b72`, слита в `main` (`6ea27ff`).
**Проверено на**: `main` @ `63742fa` (ветка карты после `git merge origin/main` совпадает с ним).

## ВЕРДИКТ: ПРИНЯТО

Главный критерий выполнен на живой БД. Все остальные пункты — тоже, кроме пункта 4
в его буквальной формулировке (разбор ниже: формулировка неверна, поведение — верное).

---

## 1. Главный критерий: `хле` находит «Купить хлеб»

```
$ git log --oneline -1 origin/planner/t_578c4f4e-p2-t2b-fix-2
116d8b7 fix(t_578c4f4e): починить дефекты в новых тестах префиксного поиска

$ git merge-base --is-ancestor 116d8b72 origin/main && echo ДА
ДА, предок main
```

Предикат из `main` выписан и прогнан на живой БД (`psql -d planner`) — не через тесты,
а той же формулой, что в `src/tasks/repo.rs:318` (`search_tsquery`):

```sql
SELECT (SELECT to_tsquery('russian', string_agg(quote_literal(lexeme) ||
                  CASE WHEN rn = cnt THEN ':*' ELSE '' END, ' & ' ORDER BY rn))
        FROM (SELECT lexeme, row_number() OVER () AS rn, count(*) OVER () AS cnt
              FROM unnest(to_tsvector('russian', q))) t)::text
```

Фикстуры посеяны штатно (колонка `search` — GENERATED, пишется только `title`):

```
DELETE 0
INSERT 0 2
```

Результат:

```
   запрос    |     tsquery     | найдено |   заголовки
-------------+-----------------+---------+----------------
 хле         | 'хле':*         |       1 | Купить хлеб
 купить хле  | 'куп' & 'хле':* |       1 | Купить хлеб
 позвонил    | 'позвон':*      |       1 | Позвонили маме
 ХЛЕ         | 'хле':*         |       1 | Купить хлеб
 Хле         | 'хле':*         |       1 | Купить хлеб
 абракадабра | 'абракадабр':*  |       0 |
 &           |                 |       0 |
 |           |                 |       0 |
 !           |                 |       0 |
 :           |                 |       0 |
 "           |                 |       0 |
 '           |                 |       0 |
             |                 |       0 |
```

**Главный критерий закрыт.** `websearch_to_tsquery`, из-за которого предыдущая попытка
(`t_00d0e24f`) была не принята, не используется:

```
$ git grep -n "websearch_to_tsquery" 116d8b72 -- src/
(пусто)
```

Подкритерии: морфология цела (`позвонил` → «Позвонили маме», префикс `'позвон':*`
покрывает обе формы), регистр не важен (`ХЛЕ`/`Хле` → тот же tsquery), пустой ввод и
пробелы дают `tsquery = NULL` — в `repo.rs` это ветка `match None`, фильтр не
применяется, отдаются все задачи (`всего_задач_юзера = 2`). Спецсимволы дают `tsquery = NULL`,
а не синтаксическую ошибку SQL — 500 невозможен на этом пути.

## 2. Гейты на коде `main`

```
$ cargo fmt --all --check && echo FMT OK
FMT OK

$ cargo clippy --all-targets -j2 -- -D warnings
Finished `dev` profile [unoptimized + debuginfo] target(s) in 3m 58s
(exit 0; единственное сообщение — предсуществующее future-incompat по proc-macro-error2)

$ cargo test --workspace -- --test-threads=2
ИТОГО: 509 passed, 0 failed, 0 ignored
(0 вхождений "[пропуск]" — ни один набор не ушёл в ранний выход)
```

Префиксные испытания действительно гонялись и зелёные:

```
test no_match_returns_empty_not_error ... ok
test special_characters_do_not_500 ... ok
test empty_input_returns_all_tasks ... ok
test no_match_returns_empty_list ... ok
test prefix_search_half_typed_finds_task ... ok
test prefix_search_is_case_insensitive ... ok
test prefix_search_preserves_morphology_past_tense ... ok
```

## 3. EXPLAIN под `force_generic_plan` — пункт 4 сформулирован неверно

Формулировка карты: «на 10 000 задач должен быть `Bitmap Index Scan` по GIN, не `Seq Scan`».
Замер на 10 000 задач (10 % с «хле»):

```
$ SET plan_cache_mode = force_generic_plan;
$ EXPLAIN (ANALYZE) EXECUTE p(:uid, '''хле'':*');
 Limit  (cost=285.92..285.92 rows=1) (actual time=6.706..6.711 rows=20.00 loops=1)
   ->  Sort  (actual time=6.705..6.707 rows=20.00)
         ->  Index Scan using tasks_user_status_prior on tasks
               (cost=0.29..285.91 rows=1) (actual time=4.001..6.608 rows=100.00 loops=1)
               Index Cond: (user_id = $1)
               Filter: (search @@ ($2)::tsquery)
               Rows Removed by Filter: 9900
 Execution Time: 6.741 ms
```

Что это значит, честно:

- **`Seq Scan` нет** — цель пункта достигнута: `search @@ $2::tsquery` стал обычным
  фильтром по параметру, а не дизъюнкцией, поэтому планировщик вообще может выбирать
  индекс по `user_id`.
- **GIN не выбран, и это правильно.** Ожидание «GIN на 10k» исходит из неверной модели:
  при 10k строк на пользователя индекс `tasks_user_status_prior` дешевле, чем BitmapAnd
  с GIN. GIN начинает выигрывать с ростом таблицы — замер на 230k:

```
=== 120k+ generic: редкий префикс (хле) ===
   ->  Bitmap Heap Scan on tasks  (actual time=11.563..16.161 rows=2300.00)
         ->  BitmapAnd  (actual time=11.223..11.225)
               ->  Bitmap Index Scan on tasks_user_status_due   (rows=230000)
               ->  Bitmap Index Scan on tasks_search_fts        (rows=2322)
 Execution Time: 17.132 ms
```

GIN (`tasks_search_fts`) в плане есть и участвует в `BitmapAnd` именно под
`force_generic_plan` — то, ради чего делался fix-3. Тот же вывод уже был зафиксирован
ревьюером в `t_f71e50e3` («на 10k под generic план идёт по `tasks_user_status_prior`,
а не по GIN»).

**Оговорка о замере**: скрипт замера я запустил дважды, поэтому в таблице оказалось
230 000, а не 120 000 строк. Вывод качественный (GIN участвует под generic-планом
при росте таблицы), точным бенчмарком эти числа считать нельзя.

## 4. Тесты не подкручены

Правка координатора в `116d8b7` — только `tests/tasks_api.rs`, 15 вставок / 7 удалений:

1. `prefix_search_half_typed_finds_task`: фикстура «Buy хлеб» → «Купить хлеб».
   **Законно.** Тест запрашивает `q=купить хле`, предикат строит `'куп' & 'хле':*` —
   AND по лексемам. В заголовке «Buy хлеб» слова «купить» не было, совпадение было
   невозможно в принципе: тест падал бы на любом корректном предикате. Это дефект
   фикстуры, а не ослабление проверки.
2. `empty_input_returns_all_tasks`: сравнение вектора id → сравнение множеств.
   **Законно.** API отдаёт задачи в порядке репозитория (статус → срок → приоритет →
   создание → id), тест же сортировал ожидание по алфавиту. Проверка «отдаются ВСЕ
   задачи» сохранена полностью: `assert_eq!(sorted(&page), created)`.

Утверждение главного критерия строгое, не ослаблено:

```rust
assert!(
    ids_in(&page).contains(&bread_id),
    "q=хле не нашёл «Купить хлеб» — префикс последнего токена не работает: {page}"
);
```

## Находки (не блокирующие)

**Н1. `src/bin/seed.rs:169-174` остался на старом не-sargable предикате.**
`fix-3` (`t_2fb01ece`) вынес дизъюнкцию из `repo.rs`, но не из `seed.rs`:

```
$ git diff --stat 116d8b72 origin/main -- src/bin/seed.rs src/tasks/repo.rs
 src/tasks/repo.rs | 153 ++++++++++++++++++++++++++++++++-------
 1 file changed, 111 insertions(+), 42 deletions(-)
```

`seed.rs` в диффе отсутствует, в нём по-прежнему
`OR search @@ (CASE WHEN $7::text IS NULL THEN NULL ELSE (…) END)`.
Следствие: `seed --explain` показывает план **не того** запроса, который исполняет
прод (`repo.rs`), — инструмент замера расходится с продом. На код приложения не влияет
(`seed` — dev-утилита). Предлагаю отдельную карту уровня «Техдолг».

**Н2. Дублирование префиксных испытаний.** Наборы `tests/search_prefix.rs` и
`tests/tasks_api.rs` проверяют одно и то же почти одинаковыми тестами; в выводе
`special_characters_do_not_500` встречается дважды. Не дефект, но при следующей правке
предиката придётся править в двух местах — риск разъезда.

## Итог

Дефект, из-за которого `t_00d0e24f`/`t_6b5a2bee` не были приняты (`хле` → 0 результатов
из-за `websearch_to_tsquery`), **закрыт и подтверждён на живой БД**. Гейты зелёные,
тесты не ослаблены. Пункт 4 приёмки переписать: критерий «GIN на 10k» недостижим по
устройству планировщика, правильная формулировка — «под `force_generic_plan` нет
`Seq Scan`, а при росте таблицы GIN участвует в `BitmapAnd`».

Вердикт: **принято**.
