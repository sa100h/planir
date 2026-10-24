# Отчёт по карте t_f16d19ae: «Логи в файл с ротацией (tracing-appender / вариант C)»

## Что сделано
Закрыт контроль владельца — **дополнена §4 ТЗ**: в таблицу стека добавлена строка
`tracing-appender` рядом со строкой «Логирование». Зависимость уже была в
`Cargo.toml` и в коде — теперь она перечислена и в §4, что требует инвариант
`AGENTS.md`: «новая зависимость **вне §4** — стоп и вопрос» (ровно как с любой
другой зависимостью).

Изменения в этом прогоне (коммит `98a0c80`, ветка
`planner/t_f16d19ae-tracing-appender-c`, **в `main` не пушен** — слияние делает
координатор):

- `docs/telegram-planner-tz.md` — строка стека:
  `| Логирование в файл | tracing-appender 0.2 (RollingFileAppender, суточная ротация) | LOG_DIR |`.
- `src/config.rs` — `config_from(...)` принимает `&[&str]`, поэтому аргументы
  подписаны как `&[..]` (иначе `cargo test` не компилился: `E0308`).

Двухслойная `telemetry::init` с rolling-приёмником, `EnvFilter`,
graceful-фолбэк в stdout-only, поле конфига `log_dir` и его тест — уже
закоммичены ранее (коммит `09e9a3b`), в этом прогоне не менялись.

## Проверки (точные команды и вывод)

```
$ grep -c "tracing-appender" docs/telegram-planner-tz.md
1
```

```
$ git show HEAD:docs/telegram-planner-tz.md | grep -c tracing-appender
1
```

```
$ cargo tree -i tracing-appender
tracing-appender v0.2.5
└── plannir v0.1.0 (/home/dev/projects/planner/.worktrees/t_f16d19ae)
```
Одна версия — дублей нет (как и у пары `tracing` + `tracing-appender`).

```
$ cargo fmt --check
(FMT_EXIT=0, чисто)
```

```
$ cargo build --bin server
BUILD_EXIT=0
warning: the following packages contain code that will be rejected by a future version of Rust: proc-macro-error2 v2.0.1
```
Ворнинг сторонней `proc-macro-error2` (future-incompat) — не наш код.

```
$ cargo clippy --all-targets -- -D warnings
CLIPPY_EXIT=0
```

```
$ cargo test --workspace
TEST_EXIT=0
running 219 tests … test result: ok. 219 passed; 0 failed
running 7/7/12/11/8/11/9 tests … test result: ok (0 failed)
```

```
$ git push -u origin HEAD
3613854..98a0c80  HEAD -> planner/t_f16d19ae-tracing-appender-c
```

## Ограничения и незакрытые пункты
- Инвариант-проверка `git show origin/main:docs/telegram-planner-tz.md | grep -c tracing-appender == 1`
  подтверждена на коммите ветки (`HEAD`). На `origin/main` это значение станет
  1 только после слияния ветки с `main` — слияние делает координатор
  (`AGENTS.md: «в main не пушить, слияние делает координатор»`).
- Сторонний ворнинг `proc-macro-error2` future-incompat — на приёмку не влияет.
- Карта остаётся «в работе» (просьба владельца: «менять статус не нужно»).
  После слияния с `main` — приёмка (в т.ч. проверка
  `origin/main:docs | grep -c tracing-appender` == 1).

## Образец для проверки инварианта
P9-T2: строка «Метрики Prometheus» для `metrics` + `metrics-exporter-prometheus` —
аналогично добавлена отдельная строка стека и уже в `main` (`58f069e`).
