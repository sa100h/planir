# P10-T5 · Приёмка: наблюдаемость голосового пути (STT 4xx ≠ 500)

**Исполнитель:** `planner-dev` (ветка `planner/t_b1703076-p10-t5-stt-4xx-500`, коммит `c758387`).
**Приёмщик:** `default` (координатор) — 2026-12-08.
**Прогонов приёмщика-воркера:** 7 (runs 1–7): два падения по инфраструктуре
(`owner admission settled failed/interrupted`), таймаут 400/400 итераций, цикл повторов модели,
отказ «нет доступа к стенду». Приёмка выполнена координатором в worktree.

## 1. Состояние кода

Ветка откачена к коммиту исполнителя `c758387`. WIP-коммиты приёмщика
(`a398c73`, `8385156`) сняты с ветки и сохранены тегом **`wip-acceptor-8385156`**.

Причина отката: WIP переписывал `classify_status` на `(400..428)` — **408 (таймаут)
становился Permanent**, что прямо противоречит требованию карты. В базе `c758387`
реализация корректна:

```rust
if (400..500).contains(&code) && code != 408 && code != 429 {
    SttError::Permanent(format!("провайдер вернул {code}"))
} else {
    SttError::Transient(format!("провайдер вернул {code}"))
}
```

## 2. Гейты (дословно)

```
$ cargo fmt --check
(пусто)                                            exit=0

$ cargo clippy --all-targets -- -D warnings
warning: the following packages contain code that will be rejected by a future
version of Rust: proc-macro-error2 v2.0.1          exit=0
(замечание унаследованное, не связано с картой)

$ cargo deny check
advisories FAILED, bans ok, licenses ok, sources ok
(advisories красные по унаследованным зависимостям; вынесено в P10-T6)

$ env -u TELEGRAM_BOT_TOKEN \
  DATABASE_URL='postgres:///planner_check?host=/var/run/postgresql&user=planner' \
  REDIS_URL=redis://127.0.0.1:6379 cargo test --workspace
38 бандлов: test result: ok — 512 passed; 0 failed; 0 ignored   exit=0

$ cargo build --release --bin server
(пусто)                                            exit=0
бинарь target/release/server — 31 МБ
```

Итог по тестам: **512 passed, 0 failed, 0 ignored** (сумма по 38 бандлам).

## 3. Живая проверка на стенде — НЕ ВЫПОЛНЕНА

Требование карты: подложить заведомо битый webm → задача `failed`, `attempts=1`,
код 415 в логе/`response_code`, без трёх ретраев.

Причина: приёмка живой ветки требует **деплоя новой сборки** на стенд/прод; на проде
(`prod-host`) крутится образ без этого коммита. Локальный стенд на этом хосте недоступен:
порт 8080 занят SearXNG, Redis не запущен.

Следствие: карта принимается **по гейтам**, живая проверка переносится на после-деплой
(см. §4). Это осознанное ограничение, а не «зелёная» приёмка живого поведения.

## 4. Что нужно сделать после мержа

1. Смержить ветку в `main` после зелёного CI (правило: мерж только по явной просьбе).
2. Пересобрать образ и выкатить на прод.
3. Подложить битый webm → ожидаем `failed`, `attempts=1`, `response_code=415`,
   метрика `planner_stt_failures_total{code="client"}` = 1.
4. Регресс: нормальный mp3/webm по-прежнему проходит (201 → `voice.process done`).

## 5. Посторонние наблюдения

- `parse_http_code` в базе содержит дефект: `msg.chars().skip(idx)`, где `idx` — байтовый
  индекс из `char_indices` (смешение байтового и символьного сдвига на кириллице).
  В WIP-коммите это исправлено грамотно — кандидат на отдельную карту вместе с тестом 415.
- Полезный тест WIP `stt_unsupported_media_is_permanent_single_attempt` можно перенести
  отдельной картой; e2e-тест WIP не компилируется (`query_scalar` с кортежем).
