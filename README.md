# Планировщик — «Планир»

Персональный планировщик задач в Telegram. Backend на Rust.

Это каркас (P0-T1): зарегистрированный стек зависимостей и структура модулей.
Бизнес-логика и HTTP-роуты добавляются на следующих этапах (P1–P9).

## Зависимости

Стекрепофер §4 ТЗ (см. `docs/telegram-planner-tz.md` и
`docs/telegram-planner-decomposition.md`). Все зависимости закоммичены в
`Cargo.lock`.

## Структура

    src/
    ├── lib.rs            — объявление модулей
    ├── bin/
    │   ├── server.rs     — teloxide webhook + REST для Mini App
    │   └── jobs.rs       — фоновые workers
    ├── auth/             — авторизация (initData, rate-limit)
    ├── tasks/            — домен задач
    ├── bot/              — бот и webhook
    ├── voice/            — голос (STT, LLM, подтверждение)
    ├── calendar/         — синхронизация с календарём
    ├── jobs/             — очередь задач
    ├── http/             — HTTP-слой
    └── telemetry/        — наблюдаемость (логи, метрики)

## Подготовка среды

- Rust 1.85+ (актуально 1.99.0) — версия закреплена в `rust-toolchain.toml`.
- `just` — для запуска рецептов ниже.
- Локально: PostgreSQL 18 (или `podman-compose` из `deploy/`), Redis, MinIO.

## Проверки

    just fmt        # форматирование
    just fmt-check  # проверка форматирования (AC)
    just lint       # clippy со всеми предупреждениями (AC)
    just check      # cargo check по workspace (AC)
    just test       # тесты без внешних сервисов

Сборка в `--release` с LTO/strip — только в CI (см. `docs/telegram-planner-decomposition.md`).
Здесь — debug-сборка, она быстрее для итераций.

## Замечания по среде

- Локальная сборкаHeavy-зависимостей (teloxide+sqlx+aws-sdk-s3+LTO) может быть медленной.
- `cargo check` по всему workspace допустим (~10–20 минут).
- Секреты и токены в файлах не хранятся (см. `.env.example`, `.gitignore`).
