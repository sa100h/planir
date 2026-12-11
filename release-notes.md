# Планир 0.3.3 — матрица: починка переключателя вида

0.3.3 — релиз поверх v0.3.2: матрица задач — убран дубль переключателя вида
(`setView` вызывался дважды), пустая матрица показывает заглушку, покрытие тестами.

## Что вошло (сборка из `v0.3.2..HEAD`)

**Матрица (0.3.0-3)**
- `web/src/screens/backlog/index.js`, `web/src/screens/backlog/matrix-view.js`, `web/src/tma.js` — устранён дубль `setView`, матрица — заглушка пустого квадранта, `VIEW_IDS`.
- Тесты: `web/test/matrix-view.test.js` (новые).

**Инфраструктура**
- `.github/workflows/deploy.yml` — дополнительно пушить тег `:latest` для podman auto-update (`74ed4bc`).
- `deploy/prod/compose.yaml` — пиннинг образа v0.3.2 digest sha256:5193ffa1 (`760424d`).

**Документация**
- Отчёт 0.3.0-3: `docs/tasks/0.3.3.md`.

## Проверка

- `cargo build --release --bins` — exit 0; `server --version` / `jobs --version` → `plannir 0.3.3`;
- `cargo fmt --check` — exit 0; `cargo clippy --all-targets -- -D warnings` — exit 0;
- `cargo test --workspace` — 532 passed, 0 failed, 0 ignored;
- CI (CI + Security) на `main` до bump версии (74ed4bc) — success (run 48757465868 / 48757465851);
- CI Release по тегу `v0.3.3` — см. финал релиза.

## Раскатка

Образ публикуется автоматически (`release.yml` → `publish-image`). Развёртывание на прод-хост — вручную, по `docs/ops/deploy.md` §4. Откат — предыдущий digest (v0.3.2).
