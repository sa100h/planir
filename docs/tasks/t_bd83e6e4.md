# Техдолг-5а · переработка — разложить sync.rs от актуального main (сохранить P5-T5c)

- **Карта:** `t_bd83e6e4`
- **Ветка:** `planner/t_bd83e6e4-5-sync.rs-main-p5-t5c`
- **Бава для разложения:** `origin/main` tip = `99ac0b39` (ветка заведена на `02ec20f` — `99ac0b3` + отчёт ревью `docs/reviews/techdolg-5a-review.md`)
- **Итоговый коммит:** `73bbf312ed278c651de4a4b1879162c021faf388`
- **`git merge-base origin/main HEAD`** = `99ac0b394c1e5f3395b9b67c930f66e7d6531fbd` (=`origin/main` tip)

## Что сделано

Переразложить `src/calendar/sync.rs` (1357 строк) **от актуального `origin/main`**, разложив на пять подмодулей
`sync/{config,handler,mod,pull,queue}.rs`, сохранив поведение **P5-T5c** («задача без срока → удалить
событие»). Разложение сделано перемещением кода, а не правкой смысла.

### Разложение (net vs `origin/main`)

```
 src/calendar/sync.rs         | 1357 ------------------------------------------
 src/calendar/sync/config.rs  |  201 +++++++
 src/calendar/sync/handler.rs |  243 +++++++
 src/calendar/sync/mod.rs     |  101 ++++
 src/calendar/sync/pull.rs    |  703 ++++++++++++++++++++++
 src/calendar/sync/queue.rs   |  235 ++++++++
 6 files changed, 1483 insertions(+), 1357 deletions(-)
```

`sync.rs` удалён, добавлены 5 подмодулей — границы и имена как в отчёте ревью (`docs/reviews/techdolg-5a-review.md`).

### P5-T5c сохранён и каким тестом покрыт

- Блок P5-T5c остался **внутри** подмодуля: `src/calendar/sync/pull.rs:364` — `if task.due_at.is_none() { … }`
  удаляет наше событие из календаря **и** строку привязки (`calendar_events`) **ещё до** сравнения ETag.
  Логика — как у «задачи нет»: P5-T5c применён к событию, которое ещё не попало в `ETag`-сравнение.

- **Прямое покрытие тестом** — `tests/sync_conflicts.rs` (настройки `PgPool` / `fresh_pool`):
  - `clearing_due_at_deletes_own_event()` — сняли срок у **своего** события → наше удалено, чужое осталось.
  - `clearing_due_at_keeps_foreign_event()` — чужое событие без срока → наше удалено, чужое не тронуто;
    повторный проход — ни одного удаления (идемпотентность).
  Оба теста проходят против локального **PostgreSQL 18** (`planner`), доказывая, что ветка
  `sync_connection() → sync_event()` (и её `due_at.is_none()`) работает уже в разложенном виде.

- Внешние вызовы не тронуты: `bin/jobs.rs`, `src/bin/tasks.rs`, `purge.rs`, `calendars.rs`,
  `reminders/dispatch.rs` продолжают вызывать `crate::calendar::sync::{…}`; `mod.rs` переименовал
  публичные символы (`SyncError`, `CalendarSyncHandler`, `SyncStats`, `SyncEnqueue`, `AlertFuture`,
  `params_from_config`, `secret_envelope`, `enqueue_sync_*`, `realign_connections` …), а **дополнил**
  их `pub use queue::enqueue_sync_logged;` (P5-T5c), поэтому список символов не уменьшился.

## Проверки (актуальный main)

```
cargo fmt --all --check        # exit 0 — чисто
cargo clippy --all-targets -- -D warnings   # exit 0 — 0 ошибок
cargo test --lib calendar          # 10/10
cargo test --test sync_conflicts   # 17/17 (incl. clearing_due_at_* — P5-T5c)
```

`sync_conflicts.rs` — полный набор сценарий синхронизации: внешние/свои события, принятие,
идемпотентность, «win task», orphan, **снятие срока (P5-T5c)**, чужое без срока, отказы Queue,
поведение handler, realign, alert. Все проходят против локального Postgres 18.

## Ограничения / что не закрывалось

- **Порог памяти `oMLX` (32 ГБ)** и **статика фронтенда** — не относятся к задаче (код чист, `cargo`-gate зелёные).
- **Слияние в `main`** — у координатора. Указано прямо: «Слияние в `main` делает
  координатор после зелёного CI». Здесь слияние не выполняли — только разложение и проверка.

## Команды для воспроизведения

```bash
git checkout planner/t_bd83e6e4-5-sync.rs-main-p5-t5c
git merge-base origin/main HEAD                     # 99ac0b39…
git diff origin/main --stat -- src/calendar/        # split sync.rs -> 5 подмодулей
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
# P5-T5c против локального Postgres 18:
export DATABASE_URL="postgres://dev:${PG_PASSWORD}@127.0.0.1:5432/planner"
cargo test --test sync_conflicts clearing_due_at    # 2 passed
```

## Старая ветка

`planner/t_65b4f726-5-src-calendar-sync.rs-1291` (база `7a095bb`, 1291 строка, **без** P5-T5c)
намеренно не трогалась — координатор удалит её после слияния переработки в `main`. Е слияние как есть
молча откатил бы P5-T5c (CONFLICT modify/delete на `sync.rs`). Переработка обошла этот конфликт,
разложив от `origin/main`, а не ребейзя устаревшую базу.
