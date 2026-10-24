# Ревью: Техдолг-5a · разделение `src/calendar/sync.rs` (карта t_65b4f726)

Роль: ревьюер (вторая из трёх ролей). Проверяю перенос кода без изменения поведения.
Код исполнителя не правлю — результат: отчёт с вердиктом.

- **Ревью**: ветка `planner/t_65b4f726-5-src-calendar-sync.rs-1291`, head `d438bd32abc98d30f8d81c74c503dcbe00a42901`
- **Точка ветвления (merge-base с main)**: `7a095bb` — в ней `sync.rs` = **1291** строки
- **worktree ревью**: `/tmp/rev-techdolg5a` (detached на head), базовый sync.rs для сравнения — `git show 7a095bb:src/calendar/sync.rs`
- Дата: 2026-10-18

## ВЕРДИКТ: **нужны правки**

Движение — честная перестановка (ничего не переписано в логике, все 32 функции, 8 SQL-
запросов и 25 строк логов перенесены без изменений). Но блокiруют две вещи:

1. **Ветка основана на устаревшей базе.** С `7a095bb` main дважды правил `sync.rs`
   (`a9017e6`, `7de4567`) — 1291 → **1338** строк. Это изменение «снятие срока убирает
   событие из календаря» (P5-T5c): удалён ветвь `Outcome::Skipped` и добавлена ветка
   `if task.due_at.is_none() { …delete… }`. Разделение сделано от **старой** 1291-строковой
   версии и **не несёт** это поведение. `git merge-tree` подтверждает: сливание ветки в
   main даёт `CONFLICT (modify/delete): src/calendar/sync.rs deleted in branch and
   modified in main`. При «наивном» решении конфлита (оставить разделение, удалить
   `sync.rs`) поведение P5-T5c будет **молча потеряно** (в ветке остаётся старая ветка
   `Outcome::Skipped` + `пропуск`).
2. **`cargo fmt --check` — RED** (rc=1) на head. Отчёт исполнителя утверждает
   «fmt check OK» — это неверно.

Не блокируют, но ведут в находках: 1 косметическое расхождение вывода статистики,
`pull.rs` = 660 строк (> 400), `sync_connection` не разбит (но не скопирован),
отчёт `docs/tasks/t_65b4f726.md` отсутствует в дереве ветки.

## Проверка → команда → вывод → итог

| # | Проверка | Команда | Вывод | Итог |
|---|----------|---------|-------|------|
| 1 | Состав диффа | `git diff --name-status 7a095bb..d438bd3` | только `src/calendar/sync.rs` → `sync/{config,handler,mod,pull,queue}.rs`; `Cargo.*` не менялись | ✅ в допустимых пределах |
| 2 | Перенос, не перепись (git rename) | `git diff -M50 --name-status 7a095bb..d438bd3 -- src/calendar/` | один файл → 5 подмодулей; git не маркирует как rename (нет единственного ≥50% совпадения), проверка ведётся строками ниже | ✅ см. п.3 |
| 3 | Функции до/после | `grep 'fn '` + `comm` (551 уникальная строка кода до/после) | набор fn идентичен (32/32), 4 строки-отличия: 3 нефункциональных + 1 косметическое (см. «Расхождения поведения») | ✅ перенос (1 расхождение) |
| 4 | SQL-запросы | `grep '"(SELECT|INSERT|…)"'` до/после | 8/8 байт-идентичны | ✅ |
| 5 | Строки логов `tracing` | `grep '"calendar.sync…"|"…календар…"'` до/после | 25/25 идентичны | ✅ |
| 6 | Константы | `grep SYNC_JOB_KIND\|SYNC_DEBOUNCE_WINDOW_SECS\|ALERT_AFTER_ATTEMPTS\|REALIGN_TICK_SECS` | все 4 сохранены (значения `calendar.sync`, 300, 3, 600), перенесены в `queue.rs`/`handler.rs` | ✅ |
| 7 | job_id-ключи | `grep 'format!(\"{SYNC_JOB_KIND}…\"'` | `…:{connection_id}:{window}` и `…:realign:{day}` — совпадают | ✅ |
| 8 | Публичные имена | `grep -rn 'crate::calendar::sync::' src/ tests/` | все 6 (`SYNC_JOB_KIND`, `enqueue_sync`, `enqueue_sync_for`, `realign_connections`, `sync_window_key`, `secret_envelope`) переэкспортированы в `mod.rs`; все вызывающие файлы (`bin/jobs.rs`, `calendar/purge.rs`, `http/routes/calendars.rs`, `reminders/dispatch.rs`, `voice/confirm.rs`, `tests/{calendars_api,reminder_dispatch,sync_conflicts}.rs`) резолвятся | ✅ |
| 9 | `cargo fmt --check` | `cargo fmt --check` (в worktree) | rc=1: порядок импортов (`config.rs:9`, `pull.rs:25`), лишние/убранные пустые строки и переупорядочение `pub use` в `mod.rs`, `queue.rs:5`, `pull.rs:35` | ❌ RED |
| 10 | `cargo clippy --all-targets -- -D warnings` | `cargo clippy --all-targets -- -D warnings` | rc=0 (только будущая-несовместимость `proc-macro-error2` — не сбой `-D warnings`); все test-таргеты компилируются | ✅ |
| 11 | `cargo test --workspace` | `cargo test --workspace` / `--lib` | **НЕ смог выполнить до конца** — см. «Чего не смог проверить» (ограничение машины, не дефект кода) | ⚠️ недозакрыто |
| 12 | Интеграционные (CalDAV-стенд) | `podman-compose up caldav`; `cargo test --test sync_conflicts --test caldav_integration` | стенд поднят (Radicale healthy, `127.0.0.1:5233`); прогон не завершился по той же причине, что п.11 | ⚠️ недозакрыто |
| 13 | Длины файлов | `wc -l src/calendar/sync/*.rs` | config 201, handler 243, mod 100, **pull 660**, queue 220 | ⚠️ pull.rs > 400 |
| 14 | `sync_connection` разбит/скопирован | `grep 'fn sync_connection'` + диапазон | определён **один раз** (`pull.rs:191`, 78 строк) — не скопирован; но и **не разбит** на хелперы | ⚠️ не разбит (не копия) |
| 15 | `cargo deny check` | `cargo deny check` | rc=0: advisories ok, bans ok, licenses ok, sources ok | ✅ |
| 16 | `cargo audit` | `cargo audit` | rc=0: только предсуществующий allowed-адвиз `RUSTSEC-2026-0173` (proc-macro-error2, unmaintained); новых CVE нет | ✅ |
| 17 | Конфликт при мерже в main | `git merge-tree --write-tree origin/main d438bd3` | `CONFLICT (modify/delete): src/calendar/sync.rs deleted in d438bd3 and modified in origin/main` | ❌ не сливается |

## Расхождения поведения (подробно)

Единственное реальное расхождение — **косметическое** (текст строки статистики), при
остальном — чистом переносе:

1. **`SyncStats` — `impl fmt::Display`** (базовый `src/calendar/sync.rs:319` → `src/calendar/sync/pull.rs:138`):
   - до: `… удалено {}, чужих {}, пропущено {}, отправлено {}, push-пропусков {}`
   - после: `… удалено {}, чужих {}, пропущено {}, отправлено {}, push-пуск{}`
   - что изменилось: метка `push-пропусков` → `push-пуск` (лексически) и **пропущен пробел**
     перед `{}`. Аргументы `write!` те же (`self.skipped`, `self.sent`, `self.push_skipped`).
     Вывод: человекочитаемая строка итогов прогона. Значение/числа не меняются, но текст —
     меняется. Для «чистого» переноса текст надо вернуть как в базе.

Не-расхождения (строки отличаются, но поведение то же — каталог для полноты):

- `handler.rs:128` `.bind(crate::calendar::sync::queue::SYNC_JOB_KIND)` — в базе было
  относительное `.bind(SYNC_JOB_KIND)`. Полный путь, та же константа. Не изменение.
- `pull.rs:177,180` варианты `SyncError::Tasks(#[from] TaskRepoError)` / `Ics(#[from] IcsError)`
  через короткие `use` против старых инлайновых `crate::tasks::repo::TaskRepoError` /
  `crate::calendar::ics::IcsError`. Форма enum одна, variant-имена и `#[from]` те же. Не изменение.

## Находки (path:line)

- **N1 — устаревшая база, регресс при мерже (блокирующее).** Ветка ответвилась от
  `7a095bb` (sync.rs = 1291). Дальше по main: `a9017e6` + `7de4567` → sync.rs = 1338,
  добавлена ветка «нет срока → удалить событие». Разделение несёт старую ветку
  `Outcome::Skipped` + `пропуск` (`pull.rs:355-363`) и **не несёт** `due_at.is_none()`-
  удаление. Мерж → modify/delete конфликт (`src/calendar/sync.rs`); решение «оставить
  разделение» молча откатит P5-T5c.
- **N2 — `cargo fmt --check` RED (блокирующее).** `config.rs:9`, `pull.rs:25` (порядок
  импортов), `mod.rs` (порядок `pub use` + лишняя пустая строка), `queue.rs:5`, `pull.rs:35`
  (лишние пустые строки). Отчёт исполнителя «fmt check OK» не соответствует head.
- **N3 — `pull.rs` = 660 строк > порога ~400.** Фаза pull + хелперы push + блок испытаний
  собраны в один файл. Исполнитель это сам зафиксировал в отчёте карты.
- **N4 — `sync_connection` не разбит.** `pull.rs:191`, 78 строк, один монолит. Копии нет
  (находка «копия» не подтверждается), но карта требовала разбить.
- **N5 — отчёт карты отсутствует в дереве ветки.** `docs/tasks/t_65b4f726.md` не в
  `d438bd3` (есть только в вложениях kanban). По карточке ревью в дифф должен входить отчёт.
- **N6 — косметическое расхождение вывода статистики.** `pull.rs:138` `push-пуск{}`
  вместо `push-пропусков {}` — см. «Расхождения поведения».

## Чего не смог проверить

- **`cargo test --workspace` и DB-бэкендные испытания (`sync_conflicts`, `caldav_integration`)
  не были запущены до конца на этой машине.** Причина — ресурс машины, а не код:
  - `/tmp` — tmpfs 3.9 ГБ; кэш сборки `target/` ≈ 2.8 ГБ → `Disk quota exceeded (os error 122)`
    при сборке/линке.
  - RAM 7.8 ГБ, swap 2 ГБ почти занят; линк тестового бинарника `plannir` падает
    (`rustc-LLVM ERROR: IO failure on output stream` / `ld … Bus error`).
  - Тесты ранены в `/tmp/rev-techdolg5a` (scratch), scratch-БД `rev5a_r5` (migrat), CalDAV-
    стенд поднят. Компиляция lib и зависимостей прошла; **линк/запуск** — не укладываются.
  - Частично покрыто: `cargo clippy --all-targets` (все test-таргеты компилируются) и
    строковый аудит поведения (п.3-7). Отчёт исполнителя «cargo test --lib 218 passed» —
    не воспроизведён на этой машине; независимое подтверждение юнит-тестов на этой машине
    нет.
- Отдельные полные прогоны (`cargo test --workspace`, `--test caldav_integration` на живом
  Radicale) стоит выполнить на машине с ≥16 ГБ RAM и `target/` вне tmpfs, либо в CI
  (self-hosted раннер, см. `docs/ops/ci-runner.md`).

## Итог

Механика переноса — корректна (проверки 1–8, 10, 15, 16 ✅). Но ветка **нельзя принимать
как есть**: требуется пере-завести разделение от **актуального** `sync.rs` (1338 строк,
с учётом `a9017e6`/`7de4567`) на новой базе (rebase на main), прогнать `cargo fmt` и
вернуть исходный текст строки статистики (`N6`). После этого — докрутить `pull.rs`/
`sync_connection` (N3, N4) и доложить полное `cargo test` с выводом (N-блок выше).
Вердикт: **нужны правки**.
