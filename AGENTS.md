# «Планир» — правила работы в репозитории

Персональный планировщик задач в Telegram. Бэкенд — Rust (axum + teloxide + sqlx), фронтенд — Telegram Mini App (Vite + JS), инфраструктура — podman + PostgreSQL.

Источник требований: `docs/telegram-planner-tz.md` (ТЗ v1.0).
План работ: `docs/telegram-planner-decomposition.md` (33 задачи P0–P9).
Гайд по стеку: `docs/telegram-rust-webapp-guide.md`.

## Инварианты

- **Никаких секретов в репозитории.** Токены, пароли, ключи — только через переменные окружения; в коде читаются из конфига. В тестах — только фикстуры-заглушки.
- **Зависимости только из §4 ТЗ.** Новая зависимость вне списка — стоп и вопрос, а не решение исполнителя.
- **Запрещено:** `#[ignore]`, `--no-verify`, отключение линтов, `unwrap()`/`expect()` в обработке внешних данных (HTTP, БД, файлы), конкатенация SQL строкой.
- **SQL — только bind-параметры.** Никакой сборки запросов через `format!`.
- **Секреты в коде не логируются.** Ни `DATABASE_URL`, ни токены, ни `initData`, ни транскрипты.
- **Один исполнитель — одна ветка.** Работа ведётся в ветке задачи; в `main` не пушить, слияние делает координатор.

## Канбан-карты и рабочие площадки

- **Карты проекта заводятся только в worktree.** Борд `planner` привязан к проекту `planner` (`hermes project show planner`, primary `/home/dev/projects/planner`): карта, созданная без `--workspace`, автоматически получает worktree `<repo>/.worktrees/<ID>` и детерминированную ветку `planner/<ID>-<слаг-заголовка>` (проверено 2026-10-08: `workspace_kind=worktree`, `workspace_path=/home/dev/projects/planner/.worktrees/t_31076697`, `branch_name=planner/t_31076697-…`). Явный `--workspace scratch` выключает привязку — так не делать.
- **Основной чекаут `~/projects/planner` — территория координатора.** Воркер в нём не редактирует файлы, не переключает ветку и не запускает сборку. Работа — только в `./.worktrees/<ID>`.
- **Коммит и пуш каждые ~30 итераций** (`git push -u origin HEAD`). При падении по бюджету итераций незапушенная ветка исчезает вместе с worktree: ветка без коммитов на remote = задачи не было.
- **Перед выдачей карты проверить, что модель грузится** (нода macstudio одна, окно 32 ГБ): `python3 ~/.hermes/skills/autonomous-ai-agents/hermes-kanban-orchestration/scripts/probe-local-endpoint.py planner-dev <model>`. Ответ `507 Cannot load …` означает, что окно занято другой моделью и весь бюджет карты уйдёт в ретраи.
- **Бюджет итераций — ключ `agent.max_turns` в профиле исполнителя** (`hermes -p planner-dev config get agent.max_turns`). 150 (дефолт `hermes setup`) мало для карты уровня P1-T2: два запуска умерли на `max_iterations_reached(150/150)`, не сделав коммита.

## Проверки перед сдачей

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --workspace        # только тесты, не требующие внешних сервисов
```

Тесты, которым нужны PostgreSQL/Redis/MinIO, запускаются против стенда, поднятого в podman (`deploy/compose.yaml`), и помечаются так, чтобы `cargo test` без стенда не падал.

## Машина исполнителя

- Linux-хост, 4 vCPU / 7.8 ГБ RAM / 40 ГБ свободно. Сборка Rust допустима, но тяжёлый релизный профиль с LTO — в CI.
- Docker нет, есть `podman` + `podman-compose` (rootless).
- PostgreSQL 18 установлен локально и активен; роль `dev` — суперпользователь.
- `gh` нет. Пуш — по SSH (`git@github.com:`), remote уже настроен.

## Отчёт

Каждая задача оставляет отчёт `docs/tasks/<ID>.md`: что сделано, точные команды и их вывод, ограничения и незакрытые пункты. Отчёт без вывода команд не считается доказательством.
