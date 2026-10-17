# Ревью правок «Техдолг-3-fix-1 · правки по ревью `t_b8ed5735`»

Роль: ревьюер (карта `t_5a41fd19`, повтор после двух упавших ранов). Ревьюю
**правки** — ветку `planner/t_7d494f7b-3-calendar.sync-crud-api`, HEAD
**7de4567**, база `origin/main` = `7a095bb`. Исходное ревью:
`docs/reviews/techdolg-3-review.md` (карта `t_b8ed5735`, вердикт «нужны
правки», находки F1–F5).

ВЕРДИКТ: **ПРИНЯТО** — все 5 находок закрыты, гейты зелёные (мои прогоны на
HEAD 7de4567). Остаточные пункты — 2, оба задокументированы как ограничения,
не блокируют (см. «Что не проверил»).

## Проверки по находкам исходного ревью

| # | Находка | Что проверил | Итог |
|---|---------|--------------|------|
| F1-а | Снятие срока не ставит синхронизацию (guard `due_at.is_some()`) | `grep -n "due_at.is_some()" src/http/routes/tasks.rs src/bot/handlers/tasks.rs` — пусто; все 6 точек триггера теперь без условия (`routes/tasks.rs:127,202,236,271`; `bot/handlers/tasks.rs:287,359`), каждая — **после** успешной записи (`repo::create`/`update_with_clear`/`set_status`/`delete`). Условие оставлено только в `src/voice/confirm.rs:495` — там задача создаётся, и без срока события всё равно нет | закрыта |
| F1-б | Pull не удаляет событие задачи без срока (было `Outcome::Skipped`) | `sync_event` (`src/calendar/sync.rs`): ветка `task.due_at.is_none()` стоит **до** раннего выхода по совпавшему `ETag` — без этого «писать нечего» и событие остаётся призраком; `provider.delete` с `If-Match` по прочитанному `ETag` (`NotFound` прощён), затем `DELETE FROM calendar_events`, `tracing::info!`, `Outcome::Deleted`. Чужие события не затрагиваются: до этой ветки событие отфильтровано по маркеру и `event.uid == uid_for_task` (проверено чтением). Мёртвая ветка `Err(_) => Skipped` заменена на защитный `match` без `expect` | закрыта |
| F2 | Отказ очереди проглочен (`let _ =`) | Добавлена `enqueue_sync_logged` (`src/calendar/sync.rs:147`) с `tracing::warn!` (в логе — только `task_id` и текст ошибки, без секретов); все 6 точек переведены на неё (`grep -rn "enqueue_sync_logged" src/` — 8 совпадений: определение + 6 вызовов + упоминание в шапке) | закрыта |
| F3 | Нет `tests/*.rs` и отчёта в диффе | `tests/due_at_trigger.rs` (3 HTTP-испытания на живом PostgreSQL: снятие срока → ровно 1 строка `jobs kind='calendar.sync'` со статусом `pending` и `scheduled_at` в конце окна дебаунса; повтор в окне → та же строка; без подключения → 0; удаление задачи без срока → тоже ставит) и `tests/sync_conflicts.rs` (+2: `clearing_due_at_deletes_own_event` — в т.ч. случай совпавшего `ETag`, `clearing_due_at_keeps_foreign_event`). Отчёты: `docs/tasks/t_7d494f7b.md`, `docs/tasks/t_4904be10.md` | закрыта |
| F4 | Шапка `routes/tasks.rs` не называла точки бота | Шапка перечисляет и ботовские операции, и снятие срока; указан единственный триггер `enqueue_sync_logged` | закрыта |
| F5 | Комментарий бота обещал `CANCELLED`/`CONFIRMED` | Заменён на точную формулировку «статус пишется в `STATUS` события (`ics.rs`)» | закрыта |

Испытания я читал, а не только прогонял: `clearing_due_at_deletes_own_event`
закрепляет именно ordering-встречу F1-б (событие в календаре не менялось,
`ETag` совпадает → удаление обязано пройти). Тестовые счётчики схлопнуты
по `kind='calendar.sync' AND payload->>'user_id' = <свой uid>` — общим ресурсом
(другие `calendar.sync`-строки в `jobs`) не утверждают.

## Гейты (мои прогоны, HEAD 7de4567)

Рабочая копия `/tmp/rev-techdolg3-fix`, тёплый кэш сборки (2.7 ГБ, перед
прогоном перенесён на дисковый путь `CARGO_TARGET_DIR=/home/dev/.cache/target-t7d494f7b`
— tmpfs `/tmp` переполнялся и предыдущие прогоны падали на `Disk quota exceeded`, os error 122).
Стенд: PostgreSQL `postgres:///planner?host=/var/run/postgresql&user=planner`,
Redis `redis://127.0.0.1:6379` (подняты).

```
$ cargo fmt --check
fmt_exit=0

$ cargo clippy --all-targets -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.94s
clippy_exit=0
# единственная запись — future-incompat note про proc-macro-error2 (не предупреждение)

$ cargo test --workspace -- --test-threads=2
test_exit=0
наборов: 35 | passed: 482 | failed: 0
```

Сравнение с моим ревью `t_b8ed5735`: там 34 набора / 477 passed, сейчас
35 / 482 — плюс ровно 5 новых испытаний (3 в `due_at_trigger.rs` + 2 в
`sync_conflicts.rs`). Полная строка — в логе
`/home/dev/.hermes/profiles/reviewer-mac/cache/scratch/gates-run4-2.log`.

## Что не проверил (ограничения, не блокируют)

1. **Живой CalDAV.** Удаление события при снятии срока проверено на двойнике
   провайдера (`tests/sync_conflicts.rs`) и постановка очереди — на живом
   PostgreSQL; прогона воркера `calendar.sync` против настоящего
   Radicale/iCloud не делал (нет живого стенда на этой ноде).
2. **Строка лога F2.** Испытания на сам `tracing::warn!` нет: закрытие
   подтверждено чтением (`enqueue_sync_logged`) и тем, что в исходном ревью
   F2 требовала именно обёртки.

Процессные заметки карты-фиксатора (из `docs/tasks/t_4904be10.md`, не блокируют):
карта `t_4904be10` закрылась со сводкой о готовом фиксе, но в назначенной ветке
коммита не было — правки доведены координатором. Для приёмки (`t_ef6ae378`)
это означает: судить только HEAD **7de4567**, сводкам карт не верить.

## Приложения (артефакты, вне ветки)

- `/home/dev/.hermes/profiles/reviewer-mac/cache/scratch/gates-run4-2.log` — полный вывод гейтов (fmt/clippy/test, 35 наборов / 482 passed).
