# Redis необязателен: fail-open отправки и пропуск тестов с причиной

Карта: `t_61dbe415` (доска `planner`). Ветка:
`planner/t_61dbe415-redis-optional-fail-open`. Спека: тело карты (заведена по
указанию владельца после P4-T5).

## Что было не так

В ветке P4-T5 выяснилось: `tests/voice_e2e.rs` приходилось создавать Redis-клиент
без `?`, потому что «Redis необязателен» нигде не было закреплено. Отдельно
нашёлся воспроизводимый дефект испытаний: `REDIS_URL=` (пустое значение) ломало
`tests/health.rs::readyz_returns_200_when_dependencies_are_up` — `redis_url()`
возвращал пустую строку, `redis::Client::open("")` падал с `InvalidClientConfig`,
и испытание **валилось** вместо пропуска с причиной.

## Что сделано

1. **Защита от пустого значения в семи файлах испытаний**, читающих `REDIS_URL`:
   `tests/health.rs`, `tests/bot_send.rs`, `tests/bot_limits.rs`,
   `tests/ratelimit.rs`, `tests/tasks_api.rs`, `tests/tasks_perf.rs`,
   `tests/webhook_security.rs`. Пустая строка и строка из пробелов теперь
   трактуются как «не задано» → берётся адрес по умолчанию → недоступный Redis →
   пропуск с напечатанной причиной.
2. **`tests/redis_optional.rs`** (новый): контракт необязательности Redis.
3. **`docs/ops/redis-optional.md`** (новый): что именно деградирует без Redis и
   почему fail-open — осознанный размен, а не недосмотр.

## Приёмка: числа

| Пункт карты | Как проверено |
| --- | --- |
| `cargo test --workspace` без `REDIS_URL` — зелёный | прогон без переменной: наборы зелёные, `health` 5 passed |
| `REDIS_URL=` — зелёный (раньше падал) | `REDIS_URL= cargo test --test redis_optional --test health` → `health` **5 passed / 0 failed**, до фикса это был 1 failed (`InvalidClientConfig`) |
| Старт с недоступным Redis | `server_starts_with_unreachable_redis_and_readyz_is_503` (живой PG): `/healthz` → **200**, `/readyz` → **503**; в выводе печатается адрес и код |
| Пустое значение — не адрес | `empty_redis_url_is_not_configured`: `None`/`""`/`"   "` → адрес по умолчанию; настоящий адрес читается со срезом пробелов. `empty_url_cannot_be_opened_but_unreachable_one_can`: `Client::open("")` — ошибка, `Client::open("redis://127.0.0.1:1")` — успех (соединение по требованию) |
| Дефект не вернётся | `every_test_file_guards_against_the_empty_value` читает все семь файлов через `include_str!` и падает, если чтение `REDIS_URL` окажется без `.filter(`; проверяет, что файлов ровно семь |
| Отправка без Redis | уже покрыто `tests/bot_send.rs::fail_open_when_redis_is_down` (сообщение уходит на мок Bot API) — здесь не дублируется, только документируется |
| `fmt` / `clippy` | `cargo fmt --check` — OK; `cargo clippy --workspace --all-targets --all-features -- -D warnings` — пусто |

`tests/redis_optional.rs` — **4 passed, 0 failed**; `tests/health.rs` — **5 passed**
в обоих режимах (переменная пуста / не задана).

## Ограничения

* Тест-механизм проверяет наличие защиты регулярной операцией над текстом
  (`.filter(` в окне после чтения), а не исполнение: это защита от повторного
  появления дефекта, а не доказательство поведения конкретного файла. Поведение
  каждого места проверяют сами его испытания.
* Дедуп апдейтов без Redis не работает — это осознанный размен, подробности в
  `docs/ops/redis-optional.md`. Если понадобится строгий дедуп без Redis, это
  отдельная карта (например, дедуп по `update_id` в PostgreSQL).
