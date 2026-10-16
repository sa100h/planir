# Ревью правок по ревью `t_e3e16f05` — карта `t_7c173565`

**Вердикт: ПРИНЯТО.**

Судья — ревьюер, вторая из трёх ролей карты Техдолг-2. Код не правился: судил своими гейтами,
своей пробой и пятью мутациями.

- Судимая ветка: `planner/t_230d491e-2-rate-limit-x-forwarded-for` (origin).
- Судимый HEAD: **`3f8823a`** (правки — `c7aef70`, затем docs-only `3f8823a`; ревью `t_e3e16f05` и
  приёмка `t_79795d03` судили `ba84129`).
- Площадка: `planner/t_7c173565-2-fix-1`, HEAD пробы — `3f8823a`.

## Состав правок

`git diff ba84129..3f8823a` — три файла, ни одного сверх разрешённого списка карты
(`src/config.rs`, `src/http/middleware/ratelimit.rs`, `tests/ratelimit.rs`, `docs/tasks/<ID>.md`):

| Файл | Изменение |
| --- | --- |
| `src/config.rs` | +56/−8: `value_delimiter = ','` у `TRUSTED_PROXY_CIDRS`, справка ключа приведена к реальной модели, новое испытание `trusted_proxy_cidrs_split_by_comma_and_repeat_flag` |
| `src/http/middleware/ratelimit.rs` | +197/−14: шапка модуля, свёртка `::ffff:a.b.c.d` → IPv4 с пересчётом префикса, лог отброшенных записей, `from_utf8_lossy` и `next_back()` в обоих заголовках, переписанные и новые испытания |
| `docs/tasks/t_5fc322ef.md` | +55: отчёт карты |

`src/bin/server.rs`, `tests/ratelimit.rs`, `Cargo.toml`, `Cargo.lock`, `deploy/`, `.env.example`
в диапазоне `ba84129..3f8823a` **не тронуты** (`git diff --stat` пуст).

## Гейты (свой прогон, окружение как в CI: `DATABASE_URL=postgres:///planner?host=/var/run/postgresql&user=planner`, `REDIS_URL=redis://127.0.0.1:6379`)

| Команда | Вывод | Итог |
| --- | --- | --- |
| `cargo fmt --check` | пусто, 0.55 с | exit 0 |
| `cargo clippy --all-targets -- -D warnings` | `Finished dev profile in 2m 31s`, единственная строка warning — future-incompat зависимость `proc-macro-error2 2.0.1` | exit 0 |
| `cargo test --workspace` | `EXIT=0`, наборов **34**: **469 passed; 0 failed; 0 ignored**, строк `test result: FAILED` — 0 (лог `/tmp/t_7c173565_ws.log`) | exit 0 |
| `cargo test --test ratelimit` | **6 passed; 0 failed** (живой Redis) | exit 0 |
| `cargo test -p plannir --lib http::middleware::ratelimit` | **20 passed; 0 failed** (193 filtered out) | exit 0 |
| `cargo test -p plannir --lib config::tests` | **10 passed; 0 failed** | exit 0 |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok`; warning `advisory-not-detected` по ignore-записи `RUSTSEC-2021-0141` | exit 0 |
| `cargo audit` | `warning: 1 allowed warning found` (`RUSTSEC-2026-0173`, `proc-macro-error2` unmaintained) | exit 0 |

Числа совпали с заявленными в `docs/tasks/t_5fc322ef.md` (469/0, модуль 20, config 10,
интеграционные 6) — расхождений нет. Пропущенных испытаний (`[пропуск]`) нет, ignored — 0.

## Своя проба (не испытания исполнителя)

Временная проба дописана в `mod tests` рабочей копии и снята после прогона
(`git status` чист). Прогон: `cargo test -p plannir --lib zz_probe -- --nocapture --test-threads=1` —
**6 passed; 0 failed**. Ключевые строки вывода:

```
PROBE F1 env-list -> [TrustedProxy { addr: 10.0.0.0, prefix_len: 8 }, TrustedProxy { addr: 127.0.0.1, prefix_len: 32 }]
PROBE F1 env-list-space -> [TrustedProxy { addr: 10.0.0.0, prefix_len: 8 }, TrustedProxy { addr: 127.0.0.1, prefix_len: 32 }]
PROBE F2 host -> TrustedProxy { addr: 10.0.0.5, prefix_len: 32 }
PROBE F2 /120 -> TrustedProxy { addr: 10.0.0.0, prefix_len: 24 }
PROBE F2 bad "::ffff:10.0.0.0/96" -> None   (также /24, /0, 10.0.0.0/33, «мусор», "")
PROBE F4 right -> anon:1.2.3.4 / left -> anon:1.2.3.4 / raw-bytes -> anon:1.2.3.4
PROBE F5 XFF 8.8.8.8 + 9.9.9.9 -> anon:9.9.9.9 ; XFF 9.9.9.9 + 8.8.8.8 -> anon:8.8.8.8 ; XRI -> anon:8.8.8.8
PROBE F6 with -> anon:8.8.4.4, without -> anon:10.0.0.7
test result: ok. 6 passed; 0 failed
```

Проба F1 проверяет и поведение, а не только разбор: пир `10.0.0.5` (из `10.0.0.0/8`) и пир
`127.0.0.1` (из `127.0.0.1/32`) доверены — субъект берётся из заголовка; пир `203.0.113.7` — нет,
субъект равен адресу соединения; список повтором флага даёт тот же объект записей.

## Мутации (закрытие находок поведением, а не словами отчёта)

Каждая мутация вносилась в рабочую копию судимого HEAD и снималась `git checkout` после прогона.

| Мутация | Ожидание | Результат |
| --- | --- | --- |
| **M1** убрать `value_delimiter = ','` (F1) | `config::tests::trusted_proxy_cidrs_split_by_comma_and_repeat_flag` краснеет | **FAILED** (0 passed; 1 failed) |
| **M2** не сводить `::ffff:a.b.c.d` к IPv4 (F2) | краснеют испытания mapped-литерала | **FAILED** — `mapped_proxy_literal_matches_itself_and_ipv4_peer`, `mapped_proxy_literal_keeps_ipv4_prefix` (0 passed; 2 failed) |
| **M3** доверенный пир игнорирует заголовки (F6) | `trusted_proxy_uses_rightmost_hop` краснеет | **FAILED** (0 passed; 1 failed) |
| **M4** `to_str()` вместо `from_utf8_lossy` (F4) | `forwarded_for_survives_non_ascii_hop` краснеет | **FAILED** (0 passed; 1 failed) |
| **M5** первая строка заголовка вместо последней (F5) | `forwarded_for_takes_last_header_line` краснеет | **FAILED** (0 passed; 1 failed) |

## Находка → как закрыта

| Находка | Статус | Чем подтверждено |
| --- | --- | --- |
| **F1** (обязательная) env-список без `value_delimiter` давал 0 прокси | **закрыта** | `src/config.rs:73-79` — `value_delimiter = ','`; испытание `trusted_proxy_cidrs_split_by_comma_and_repeat_flag` (env одной строкой → две записи; повтор флага → то же; ни того, ни другого → пусто); проба F1 (в т. ч. список с пробелом после запятой); мутация M1 краснит |
| **F2** (обязательная) mapped-литерал не совпадал ни с чем | **закрыта** | `TrustedProxy::from_str` сводит `::ffff:a.b.c.d` к IPv4 и пересчитывает префикс (`/128`→`/32`, `/120`→`/24`); префикс короче свёртки (`/96`, `/24`, `/0`) отвергается как `None`, отброшенная запись пишется в лог (`tracing::warn!` в `parsed_proxies`); проба F2 (совпадение с IPv4-пиром и с mapped-пиром, `/120` = `/24`, шесть мусорных литералов → `None`); мутация M2 краснит два испытания |
| **F3** (обязательная) шапка модуля обещала несуществующую сверку | **закрыта** | `src/http/middleware/ratelimit.rs:14-15` — «Сам хоп со списком доверенных прокси **не сверяется**: список решает только вопрос «доверен ли сокет-пир»»; справка ключа в `config.rs` — та же модель; `grep`: `is_trusted` вызывается ровно один раз (`ratelimit.rs:192`) и только с адресом сокет-пира; проба F3 сверяет ещё и отчёт (литеральный пример + фраза про подсеть прокси) |
| **F4** (желательная) не-ASCII байт выбрасывал заголовок целиком | **закрыта** | `from_utf8_lossy` вместо `to_str()` в обоих заголовках (`ratelimit.rs:223-228`, `239-244`); испытание `forwarded_for_survives_non_ascii_hop`; проба F4 (три формы мусора + невалидный `X-Real-IP`); мутация M4 краснит |
| **F5** (желательная) читалась первая строка заголовка | **закрыта** | `get_all(...).iter().next_back()` для `X-Forwarded-For` и `X-Real-IP`; испытание `forwarded_for_takes_last_header_line`; проба F5 (обе перестановки строк + `X-Real-IP`); мутация M5 краснит |
| **F6** (желательная) испытание «крайний правый хоп» было вакуумным | **закрыта** | `trusted_proxy_uses_rightmost_hop` берёт правый хоп `1.2.3.4`, отличный от пира `10.0.0.5`, и ждёт `anon:1.2.3.4`; проба F6 дополнительно сверяет `assert_ne` с запросом без заголовка; мутация M3 (доверенный пир игнорирует заголовки) краснит это испытание |
| **F7** (документация развёртывания) | **отложена с обоснованием** | `docs/tasks/t_5fc322ef.md` даёт литеральное значение (`TRUSTED_PROXY_CIDRS=172.18.0.0/16`), фразу «при Caddy надо выставить подсеть прокси», предупреждение про `0.0.0.0/0`; правку `deploy/compose.yaml` и `deploy/README.md` карта прямо запрещала — вынесено картой `t_1531522d` |

Обязательные F1–F3 закрыты по существу (поведение + красная мутация), желательные F4–F6 закрыты,
F7 отложена явно и с обоснованием. **Вердикт: ПРИНЯТО.**

## Расхождения и замечания без блокировки

1. `docs/tasks/t_5fc322ef.md:8` ссылается на `docs/reviews/techdolg-2-review.md` — файла нет ни в
   судимой ветке, ни в `main`: отчёт моего ревью `t_e3e16f05` лежит на ветке
   `planner/t_e3e16f05-2` (HEAD `59721b8`, на remote, в `main` не влит). Ссылка битая.
2. Опечатки в документации модуля, унаследованные из `ba84129` и не тронутые правкой:
   «Пркси», «Неименитый партнёр соединения», «масцировать», «префкса». Косметика, не блокирует.
3. Гейты сняты локально (`cargo test --workspace` — 5 м 15 с), а не на self-hosted раннере: CI для
   `c7aef70`/`3f8823a` не запускался (раннер поднимается вручную, AGENTS.md → «CI проекта planner»).
   Окружение переменных — как в `.github/workflows/ci.yml:48-49`.

## Чего не удалось проверить

- Сквозной путь через Caddy: как прокси реально заполняет `X-Forwarded-For` в этой раздаче
  (контейнер `caddy` — опциональный профиль compose, в стенд не поднимался). Влияет только на вес
  F5 и на выбор подсети в `t_1531522d`, не на судимое поведение лимитера.
- Путь развёртывания `deploy/compose.yaml` с заданным `TRUSTED_PROXY_CIDRS` — за картой
  `t_1531522d`, судимая карта эти файлы менять не имела права.
