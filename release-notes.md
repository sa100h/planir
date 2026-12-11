# Планир 0.3.4 — редактирование задачи: PATCH и bottom-sheet

0.3.4 — релиз поверх v0.3.3: редактирование задачи — серверный PATCH `/api/v1/tasks/{id}`
(алиас на partial-update, PUT сохранён) и bottom-sheet «Редактировать» в Mini App.

## Что вошло (сборка из `v0.3.3..HEAD`)

**Редактирование задачи (0.3.0-4 · t_6a9bfa5c)**
- Сервер: `PATCH` на `/api/v1/tasks/{id}` (alias существующего partial-update; PUT сохранён, `/status` нетронут), partial body, camelCase-ключи валидации (`startAt`/`title`), null-clear; `due_has_time` в DTO/domain/repo.
- Фронт: bottom-sheet «Редактировать» (название, описание, срок + «без времени», начало, приоритет, статус, удаление) с оптимистичным обновлением списка/матрицы/Ганта и откатом при ошибке.
- Тесты: +6 Rust (PATCH per-field, partial, null-clear, 422, 404, граница title), +4 JS (открытие, сохранение, откат, статус/приоритет).
- `docs/tasks/0.3.4.md` — отчёт.

**Документация**
- Отчёт, отрисованный в шаге 0.3.4: `docs/tasks/0.3.4.md` (SHA обновлён).

## Проверка

- `cargo metadata --no-deps` → plannir 0.3.4 (bump версии);
- Гейты предыдущей карты (t_6a9bfa5c, hand-verified на 5a58eaa): fmt 0, clippy `-D warnings` 0, `cargo test --workspace` 235 passed 0 failed 0 ignored, `cargo deny` ok, `npm test` 233 pass, `npm run build` exit 0;
- CI на `main` до bump версии (1136448) — clippy/deny/audit/fmt/web/test/build-release/stand + Security 2/2, success (handoff t_6a9bfa5c);
- CI Release по тегу `v0.3.4` — см. финал релиза.

## Раскатка

Образ публикуется автоматически (`release.yml` → `publish-image`). Развёртывание на прод-хост — вручную, по `docs/ops/deploy.md` §4. Откат — предыдущий digest (v0.3.3).
