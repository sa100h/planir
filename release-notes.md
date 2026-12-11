# Планир 0.3.2 — счётчики задач: серверный агрегат по всем задачам

0.3.2 — релиз поверх v0.3.1: счётчики задач считаются на сервере одним SQL-агрегатом
вместо клиентской выборки всех строк.

## Что вошло (сборка из `v0.3.1..HEAD`)

**Счётчики задач (0.3.0-2)**
- `GET /api/v1/tasks/counts` — один `FILTER`-агрегат по всем задачам пользователя (`src/tasks/repo.rs`, без загрузки строк в память).
- DTO `TaskCountsResponse` (`src/http/dto/task.rs`) и роут-хендлер (`src/http/routes/tasks.rs`).
- Web: чтение `/tasks/counts` и отрисовка счётчиков в backlog (`filters.js`, `backlog/flow.js`, `backlog/index.js`, `backlog/logic.js`).
- Тесты: `tests/tasks_api.rs`, `web/test/task-counts.test.js`, `web/test/filters.test.js`.

**Документация**
- Отчёт 0.3.0-2: `docs/tasks/0.3.2.md`.

**Инфраструктура**
- Пиннинг образа v0.3.1 digest в `deploy/prod/compose.yaml` (`93ab3b6`).

## Проверка

- `cargo build --release --bins` — exit 0; `server --version` / `jobs --version` → `plannir 0.3.2`;
- `cargo fmt --check` — exit 0; `cargo clippy --all-targets -- -D warnings` — exit 0;
- CI (CI + Security) на `main` до bump версии (8fe5f85) — success (run 48738318336 / 48738318429);
- CI Release по тегу `v0.3.2` — см. финал релиза.

## Раскатка

Образ публикуется автоматически (`release.yml` → `publish-image`). Развёртывание на прод-хост — вручную, по `docs/ops/deploy.md` §4. Откат — предыдущий digest (v0.3.1).
