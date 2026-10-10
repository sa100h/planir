# P3-T3a · send-limits — окна отправок и идемпотентность на Redis

Карта: `t_fe91d79a` (борд `planner`). Ветка: `planner/t_fe91d79a-p3-t3a-send-limits-redis`.
Часть разрезанной надвое P3-T3: здесь — слой лимитов и идемпотентности, отправка в Telegram — в P3-T3b.

## Что сделано

| файл | что в нём |
|---|---|
| `src/bot/limits.rs` (388 строк) | `LimitScope` + `as_str`, `SendLimits::{new, check_and_reserve, claim_dedup, allow_fail_open}`, два Lua-скрипта: окна (`send:chat:{id}` / `send:user:{id}` / `send:global`) и дедупликация |
| `src/bot/mod.rs` | `pub mod limits;` |
| `tests/bot_limits.rs` (11 испытаний) | сценарии 1–7 карты + схема ключей/TTL + ошибка при недоступном Redis + `as_str` |

Константы по ТЗ §7: `CHAT_PER_SEC = 1`, `USER_PER_5MIN = 2`, `GLOBAL_PER_SEC = 30`.
Окна — скользящие, одним Lua-скриптом (снять устаревшие отметки → посчитать → добавить),
у каждого ключа TTL = длина окна (вечных ключей нет). Fail-open (`allow_fail_open`) при
недоступном Redis отдаёт «можно» и пишет `tracing::error!(ratelimit_fail_open=true, …)`.
Тексты сообщений и `dedup_key` в логи не попадают — логируются только числа и имена окон.

## Что исправлено координатором при приёмке (карта забиралась после пяти ранов)

1. **Дедупликация падала на повторном вызове.** Lua отдавал `true`/`false`, а в RESP2 Lua-`false`
   приходит как `nil`: разбор ответа в `bool` завершался ошибкой `Value::Nil is not bool`, то есть
   второй `claim_dedup` с тем же ключом не возвращал `false`, а падал. Скрипт теперь отдаёт `1`/`0`,
   Rust сравнивает число (`Ok(claim == 1)`). Испытание `claim_dedup_first_true_then_false` — зелёное.
2. **Нестабильное испытание глобального окна.** `global_window_thirty_per_second` падал в полном
   прогоне и проходил в одиночку: испытания в одном файле идут параллельно и делят ключ `send:global`
   (сосед добивал окно своими вызовами или чистил `send:*`). Каждому испытанию теперь своя база Redis
   (`redis_url_for_test()`: `REDIS_URL/<1..15>`), продакшен-код не тронут.
3. **Временные файлы воркера удалены** (`tests/zzprobe2.rs`, `tests/probe_limits.rs`,
   `tests/peek_script.txt`) — из-за них `cargo clippy --all-targets -- -D warnings` был красным
   (2 ошибки `unused_mut`), то есть критерий приёмки карты не выполнялся.

## Точные команды и вывод

```
$ export CARGO_TARGET_DIR=/home/dev/projects/planner/target
$ cargo fmt --check
FMT_OK

$ cargo clippy --all-targets -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.73s
(ошибок нет; единственное замечание — future-incompat у стороннего крейта proc-macro-error2)

$ DATABASE_URL='postgres:///planner?host=/var/run/postgresql&user=planner' \
  REDIS_URL='redis://127.0.0.1:6379' cargo test --workspace
exit=0; 17 наборов "test result: ok"; 223 passed; 0 failed; 0 ignored

  lib            109 passed      bot_commands  12 passed      bot_limits  11 passed
  db_schema        3 passed      health         5 passed      initdata_vectors 7 passed
  jobs_queue      16 passed      ratelimit      6 passed      task_domain 22 passed
  tasks_api       13 passed      …

$ (три прогона подряд, проверка на нестабильность)
$ cargo test --test bot_limits
test result: ok. 11 passed; 0 failed; … (×3)
```

Испытания `bot_limits` печатают причину и пропускаются, если Redis недоступен (`#[ignore]`
в репозитории запрещён); в этом прогоне стенд был поднят, пропусков нет.

## Ограничения и незакрытые пункты

- Без живого Redis часть испытаний пропускается с причиной — в CI стенд есть (сервисы postgres + redis).
- Проверка «вечных ключей нет» опирается на `PTTL` сразу после резерва; отдельного длинного ожидания
  истечения окна нет (5 минут ждать в испытании нерационально) — истинность TTL подтверждается
  значением `PTTL ∈ (0, окно]`.
- `SendLimits` не занимается отправкой: ожидание окна таймером, `429 retry_after`, метрики и остановка —
  карта P3-T3b (`t_a5f76be0`).
- Метрики: только `tracing`, без счётчиков-крейтов (в карте так и требуется).

## История ранов (для протокола)

| ран | модель | итог | чем закончился |
|---|---|---|---|
| 1 | Ornith-1.5 | таймаут 3620 с | 368 строк `limits.rs` без коммита; спасено координатором (`50b375a`) |
| 2 | Ornith-1.5 | снят (`reclaim`) | свой коммит воркера `3d291d0`: compile-fix + fmt/clippy |
| 3 | qwen3.8-27b | таймаут 5400 с | правки в `tests/bot_limits.rs`, отчёта нет |
| 4, 5 | qwen3.8-27b | `rate_limited` | по 66 минут, ноль коммитов |
| 6 | qwen3.8-27b | таймаут 5432 с | воркер ушёл в байтовые пробы вместо правки дедупликации |
| 7 | qwen3.8-27b | снят координатором | карта доделана координатором в том же worktree |

Работу воркеров страховал сторож коммитов: в ветке семь снимков (включая `3d291d0` воркера);
без него пять ранов оставили бы незакоммиченные правки в worktree.
