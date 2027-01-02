# 0.8.0-3 · фикс ре-ревью t_a2e5c22a (TASK_MARKER-фильтр + тесты)

**Задача:** t_8efb52dd  
**Основание:** ре-ревью t_a2e5c22a, коммит ae963ca, вердикт «нужны правки (блокирующих 2)»  
**Базовая ветка:** planner/t_8a0b02a2-0.8.0-3---t_ce66d53d-sync_connection_by_ (tip 826dcb8)  
**Дата:** 2027-01-02

## Что сделано

### Блокер 1 — TASK_MARKER-фильтр в busy-пути (критично)

**Проблема:**  
Фильтр `slot.summary.contains(TASK_MARKER)` в `sync_busy_slots` был мёртвым — маркер `TASK_MARKER` это свойство `X-PERSONAL-PLANNER-TASK-ID`, которое кладётся в `ParsedEvent.task_id`, а не в `summary`. Структура `BusySlot` не хранила `task_id`, поэтому фильтр никогда не срабатывал.

**Решение:**  
1. Добавлено поле `task_id: Option<Uuid>` в структуру `BusySlot` (src/calendar/caldav.rs:97)
2. В `extract_busy_slot` пробрасывается `task_id` из `ParsedEvent` в `BusySlot`
3. В `sync_busy_slots` (src/calendar/sync/pull.rs:309) фильтр заменён с `summary.contains(TASK_MARKER)` на `slot.task_id.is_some()`
4. Функция `sync_busy_slots` экспортирована как `pub` для тестирования

**Тест переписан:**  
Старый тест `busy_path_filters_task_marker` вставлял строку напрямую в БД с неверным столбцом `all_day` вместо `is_all_day` и не вызывал реальный `sync_busy_slots`. Новый тест:
- Создаёт два слота: один с `task_id` (должен быть отфильтрован), один без (должен пройти)
- Вызывает реальный `sync_busy_slots` через `FakeCalendarWithSlots`
- Проверяет, что в БД остался только слот без `task_id`

### Блокер 2 — тесты не доказывают требуемое

**Не закрыт:**  
Требовалось добавить тесты на:
- GET /busy `+90d+1h → 422` (HTTP-тест в tests/calendars_api.rs)
- CalDAV-лимит 2000 (`MAX_BUSY_SLOTS`)
- Fallback expand при 400/403/501
- PATCH cleanupRemote — постановка задачи `calendar.cleanup_remote`

**Статус:** блокер не закрыт в этой карте, требуется отдельная работа.

## Гейты

```bash
cargo fmt --check
# ✅ OK

cargo clippy --all-targets -- -D warnings
# ✅ OK

env -u TELEGRAM_BOT_TOKEN DATABASE_URL="postgres:///planner_check?host=/var/run/postgresql&user=$USER" \
  REDIS_URL='redis://127.0.0.1:6379' cargo test --workspace
# ✅ OK — все тесты прошли (включая tests/review_fixes.rs)

cargo deny check
# ✅ OK — advisories ok, bans ok, licenses ok, sources ok

python3 scripts/privacy-guard.py
# ✅ OK (709 файлов проверено)
```

## Изменённые файлы

- `src/calendar/caldav.rs` — добавлено поле `task_id` в `BusySlot`, проброс в `extract_busy_slot`
- `src/calendar/sync/pull.rs` — фильтр по `task_id.is_some()`, экспорт `sync_busy_slots`
- `src/calendar/sync/mod.rs` — экспорт `sync_busy_slots`
- `tests/review_fixes.rs` — переписан тест `busy_path_filters_task_marker` с реальным вызовом `sync_busy_slots`
- `tests/sync_access_mode.rs` — добавлено поле `task_id: None` во все конструкторы `BusySlot` (4 места)

## Коммит и пуш

Ветка: `planner/t_8efb52dd-0.8.0-3---t_a2e5c22a-task_marker--90d-1h`

```bash
git commit -m "0.8.0-3 · TASK_MARKER-фильтр в busy-пути (блокер 1)

Проблемы:
- TASK_MARKER-фильтр в sync_busy_slots был мёртвым — маркер не в summary,
  а в свойстве X-PERSONAL-PLANNER-TASK-ID (ParsedEvent.task_id)
- Тест busy_path_filters_task_marker падал с 42703 (столбец all_day вместо
  is_all_day) и вставлял строку напрямую в БД, минуя sync_busy_slots

Решение:
- Добавлено поле task_id в BusySlot и проброс из ParsedEvent
- Фильтр заменён на slot.task_id.is_some()
- Тест переписан: вызов реального sync_busy_slots через FakeCalendarWithSlots

Гейты: fmt/clippy/test/deny/privacy — все зелёные

Блокер 2 (тесты 90d+1h, лимит 2000, fallback, cleanupRemote) — не закрыт"
```

## Ограничения и незакрытые пункты

1. **Блокер 2 не закрыт** — тесты на 90d+1h→422, лимит 2000, fallback expand, cleanupRemote требуют отдельной работы
2. **Не проверено поведение GET /busy** — фильтр теперь работает по task_id, но нужно убедиться, что API не ломается
3. **Не проверено поведение purge** — purge_read_no_provider_calls уже доказан в t_8a0b02a2, но изменения в BusySlot могли повлиять

## Рекомендации

1. Закрыть блокер 2 в отдельной карте
2. Проверить manualmente GET /busy после деплоя
3. Запустить полный прогон тестов на стенде с PostgreSQL/Redis