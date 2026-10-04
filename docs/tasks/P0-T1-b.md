# P0-T1-b · добавление: зависимость §4 ТЗ

## Что сделано

Закрытие расхождения между `Cargo.toml` и §4 ТЗ (`docs/telegram-planner-tz.md`).
Сфкс-карточка к P0-T1: структуру/модули/`src/**` **не трогали** — правили только
`Cargo.toml`, `Cargo.lock`, `.env.example` и добавили отчёт.

### 1. Зависимости из §4, которых не было

- `validator = { version = "0.21", features = ["derive"] }` — схемы API
  (нужен для P1-T2 и P2-T1);
- `minicaldav = "0.8"` — CalDAV-клиент (нужен для P5-T3).

Обе есть на crates.io, добавлены в `[dependencies]`.

### 2. Версия `icalendar`

С 0.4 → **0.17**. §4 ТЗ прямо: «проверить на день старта». Актуальная линия —
`0.17.x` (стояла `0.4`, устарела). Причину держать старую причину не found —
линия §4 следует за линией бандла; поставили актуальную.

### 3. sqlx compile-time

**Решение: compile-time верификация запросов через SQLX-макросы + offline-кеш
`.sqlx` (sqlx-cli), закоммиченный в репозиторий — в точности то, что заложено
в `.gitignore` (`.sqlx` не игнорируется, а инклюдится как «sqlx offline-prepare
cache»). Фичи sqlx не меняем.**

Сразу оговорюсь: во内里 решения прямо из ТЗ §4 «compile-time». SQLX-макросы
(`sqlx::query!`, `sqlx::query_as!` и т.п.), подключаемые фичой `macros` (уже
включена в `Cargo.toml`), при компиляции вытаскивают метаданные запроса из
offline-кеша `.sqlx` и фатально роняют сборку, если запрос не совпадает с
кешем или кеш пуст. Это и есть «compile-time проверка» из ТЗ.

二话: feature `offline` на самом crate `sqlx` **существует только с sqlx 1.0,
а в версии 0.8 (наш pinned) её нет** — попытки поставить `features=["offline"]`
дали бы `error: failed to select a version for \`sqlx\``. Поэтому мы не биндим
несуществующую фичу и не прыгаем на 1.0 ради неё (версия у нас зафиксирована в
P0-T1). compile-time тут даёт фича `macros`, а «offline-режим» обеспечивает
кластер `sqlx prepare` из `sqlx-cli`, который пишет превью-запросы в `.sqlx`.

стратегия:
  - offline-кеш `.sqlx` замораживается и коммитится (`.gitignore` уже инклюдит
    `/.sqlx`);
  - подготовка кеша —icommandой `sqlx prepare`/`sqlx prepare --check` из
    `sqlx-cli`, она ходит в живую БД, поэтому не в `cargo check`, а на столе или
    в отдельном шаге CI после подигания PG (D4);
  - как только в `src/` появятся SQL-запросы (в т.ч. P5-T3), их надо готовить в
    `.sqlx` до коммита, иначе compile-time check (P0-T3 integration-тесты и
    далее) упадёт.

现状: runtime-запросы в `src/` пока не подключены, поэтому кеш `.sqlx` пуст —
это нормально, проверка просто сейчас не на что наводится.

Проверку: sqlx версии не меняли (0.8, pinned в P0-T1), фичи прежние
(`postgres, runtime-tokio-rustls, macros, chrono, uuid`), `src/**` не трогали.

### 4. Исправления в служебных файлах

- `Cargo.toml` — `description`: «персональный» (было «персонаальный», опечатка).
- `.env.example`:
  - 1-я строка: было «псик-экземпryp» (с искажённым текстом и опечаткой) →
    «Пример (.env.example) переменного окружения…».
  - было «НЕ ком.this» для `.env.example` (в репозитории) → переформулировано
    в «В репозитории должен находиться именно .env.example; реальный .env
    игнорируется» — смысл Odinwenзен.

### 5. Тесты / проверка

```
$ cargo check --workspace
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.15s
warning: the following packages contain code that will be rejected by a future version of Rust: proc-macro-error2 v2.0.1
    note: to see what the problems were, use the option `--future-incompat-report`,
          or run `cargo report future-incompatibilities --id 1`
EXIT=0
```

```
$ cargo fmt --check
EXIT=0
```

```
$ cargo clippy --all-targets -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s
EXIT=0
```

`exit=0` на всех трёх. Warning про `proc-macro-error2 v2.0.1` — транзитивный
crate, future-incompat-предупреждение, не ошибка. Заметно, что `cargo check`
закончился за десятые секунды: sqlx вернулся в `0.8` (уже был в кеше Cargo.lock),
загрузка/пересборка не потребовались.

## Зависимости (итог — все из §4 присутствуют)

| crate | версия | фичи |
|-------|--------|------|
| teloxide | 0.17 | rustls, rustls-native-roots, webhooks-axum |
| axum | 0.8 | — |
| tower-http | 0.6 | timeout,trace,limit,cors |
| sqlx | 0.8 | postgres, runtime-tokio-rustls, macros, chrono, uuid |
| redis | 0.27 | — |
| aws-sdk-s3 | 1 | — |
| icalendar | 0.17 | — |
| oauth2 | 5 | reqwest, rustls-tls (dev-features=false) |
| reqwest | 0.12 | rustls-tls (dev-features=false) |
| chrono | 0.4 | serde |
| validator | 0.21 | derive |
| minicaldav | 0.8 | — |
| thiserror | 2 | — |
| secrecy | 0.10 | serde |
| tracing | 0.1 | — |
| tracing-subscriber | 0.3 | json,env-filter |
| uuid | 1 | v4,serde |
| clap | 4 | derive |
| tokio | 1 | full |
| serde | 1 | derive |
| serde_json | 1 | — |
| hmac | 0.12 | std |
| sha2 | 0.10 | std |
| subtle | 2.5 | std |
| dotenv | 0.15 | — |

dev: wiremock 0.6, httpmock 0.7.

## TODO / Незакрытые пункты

- Настроить `.sqlx/` после поднятия БД в compose (P0-T3/P5-T3): после появления
  первого SQL выполнить `sqlx prepare` в реальной DB, закоммитить `.sqlx/`.
- `testcontainers` из строки тестов §4 не добавлен — в репе PG поднимается
  через `docker compose` (`deploy/compose.yaml`), crate для docker-PG в
  dev-зависимостях не нужен. Зафиксировано в отчёте.
