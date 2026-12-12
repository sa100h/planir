# Планир 0.3.9 — описание задачи = дословный транскрипт

0.3.9 — релиз поверх v0.3.8: описание задачи, созданной из голосовой заметки, —
**дословный транскрипт** (trim, без пересказа LLM). LLM-пересказ (если нужен) — отдельное
поле payload, в задачу не попадает. Превью карточки подтверждения показывает полный транскрипт.

## Что вошло (сборка из `v0.3.8..HEAD`)

**0.3.0-8 · Описание задачи = дословный транскрипт (без пересказа LLM) (t_e25d3976, карта t_2a370d9d)**
- `src/voice/confirm/apply.rs` (`task_from_payload`) — `description` берётся из `payload.transcript`
  (trim, непустой); fallback на `description` только для payload без `transcript`.
- `src/voice/confirm/ui.rs` (`preview_text`) — превью карточки подтверждения показывает полный транскрипт
  дословно; fallback на `description` для старых payload.
- `src/voice/confirm/mod.rs` — defect-тесты: `payload_keeps_description_and_task_uses_transcript_verbatim`,
  `task_description_keeps_phone_number_verbatim`, `old_payload_without_transcript_falls_back_to_description`.
- `docs/tasks/0.3.9.md` — отчёт карты.

Изменено 4 файла (118 вставок, 20 удалений).

## Проверка

- `main` @ 1cd7338: `CI` и `Security` — **success** (прогоны 06:13:28 по голове main, id 48940393852 / 48940393864).
- Локально на HEAD (0.3.9): `cargo fmt --check` exit 0; `cargo clippy --all-targets -- -D warnings` exit 0
  (1 future-incompat note: proc-macro-error2 v2.0.1); `cargo test --workspace` **540 passed / 0 failed**.
- По приёмке карты (CI): `cargo deny` ok, `npm test` 265/0, `npm run build` exit 0; мутация
  (старый приоритет description>transcript) ломает 2 из 3 defect-тестов — тесты не тавтологии.

## Раскатка

Образ публикуется автоматически по тегу (`release.yml` → `publish-image`) в
`ghcr.io/sa100h/planir`; прод обновляется вручную. Откат — предыдущий тег (v0.3.8).
