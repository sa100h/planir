# Планир 0.2.0 — релиз Mini App: дизайн и жестовое управление

0.2.0 — релиз с редизайном Mini App (шапка, фильтры, списки, матрица, Гант/Календарь, кнопка `+` с жестами) и обязательным полем `start_at` у задач.

Что вошло (сборка из `v0.1.0..HEAD`, 30 коммитов):

- **R1 — поле `start_at`** (миграция БД, repo, API; валидация `start_at <= due_at` → 422; снятие через `null`). Тесты: api/repo по `start_at`, `null`-снятие, `start == due`.
- **R2 — оболочка Mini App**: тема/стили, нижний док, Bottom Sheet меню.
- **R3 — шапка с поиском и 6 иконок-фильтров**, цветной список задач с датами.
- **R4 — представление «Матрица Эйзенхауэра»** (4 квадранта P0–P3, человеческие сроки, 188 тестов / 0 fail).
- **R5 — представления «Гант» и «Календарь»** (выбор дня, секция «Без даты», опциональное поле `startAt` в форме создания).
- **R6 — кнопка `+` с жестами** (тап <0.5 с, удержание 🎙 + пульс + вибро, свайп вверх 🔒 + вибро) — чистая машина переходов `web/src/components/add-gesture.js`.
- **R6-R2 — сброс автомата после остановки записи** (`core.down()` делает `reset()` перед `stopLocked`; `stopRecording()` делает `reset()` в начале) — регресс-тест в `web/test/add-gesture.test.js`.
- Тесты web: 220/0; build exit 0. Тесты Rust: 222 passed / 0 failed / 0 ignored.
- Документация редизайна (ТЗ, прототип `sketches/`).

Гейты (на голове `rc-0.2.0` перед тегом): `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --workspace` (0 ignored), `cargo deny check`, `cargo audit`, `cd web && npm ci && npm test && npm run build`.

Сборка релиза: `cargo build --release --locked --bins`, архив `plannir-0.2.0-linux-x86_64.tar.gz` (server/jobs/seed) + `SHA256SUMS`.
