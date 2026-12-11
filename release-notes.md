# Планир 0.3.1 — время задачи из голоса: «в 13 часов», «в час дня», дата без времени

0.3.1 — релиз поверх 0.2.1: время в фразе распознаётся до точного поля задачи, а
дата без времени больше не маскируется под конкретное время.

## Что вошло (сборка из `v0.2.1..HEAD`)

**Голос → параметры задачи: время из фразы (0.3.0-1)**
- `time_phrase()` в `src/voice/extract/dates.rs` понимает «в 13 часов», «в час
  дня», «полночь» и т.д. (таблица фраз), с учётом таймзоны.
- Дата без времени: `due_has_time = false` (миграция `20261210000000_tasks_due_has_time.sql`),
  срок = местная полночь, вместо выдуманного 13:00. Поле проходит через домен,
  DTO, репозиторий и миграцию.
- Таймзона применяется ровно один раз.
- UI: время скрывается, если `hasTime = false` (web: rules.js / logic.js / dom.js / task-card / matrix-view / voice logic).
- Тесты: комплект дефект-тестов времени (`defect_phrase_has_time_true_and_10_utc_in_msk`,
  `no_time_phrase_means_local_midnight_without_time`, `date_without_time_has_time_false_in_local_midnight`,
  `msk_time_phrase_is_shifted_exactly_once`, `time_phrase_table_from_tz`).

**Документация (docs/v0.3.0-tz.md)**
- ТЗ 0.3.0 — решение владельца по времени без указания (дата без времени);
  матрица: причина в дубле setView.

## Проверка

- `cargo build --release --bins` — exit 0; `server --version` / `jobs --version` → `plannir 0.3.1`;
- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo deny check` — ok;
- `cargo test --workspace` (по handoff родителя t_8784da79) — 530 passed / 0 failed / 0 ignored (live DB);
- `npm test` в `web/` — 222/0; `npm run build` — exit 0;
- CI и Security на `main` после merge b761d13 (run 48716612518 / 48716612517) — success (8/8 + 2/2).

## Раскатка

Образ публикуется автоматически (`release.yml` → джоба `publish-image`, `needs: release`).
Развёртывание на прод-хост — вручную, по `docs/ops/deploy.md` §4. Откат — предыдущий digest.
