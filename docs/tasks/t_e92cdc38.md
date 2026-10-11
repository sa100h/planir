# t_e92cdc38 · `bot_send`: испытание окна чата мерило не тот интервал

Карта: `t_e92cdc38`. Ветка: `planner/t_e92cdc38-bot_send-ci`. Файл: `tests/bot_send.rs`
(единственная правка; код очереди не менялся — поведение окна корректно).

## Что было

CI ветки `planner/t_8a39ca57-p5-t3-caldav-provider` @ `01958bf`, задание `test`
([run 38169284379](https://github.com/sa100h/planner/actions/runs/38169284379)):

```
test chat_window_delays_second_send_by_a_second ... FAILED
thread '...' panicked at tests/bot_send.rs:423:5:
окно чата 1/с: между запросами 583.761122ms
```

Окно 1/с очередь отсчитывает от момента, когда сообщение **принято** (до HTTP-вызова),
а `times[0]` мока — момент, когда первый запрос уже доехал до мока. На загруженном
раннере между этими моментами прошло ~416 мс, и они вычлись из измеряемой разницы
(1000 − 583 ≈ 417). Локально испытание зелёное, потому что без `REDIS_URL` лимиты
работают fail-open и окно вовсе не задействуется.

## Что сделано

Утверждение строится на интервале **от начала испытания (`first_started`, стоит перед
первым `send`) до прихода второго запроса в мок**: транспортная задержка первого
запроса только увеличивает это значение и ложного падения дать не может. Разница между
вызовами мока осталась — но только в печати, как диагностика для следующего разбора.

Заодно в сообщении о падении теперь видны оба интервала.

## Прогоны

Живой Redis (`REDIS_URL=redis://127.0.0.1:6379`, контейнер `rl-redis`):

```
$ cargo test --test bot_send -- --nocapture
running 8 tests
окно чата: запросов 2, второе ушло через 1170 мс после первого вызова (между вызовами мока 1164 мс), всё испытание 1171 мс
test chat_window_delays_second_send_by_a_second ... ok
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.48s
```

Повтор (пустое `REDIS_URL` — по конвенции это «не задано», берётся локальный стенд):

```
$ REDIS_URL= cargo test --test bot_send chat_window -- --nocapture
окно чата: запросов 2, второе ушло через 1057 мс после первого вызова (между вызовами мока 1054 мс), всё испытание 1058 мс
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

Redis недоступен — пропуск с **напечатанной причиной**, молчаливого `ok` нет:

```
$ REDIS_URL=redis://127.0.0.1:6399 cargo test --test bot_send chat_window -- --nocapture
[пропуск] Redis недоступен (redis://127.0.0.1:6399/15): Connection refused (os error 111)
[пропуск] поднять стенд: podman run -d --name rl-redis -p 127.0.0.1:6379:6379 redis:7-alpine
test result: ok. 1 passed; 0 failed
```

## Ловит ли испытание настоящую поломку окна (проверка фальсифицируемости)

Временно (не коммитя) окно чата сужено: `CHAT_WINDOW_MS: u64 = 1_000` → `100`
в `src/bot/limits.rs`; правка откачена (`git status --short` — только `tests/bot_send.rs`):

```
$ cargo test --test bot_send chat_window -- --nocapture
thread 'chat_window_delays_second_send_by_a_second' panicked at tests/bot_send.rs:436:5:
окно чата 1/с: второе сообщение ушло через 119.001219ms после первого вызова (между вызовами мока 115.30356ms)
test result: FAILED. 0 passed; 1 failed
```

То есть утверждение падает ровно тогда, когда окно перестаёт держать секунду.

## Гейты

```
$ cargo fmt --check                                  # OK
$ cargo clippy --workspace --all-targets --all-features -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 1m 33s   # замечаний нет
$ cargo test --workspace                             # exit 0
    бинарных наборов: 27, passed: 355, failed: 0, ignored: 0
```

Полный прогон — на слитом с `main` дереве (`5389a23`), с живыми PostgreSQL
(`DATABASE_URL=postgres://dev@localhost/planner?host=/var/run/postgresql`) и Redis.

## Ограничения и незакрытые пункты

* Правка касается только испытания; код очереди (`src/bot/send.rs`, `src/bot/limits.rs`)
  не менялся — окно работало и работает.
* Проверка «окно 1/с» остаётся зависимой от того, что очередь резервирует слот до
  HTTP-вызова: если слот начнут резервировать **после** отправки, испытание этого не
  заметит (интервал от начала испытания всё ещё ≥ 1 с). Отдельного утверждения на
  порядок «резерв → отправка» в наборе нет.
