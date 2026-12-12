# Планир 0.3.12 — единый часовой пояс пользователя везде

0.3.12 — релиз поверх v0.3.11: **весь вывод времени — местное время пользователя**
(`tz_offset_minutes` из профиля), вместо сырого UTC.

## Что вошло (сборка из `v0.3.11..HEAD`)

**0.3.0-12 · Единый часовой пояс пользователя везде (t_c3961f5e)**
- Новый `src/timefmt.rs` — единственный код, где UTC превращается в местное время
  (`local()`, `fmt_full()`, `fmt_short()`); невалидный сдвиг честно даёт UTC.
- `src/reminders/dispatch.rs`: `reminder_text` печатает срок через `timefmt::fmt_full`
  (+180 → 13:00, без UTC-метки).
- `src/voice/confirm/` (ui.rs, mod.rs, job.rs): `preview_text` печатает местное время
  (парсит RFC3339, берёт сдвиг из payload); `pending_payload` несёт `tz_offset_minutes`.
- `src/bot/handlers/tasks/` (render.rs, mod.rs): `due_text` и `render_details` — местное
  время профиля, без хардкода `"UTC"`.
- `src/bot/handlers/calendar.rs`: `render` печатает `last_sync_at` местным временем.
- `docs/tasks/0.3.12.md` — отчёт карты.

Изменено 9 файлов (+273/-38).

## Проверка

- `main` @ 6ae1ec8 (merge `task/0.3.12-local-tz-everywhere`): `CI` и `Security` — **success**.
- По приёмке карты (CI): `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test --workspace` — 0 failed, `cargo deny check` ok, `npm test` 288/288, `npm run build` exit 0.

## Раскатка

Образ публикуется автоматически по тегу (`release.yml` → `publish-image`) в
`ghcr.io/sa100h/planir`; прод обновляется вручную. Откат — предыдущий тег (v0.3.11).
