ВЕРДИКТ: нужны правки (блокирующих 2)

# 0.8.0-3 · ре-ревью фикса t_8a0b02a2 (t_ce66d53d) — карта t_a2e5c22a

Ревьюер: reviewer-mac. Проверялся tip `826dcb8` (фикс — `fe41a27`, отчёт исполнителя —
`826dcb8`). Код не менялся, в `main` не мержилось. Сравнение — по диффу
`843ef5f..fe41a27` и по чтению кода.

## Что проверено по блокерам из docs/tasks/t_ce66d53d.md

1. **Прод-хендлер вызывает `sync_connection_by_mode` с `access_mode` — закрыт.**
   `src/calendar/sync/handler.rs` (`run_sync_for_connection`) загружает `access_mode`
   соединения и диспетчеризует `read`/`read_write`/`write` на `sync_connection_by_mode`;
   `src/bin/jobs.rs` вызывает тот же хендлер. `tests/sync_access_mode.rs` — 5/5.

2. **BLOCKING — `TASK_MARKER`-фильтр в `sync_busy_slots` мёртвый в проде.**
   `src/calendar/sync/pull.rs`: `slot.summary.as_deref().is_some_and(|s| s.contains(TASK_MARKER))`.
   Но маркер — свойство `X-PERSONAL-PLANNER-TASK-ID`, а не текст `SUMMARY`:
   `src/calendar/ics.rs` кладёт его в `ParsedEvent.task_id`, `extract_busy_slot`
   (`src/calendar/caldav.rs`) в `BusySlot.summary` пишет только очищенный `SUMMARY`.
   `BusySlot` не имеет поля `task_id`/`is_ours`. Итог: `summary.contains(TASK_MARKER)`
   никогда не срабатывает, собственные события попадают в `calendar_busy_slots`.
   Исправление: пробросить `task_id` (или флаг «собственное») из `ParsedEvent` в
   `BusySlot` и фильтровать по нему в `sync_busy_slots`.

   Плюс тест, который должен это ловить, не работает: `busy_path_filters_task_marker`
   в `tests/review_fixes.rs` вставляет в `calendar_busy_slots` столбец `all_day`,
   которого нет в схеме (`is_all_day`, миграция `20270102000000_...sql`), —
   падает с `42703 column "all_day" ... does not exist`. А даже с исправленным
   фикстурой он вставляет строку напрямую в таблицу, минуя `sync_busy_slots`, —
   фильтр не проверяет вообще. Нужен тест через реальный `sync_busy_slots`
   с `FakeCalendar.list_busy`, возвращающим слот с маркером, и проверка, что
   строка в `calendar_busy_slots` не появилась.

3. **PATCH read→write вызывает реальный `cleanup_remote_events` — закрыт.**
   `src/http/routes/calendars.rs` при `cleanup_remote=true` ставит задачу
   `calendar.cleanup_remote` в очередь; обработчик в `src/bin/jobs.rs` вызывает
   `purge::cleanup_remote_events`, который удаляет только события с
   `task_id.is_some()` (свои). Неблокирующе: задача ставится после
   `update_access` — при ошибке постановки режим уже изменён, повторного
   ретрая нет (500 без гарантии очистки).

4. **BLOCKING — тесты не доказывают требуемое.**
   - Purge read/read_write/write — реально проверены (`purge_read_no_provider_calls`
     через `FakeCalendar`, счётчики вызовов). OK.
   - GET /busy `90d+1h → 422` — тест `busy_window_validation_90_days` лишь
     пересчитывает `Duration` локально, HTTP не трогает (тавтология). В
     `tests/calendars_api.rs` есть только `+91` дней (строки 1143–1146), не
     граница `+90d+1h`. Нужен HTTP-тест на `+90d+1h`.
   - CalDAV-лимит `2000` (`MAX_BUSY_SLOTS`) — тестов нет.
   - Fallback expand при 400/403/501 — тестов нет (функция приватная,
     сетевой путь; нужен хотя бы вынос логики выбора/обрезания в тестируемую
     функцию или mock-сервер).
   - PATCH cleanupRemote — тест `cleanup_remote_job_kind_exists` только
     сравнивает константу со строкой. Нужен тест постановки задачи
     (или `cleanup_remote_events` на фикстурах с провайдером).

## Гейты (прогонены самостоятельно на tip 826dcb8)

```bash
cargo fmt --check                  # exit 0
cargo clippy --all-targets -- -D warnings   # exit 0 (1m15s)
cargo deny check                   # advisories/bans/licenses/sources ok
python3 scripts/privacy-guard.py   # OK (708 файлов)
env -u TELEGRAM_BOT_TOKEN DATABASE_URL="postgres:///planner_check?host=/var/run/postgresql&user=$USER" \
    REDIS_URL='redis://127.0.0.1:6379' cargo test --lib
# test result: ok. 310 passed; 0 failed
cargo test --workspace --no-fail-fast   # (те же DATABASE_URL/REDIS_URL)
# все suites зелёные, кроме tests/review_fixes.rs:
#   busy_path_filters_task_marker ... FAILED
#   Error: Database(PgDatabaseError { code: "42703",
#     message: "column \"all_day\" of relation \"calendar_busy_slots\" does not exist" })
#   test result: FAILED. 3 passed; 1 failed
```

## Итог

Блокеры 1 и 3 закрыты по коде. Блокер 2 — формально добавлен, но фильтрует по
невозможному условию и его тест красный (и не ходит через `sync_busy_slots`).
Блокер 4 — частично: только purge доказан; 90d+1h, лимит 2000, fallback expand
и постановка cleanup-задачи тестами не покрыты. Приёмка `t_b2182e75` не
связывалась, карта — на доработку исполнителю.
