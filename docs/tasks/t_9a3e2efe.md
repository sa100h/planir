# t_9a3e2efe: llm.rs — тесты разбора искажённых ответов модели (parse_llm_response/build_extraction)

## Что сделано

Добавлены **12 новых unit-тестов** в существующий `mod tests` файла `src/voice/extract/llm.rs`
(файл — единственный изменённый; рабочая логика кода не тронута, существующие тесты не
переписаны и не удалены). Тесты закрывают поведение на «искренних» ответах модели, которые
приводят задачу к подтверждению (`needs_review`) или к деградации, и использовали только
готовые помощники модуля `parser()` и `response_with(content)`.

Итого в модуле стало **20 тестов** (8 прежних + 12 новых). Полный прогон lib — **185**
(было 173 до этих тестов; все зелёные).

## Таблица «случай → ожидание → обоснование → факт»

Строки `llm.rs:<N>` ссылаются на код, задающий поведение (номер строки — до добавления
тестов, т.е. в исходной версии файла).

| # | Случай | Ожидание (карта) | Обоснование (llm.rs:строка) | Факт |
|---|--------|------------------|------------------------------|------|
| 1 | лишний неизвестное поле `{"title":..,"foo":1}` | без деградации | 68-69: «неизвестные поля игнорируются» (serde без `deny_unknown_fields`) | ✅ `Some`, `title="Задача"`, `source="llm"` |
| 2 | пояснения вокруг объекта без забора | объект вырезается | 222-227: `json_slice` — первый `{` … последний `}` | ✅ `Some`, `title="Задача"` |
| 3 | массив вместо объекта `[{"title":"Задача"}]` | `None` | 222-227: вырезается единственный внутренний объект | ⚠️ `Some` (см. Наблюдения) |
| 4 | `title` числом `{"title":123}` | `None` | 211: `from_str` падает на типе, `?` → `None` | ✅ `None` |
| 5 | `confidence` = 1.5 | → 1.0, `needs_review==false` | 257: `clamp(0.0,1.0)`; 281: `1.0 >= 0.8` | ✅ `confidence==1.0`, `needs_review==false` |
| 6 | `confidence` = -3 | → 0.0, `needs_review==true` | 257: `clamp`; 281: `0.0 < 0.8` | ✅ `confidence==0.0`, `needs_review==true` |
| 7 | `remind_offset_min` 0 / отрицат. / > MAX | None / None / урезано до MAX | 267-270: `filter(>0)` + `.min(MAX_REMIND_OFFSET_MIN)` | ✅ `None` / `None` / `43200` |
| 8 | тегов больше `TAGS_MAX_COUNT` (20) | ровно 20 первых | 253: `.take(TAGS_MAX_COUNT)` (до `dedup`) | ✅ 20 первых `tag0..tag19` |
| 9 | `tags=["a","a","b"]` | `["a","b"]` | 255: `.dedup()` — соседние повторы | ✅ `["a","b"]` |
| 10 | `title` 600 символов кириллицей | обрезано по символу, не `None` | 233: `truncate_chars`; 238: 512 ∈ 3..=512 | ✅ 512 «а» (символ, не байт) |
| 11 | `content` из одних пробелов | `None` | 217-228: `{` не найден | ✅ `None` |
| 12 | два объекта подряд `{..} {..}` | (карта: зафиксировать факт) | 219-221 fast-path + 211 `from_str` | ✅ `None` (см. Наблюдения) |

## Команда: прогон тестов

`env -u TELEGRAM_BOT_TOKEN cargo test --lib voice::extract::llm` — `env -u` обязателен
(иначе локальный прогон грузит живой токен из окружения и крашится не по делу).

Прогон выполнен трижды подряд (новая испытательная продукция — по AGENTS.md); все три
зелёные. Вывод (третий прогон):

```
$ env -u TELEGRAM_BOT_TOKEN cargo test --lib voice::extract::llm
test voice::extract::llm::tests::array_content_extracts_inner_object_not_rejected ... ok
test voice::extract::llm::tests::adjacent_duplicate_tags_are_deduped ... ok
test voice::extract::llm::tests::due_at_outside_window_is_ignored ... ok
test voice::extract::llm::tests::confidence_below_zero_is_clamped_up_and_flagged ... ok
test voice::extract::llm::tests::confidence_above_one_is_clamped_down ... ok
test voice::extract::llm::tests::low_confidence_needs_review ... ok
test voice::extract::llm::tests::garbage_and_empty_choices_are_rejected ... ok
test voice::extract::llm::tests::markdown_fence_around_json_is_tolerated ... ok
test voice::extract::llm::tests::numeric_title_is_rejected ... ok
test voice::extract::llm::tests::overlong_title_is_truncated_by_char_not_bytes ... ok
test voice::extract::llm::tests::priority_out_of_range_and_tags_are_normalized ... ok
test voice::extract::llm::tests::prose_around_json_without_fence_is_extracted ... ok
test voice::extract::llm::tests::remind_offset_zero_negative_rejected_too_large_clamped ... ok
test voice::extract::llm::tests::truncate_bytes_keeps_utf8_boundary ... ok
test voice::extract::llm::tests::short_title_is_rejected_by_domain_rules ... ok
test voice::extract::llm::tests::two_objects_side_by_side_are_rejected ... ok
test voice::extract::llm::tests::unknown_field_is_ignored_not_rejected ... ok
test voice::extract::llm::tests::tags_beyond_max_are_truncated_to_first_20 ... ok
test voice::extract::llm::tests::whitespace_only_content_is_rejected ... ok
test voice::extract::llm::tests::valid_response_is_parsed_and_deterministic_date_wins ... ok
test result: ok. 20 passed; 0 failed; 0 ignored; 0 measured; 165 filtered out; finished in 0.00s
```

(20 тестов в модуле: 8 прежних + 12 новых; 20 ≥ 12, требовалось минимум 12.)

Полный прогон lib (3 раза подряд), все зелёные:

```
run1: test result: ok. 185 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
run2: test result: ok. 185 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
run3: test result: ok. 185 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

## Команда: cargo fmt --check

```
$ cargo fmt --check
(no output — OK)
```

## Команда: cargo clippy --all-targets -- -D warnings

```
$ cargo clippy --all-targets -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 7.74s
warning: the following packages contain code that will be rejected by a future
version of Rust: proc-macro-error2 v2.0.1
```

Код задачи — чистый: exit 0, ошибок нет. Единственная строка `proc-macro-error2` —
`future-incompat` предупреждение **зависимости** (не нашего кода), гейт `-D warnings`
на неё не падает (проверялось: exit 0).

## Наблюдения

### Случай 3 — массив вместо объекта: расхождение с ожиданием карты

Карта ожидала `None` на `content = [{"title":"Задача"}]`, но фактическое поведение —
`Some(Extraction { title = "Задача", source = "llm", … })`.

Причина: `json_slice` (llm.rs:222-227) вырезает фрагмент от **первого** `{` до
**последнего** `}`. Для `[{...}]` это ровно единственный внутренний объект — массивные
скобки `[` `]` просто отбрасываются, и `from_str` получает валидный объект.

Это **не противоречит** комментариям в коде (документировано «вырезать JSON-объект из
ответа: модель оборачивает его в забор или добавляет пояснения» — массив — не
документированный случай), поэтому тест записан **на факт**, а не на ожидание карты:
`array_content_extracts_inner_object_not_rejected`.

Потенциально коварно: если модель однажды отдаст **массив из нескольких задач**
`[{"title":"A"}, {"title":"B"}]`, тот же `first-{..last-}` вырежет «склейку»
`{"title":"A"}, {"title":"B"}` — это уже невалидный JSON → `None` → деградация. То
есть «одна задача в массиве» слетает молча (уходит в подтверждение), «две» —
деградирует. Поведение не стабильно по числу элементов. Рекомендую отдельной картой
решить: брать ли только первый объект, не валидный по схеме, или явно `None` на
массиве. Это — решение координатора, в данной карте код не изменялся.

### Случай 12 — два объекта подряд: зафиксирован факт

`content = {"a":1} {"title":"Задача",...}`. Fast-path `json_slice` (llm.rs:219-221)
срабатывает (строка начинается `{` и заканчивается `}`) и возвращает **всё** целиком;
но это два JSON-значения — `from_str` (llm.rs:211) падает («trailing characters») →
`None`. Тест `two_objects_side_by_side_are_rejected` фиксирует: **деградация**, а не
разбор первого объекта.

### Остальные случаи: поведение совпало с ожиданием и с кодом

- **Счай 9** (`dedup`): `Vec::dedup` убирает только **соседние** повторы. Для
  `["a","a","b"]` → `["a","b"]`; но `["a","b","a"]` осталось бы `["a","b","a"]`
  (не «глобальная» дедупляция). Карта не требовала, но стоит знать: порядок тегов
  из модели влияет на результат.
- **Решение** (2026-10-24, карта `t_cb2e09fc`): выбрано **глобальная дедупляция** —
  теперь `["a","b","a"]` → `["a","b"]` (и `["a","a","b","a"]` → `["a","b"]`). Зафиксировано
  в `docs/decisions.md`, D15; реализация в `src/voice/extract/llm.rs:303-308` (заменили
  `Vec::dedup` на проход с `HashSet<String>`, порядок остальных тегов не меняется). Наблюдение
  выше — это и есть причина block-карты `t_cb2e09fc`, теперь закрытая.
- **Случай 8**: `.take(20)` идёт **до** `dedup` — 20 берутся из исходного порядка,
  дубли внутри этих 20 потом схлопываются (тест использовал уникальные теги, чтобы
  не смешивать два эффекта).
- **Случай 10**: обрезка по **символу** (`truncate_chars` — `chars().take(512)`), не
  по байту — на кириллице 600 «а» (1200 байт) → ровно 512 символов, и результат
  **не** `None`, т.к. 512 ∈ [3,512].
- **Случай 5/6**: `clamp` симметричен — `1.5 → 1.0` (не `needs_review`) и `-3 → 0.0`
  (`needs_review`), т.к. порог 0.8.

## Ограничения и незакрытые пункты

- Изменён только `src/voice/extract/llm.rs` (часть `mod tests`); рабочая логика не
  тронута, новых зависимостей нет.
- Случай 3 зафиксирован как **наблюдение** (тест на факт + этот раздел), код не
  менялся; решение по массивам — координатору (потенциально отдельная карта).
- Прогон в CI (push) — после слития ветки координатором; локально все гейты зелёные.
