# Ревью t_ce66d53d: повторное ревью фикса t_45356f10

**ВЕРДИКТ: нужны правки (блокирующих 4)**

Проверена ветка `planner/t_fe0e5032-0.8.0-3-chrono-tz-c-expand-backend`, tip `843ef5f`
(фикс t_45356f10). Код не менялся; все проверки прогнаны независимо в worktree карты.

## По блокерам исходного ревью t_949ec882

| # | Статус | Доказательство |
|---|---|---|
| 1. Sync по access_mode | **Частично** | `sync_connection_by_mode` (pull.rs:183), `sync_read_only`/`sync_read_write`, upsert по `(connection_id, remote_uid, recurrence_id, starts_at)` — есть. Но прод-хендлер не использует его (см. блокер 1 ниже); TASK_MARKER-фильтр в busy-пути отсутствует (блокер 2). |
| 2. Purge для read | **Закрыт** | `purge.rs:167-186`: `read`/`read_write` — только локальные строки, провайдер не вызывается; `write` — list+delete только своих. |
| 3. PATCH валидация + cleanupRemote + clear_busy_slots | **Частично** | Валидация accessMode → 422 (calendars.rs:173), `clear_busy_slots` при переходе на write (206) — есть. `cleanupRemote=true` при понижении до read — только `tracing::info!` (calendars.rs:296-298), удаление не происходит, а комментарий «при следующем purge» ложен: purge read сервер не трогает. |
| 4. Защиты CalDAV | **Закрыт** | Окно ≤ 90 дн по Duration (caldav.rs:796), truncate до 2000 (820, 839), `sanitize_summary` (380: Bidi/control, ≤256 симв.). |
| 5. GET /busy | **Закрыт** | Голый `Vec<BusySlotView>` (calendars.rs:303), граница строго по `Duration::days(90)` (285). |
| 6. Тесты | **Частично** | 14 новых тестов зелёные. Нет: purge read/read_write/write, cleanupRemote, handler dispatch, TASK_MARKER-фильтр, GET /busy 90d+1h, лимит 2000, fallback expand. `window_boundary_strict_90_days` тауталогичен (сравнивает константу с собой). |

## Блокирующие замечания

1. **Прод-хендлер не использует mode-aware sync.** `src/calendar/sync/handler.rs:28,101`:
   `CalendarSyncHandler::sync()` (и `JobHandler::handle` через него, строка 219)
   вызывает только `sync_connection`. `sync_connection_by_mode` вызывается
   только из `tests/sync_access_mode.rs`. В проде `read`-подключение получает
   PUT/DELETE и `write`-синхронизацию задач — блокер 1 не закрыт в проде.
2. **TASK_MARKER-фильтр в `sync_busy_slots` отсутствует.**
   `src/calendar/sync/pull.rs` (цикл по `slots`): комментарий
   «Событие с маркером — наша задача, не чужая занятость» стоит над циклом,
   но проверка маркера в цикле нет — все слоты, включая свои, upsert'ятся
   в `calendar_busy_slots` как чужая занятость.
3. **`cleanupRemote` — только лог.** См. таблицу, блокер 3. Требуется
   реальный вызов очистки серверных событий (purge-подобный путь) при
   понижении до `read` с `cleanupRemote=true`.
4. **Пробелы тестов** (блокер 6): нет интеграционных тестов для purge по
   режимам, cleanupRemote, прод-хендлера, TASK_MARKER-фильтра, GET /busy
   с границей 90d+1h, лимита 2000 и fallback expand; тест границы окна —
   тауталогичен.

## Гейты (независимо прогнаны)

```
cargo fmt --check                              → OK (exit 0)
cargo clippy --all-targets -- -D warnings      → OK (exit 0)
cargo deny check                               → advisories/bans/licenses/sources ok
python3 scripts/privacy-guard.py               → OK 705 files
env -u TELEGRAM_BOT_TOKEN DATABASE_URL="postgres:///planner_check?host=/var/run/postgresql&user=$USER" \
  REDIS_URL='redis://127.0.0.1:6379' cargo test --workspace
  → 716 passed; 0 failed (в т.ч. sync_access_mode 5/5, busy_sanitize 6/6)
```

PostgreSQL 18 локально online; Redis не нужен для прогона (REDIS_URL задана
как в инструкции, тесты зелёные).

## Следующий шаг

Созданы карты: фикс `t_8a0b02a2` (ornith-agent, parent — эта карта),
ре-ревью `t_a2e5c22a` (reviewer-mac, parent — фикс). Приёмка `t_b2182e75`
пересвязка на новое ре-ревью — после его завершения.
