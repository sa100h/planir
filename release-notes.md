# Планир 0.4.9 — бот: без дублей меню и кнопок после выполнения задачи

0.4.9 — бот не дублирует задачу из Mini App и больше не показывает кнопки над закрытой задачей:
задача закрыта в Mini App (done/canceled), а сообщение бота скрыло все inline-кнопки
(ранее кнопка «🗑 Удалить» зависала над закрытой задачей).

## Что вошло (`v0.4.8..HEAD`)

- **`src/bot/handlers/tasks/render.rs`** — закрытая задача (`status.next() == None`, done/canceled)
  рендерится **без кнопок вообще** (filter по `status.next().is_some()`); открытые — как раньше
  (детали + следующий статус + удаление). Подпись внизу обновлена.
- **`src/bot/handlers/tasks/mod.rs`** — тесты:
  `closed_task_keyboard_offers_no_buttons` (done и canceled → `inline_keyboard` пуст)
  + усиленный `keyboard_offers_next_status_only_where_it_exists` (ряды только для открытых задач).
- **`docs/tasks/0.4.7-bot-no-duplicates.md`** — отчёт приёмки (Диагностика: дубль-сообщения
  не существует — HTTP-путь (`POST /api/v1/tasks`) не шлёт ничего в бота; проблема была в
  stale-рендере клавиатуры, закрыта filter-ом по статусу).

## Проверка

- Локально: `cargo fmt --check` — ✓; `cargo test --workspace` — ✓ все сьюты (250 lib + integration, 0 failed).
- CI @ 761d22e (parent t_033ca902): CI — success (49855058567), Security — success (49855058118).
- CI на коммите релиза — ниже после пуша.

## Ограничения

- Авто-правка старых сообщений бота при смене статуса в Mini App (`editMessageText` при закрытии)
  не реализована: нужны хранение message_id + HTTP→bot hook — вынесено в отдельную карту.
- Отчёт не запускал живой Telegram (нет токена); гейты — unit-тесты рендера + cargo test.
